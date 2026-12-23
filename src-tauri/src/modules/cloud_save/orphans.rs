//! Backups an earlier install left on Drive: snapshots whose game id is in
//! no library row ("orphans", "Eşleşmeyen bulut yedekleri"), and the saves of
//! games that are not installed.
//!
//! # Interface
//! - [`group_unmatched`] lists the orphans one per game, each with the library
//!   game its title belongs to; [`sole_match`] is the orphan a game takes by
//!   itself.
//! - [`own_folder`] is the folder a game's backups go to: one Drive labels for
//!   it. Two PCs on one account give the game two ids, hence two folders.
//!   One another PC took over is that PC's from then on.
//! - [`played_elsewhere`] reads, and only reads, what such a second folder
//!   knows of the game's playtime.
//! - [`plan_links`] picks the orphans that link themselves after a Drive scan
//!   or when the library gains a game: the title is one game's alone, that
//!   game has no Drive folder yet, and nothing else claims it. Two games with
//!   one title, or two orphans for one game, stay for the user.
//! - [`adopt`] relabels an orphan's folder for a game and moves its cached
//!   versions; [`link_alone`] does that for a planned link once Drive confirms
//!   the game still has no folder of its own. Neither touches a save on this
//!   PC.
//! - [`delete_backup`] moves the Drive folder(s) of an orphan or of a game
//!   that is not installed to the Drive trash and forgets the cached versions.
//!   It refuses a game of the library, a folder a library game keeps its own
//!   backups in, and a folder Drive labels for anything else.
//! - [`BackupFolders`] is the seam to Drive (`drive::Drive`; tests: a fake).

use std::collections::HashMap;
use std::future::Future;

use rusqlite::Connection;

use super::manifest;
use super::model::{GameRef, SaveConfig, Snapshot, UnmatchedBackup};
use super::playtime;
use super::repo;
use super::sync;
use crate::core::clock::unix_now;
use crate::core::db::Db;
use crate::core::error::{AppError, AppResult};
use crate::core::event_bus::PlaySpan;

/// What cloud save asks of Drive about whole game folders.
pub trait BackupFolders {
    /// The folder under `root` labelled for `game_id`, if Drive has one.
    fn labelled_folder(&self, root: &str, game_id: &str) -> impl Future<Output = AppResult<Option<String>>> + Send;
    /// The game id `folder` is labelled for; `None` when it is gone or in the trash.
    fn folder_owner(&self, folder: &str) -> impl Future<Output = AppResult<Option<String>>> + Send;
    /// Labels `folder` for another game.
    fn relabel_folder(&self, folder: &str, game_id: &str, name: &str, title: &str) -> impl Future<Output = AppResult<()>> + Send;
    /// Moves `folder`, with everything in it, to the Drive trash.
    fn trash_folder(&self, folder: &str) -> impl Future<Output = AppResult<()>> + Send;
    /// The game title `folder` is labelled with; `None` when it is gone or in the trash.
    fn folder_title(&self, folder: &str) -> impl Future<Output = AppResult<Option<String>>> + Send;
    /// The contents of the playtime files in `folder`; normally one.
    fn read_playtime(&self, folder: &str) -> impl Future<Output = AppResult<Vec<Vec<u8>>>> + Send;
}

/// Groups orphan snapshots (newest first) by game, suggesting a library
/// game with the same normalized title.
pub fn group_unmatched(orphans: &[Snapshot], games: &[GameRef]) -> Vec<UnmatchedBackup> {
    // Two library games with one title: neither is suggested.
    let mut by_title: HashMap<String, Option<&str>> = HashMap::new();
    for g in games {
        by_title.entry(manifest::normalize_title(&g.title)).and_modify(|id| *id = None).or_insert(Some(g.id.as_str()));
    }
    let mut out: Vec<UnmatchedBackup> = Vec::new();
    for s in orphans {
        if let Some(entry) = out.iter_mut().find(|u| u.game_id == s.game_id) {
            entry.snapshot_count += 1;
            entry.total_size_bytes += s.size_bytes;
            continue;
        }
        out.push(UnmatchedBackup {
            game_id: s.game_id.clone(),
            title: s.game_title.clone(),
            snapshot_count: 1,
            latest_snapshot_id: s.id.clone(),
            latest_at: s.created_at,
            latest_size_bytes: s.size_bytes,
            total_size_bytes: s.size_bytes,
            suggested_game_id: by_title.get(&manifest::normalize_title(&s.game_title)).copied().flatten().map(str::to_owned),
            playtime_secs: None,
        });
    }
    out
}

/// The orphan a game takes over by itself: the only one suggested for it.
/// Two orphans with its title are the user's choice.
pub fn sole_match(unmatched: &[UnmatchedBackup], game_id: &str) -> Option<String> {
    let mut found = unmatched.iter().filter(|u| u.suggested_game_id.as_deref() == Some(game_id));
    match (found.next(), found.next()) {
        (Some(only), None) => Some(only.game_id.clone()),
        _ => None,
    }
}

/// The links that make themselves, as (library game, orphan id): the
/// orphan is the game's [`sole_match`], and the game is followed (not
/// ignored) and has no Drive folder and no cached version of its own.
pub fn plan_links(
    unmatched: &[UnmatchedBackup],
    games: &[GameRef],
    configs: &HashMap<String, SaveConfig>,
    counts: &HashMap<String, u32>,
) -> Vec<(GameRef, String)> {
    games
        .iter()
        .filter(|g| !configs.get(&g.id).is_some_and(|cfg| cfg.ignored || cfg.drive_folder_id.is_some()) && !counts.contains_key(&g.id))
        .filter_map(|g| sole_match(unmatched, &g.id).map(|orphan| (g.clone(), orphan)))
        .collect()
}

/// Of the games the library just got (`added`), those that came back as the
/// record they were before they were deleted: the cached versions are theirs
/// already, only the folder is not known any more. Ignored games are left out.
pub fn back_again(added: &[String], games: &[GameRef], configs: &HashMap<String, SaveConfig>, counts: &HashMap<String, u32>) -> Vec<GameRef> {
    games
        .iter()
        .filter(|g| added.contains(&g.id) && counts.contains_key(&g.id))
        .filter(|g| !configs.get(&g.id).is_some_and(|cfg| cfg.ignored || cfg.drive_folder_id.is_some()))
        .cloned()
        .collect()
}

/// Gives such a game its folder back; `None` when Drive has none for it any more.
pub async fn relink<R: BackupFolders>(db: &Db, remote: &R, root: &str, game: &GameRef) -> AppResult<Option<String>> {
    let Some(folder) = remote.labelled_folder(root, &game.id).await? else { return Ok(None) };
    let (id, linked) = (game.id.clone(), folder.clone());
    db.run(move |c| repo::update_config(c, &id, unix_now(), |cfg| cfg.drive_folder_id = Some(linked))).await?;
    Ok(Some(folder))
}

/// The game's own folder on Drive: the one this PC knows, as long as Drive
/// labels it for the game, else the one Drive does. Another PC on the same
/// account may have taken the known one over: its versions are not rotated
/// from here, and the cache knows them as that PC's.
pub async fn own_folder<R: BackupFolders>(db: &Db, remote: &R, root: &str, known: Option<&str>, game_id: &str) -> AppResult<Option<String>> {
    if let Some(folder) = known
        && let Some(owner) = remote.folder_owner(folder).await?
    {
        if owner == game_id {
            return Ok(Some(folder.to_owned()));
        }
        let (id, folder) = (game_id.to_owned(), folder.to_owned());
        db.run(move |c| repo::hand_over_folder(c, &id, &folder, &owner)).await?;
    }
    remote.labelled_folder(root, game_id).await
}

/// The sessions other folders on Drive keep for `game`, each once: another PC
/// on the account writes its own `playtime.json`. Only folders with exactly
/// this title, as the cache knows them, and only when no other library game has
/// it: a session the library took cannot be told apart again. Without such a
/// folder Drive is not asked. Never writes there.
pub async fn played_elsewhere<R: BackupFolders>(db: &Db, remote: &R, game: &GameRef, own: &str) -> AppResult<Vec<PlaySpan>> {
    let (subject, own) = (game.clone(), own.to_owned());
    let folders = db
        .run(move |c| {
            let title = manifest::normalize_title(&subject.title);
            if repo::games(c)?.iter().any(|g| g.id != subject.id && manifest::normalize_title(&g.title) == title) {
                return Ok(Vec::new());
            }
            repo::playtime_folders_elsewhere(c, &subject.title, &own)
        })
        .await?;
    let mut found = Vec::new();
    for folder in folders {
        match sessions_in(remote, &folder, &game.title).await {
            Ok(sessions) => found = playtime::union(&found, &sessions),
            Err(err) => tracing::warn!(error = %err, "could not read the playtime another folder keeps for the game"),
        }
    }
    Ok(found)
}

/// Nothing when `folder` is gone or has another title by now.
async fn sessions_in<R: BackupFolders>(remote: &R, folder: &str, title: &str) -> AppResult<Vec<PlaySpan>> {
    let mut found = Vec::new();
    if remote.folder_title(folder).await?.as_deref() == Some(title) {
        for file in remote.read_playtime(folder).await? {
            found = playtime::union(&found, &playtime::decode(&file)?);
        }
    }
    Ok(found)
}

/// The folder of `orphan_id` that Drive still has and labels for it (or for
/// `game_id` already). The cache may be older than what the user tidied up on
/// Drive, or than another PC's link: such a folder's versions are forgotten.
pub async fn orphan_folder<R: BackupFolders>(db: &Db, remote: &R, game_id: &str, orphan_id: &str) -> AppResult<Option<String>> {
    let id = orphan_id.to_owned();
    let mut found = None;
    for folder in db.run(move |c| repo::snapshot_folders(c, &id)).await? {
        if remote.folder_owner(&folder).await?.is_some_and(|owner| owner == orphan_id || owner == game_id) {
            found = found.or(Some(folder));
            continue;
        }
        tracing::info!("an earlier backup's Drive folder is gone or another game's; forgetting its versions");
        let id = orphan_id.to_owned();
        db.run(move |c| repo::forget_folder(c, &id, &folder)).await?;
    }
    Ok(found)
}

/// Re-labels the orphan's Drive folder for `game` and moves its cached
/// versions; returns the folder, or `None` when the orphan has none
/// ([`orphan_folder`]).
pub async fn adopt<R: BackupFolders>(db: &Db, remote: &R, game: &GameRef, orphan_id: &str) -> AppResult<Option<String>> {
    let Some(folder) = orphan_folder(db, remote, &game.id, orphan_id).await? else { return Ok(None) };
    let name = sync::folder_name(&game.title, &game.id);
    remote.relabel_folder(&folder, &game.id, &name, &game.title).await?;
    let (from, to, title) = (orphan_id.to_owned(), game.id.clone(), game.title.clone());
    // Drive has it now: a stale cache only lasts until the next scan.
    if let Err(err) = db.run(move |c| repo::move_snapshots(c, &from, &to, &title, None)).await {
        tracing::warn!(error = %err, "could not move the adopted snapshots");
    }
    Ok(Some(folder))
}

/// A planned link ([`plan_links`]): the game takes the orphan's folder,
/// unless it got a folder of its own meanwhile (here or on Drive). Returns
/// the folder it took.
pub async fn link_alone<R: BackupFolders>(db: &Db, remote: &R, root: &str, game: &GameRef, orphan_id: &str) -> AppResult<Option<String>> {
    let id = game.id.clone();
    if db.run(move |c| Ok(repo::config(c, &id)?.and_then(|cfg| cfg.drive_folder_id))).await?.is_some()
        || remote.labelled_folder(root, &game.id).await?.is_some()
    {
        return Ok(None);
    }
    let Some(folder) = adopt(db, remote, game, orphan_id).await? else { return Ok(None) };
    let (id, linked) = (game.id.clone(), folder.clone());
    db.run(move |c| repo::update_config(c, &id, unix_now(), |cfg| cfg.drive_folder_id = Some(linked))).await?;
    Ok(Some(folder))
}

/// A backup about to leave Drive.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Doomed {
    pub title: String,
    pub folders: Vec<String>,
    pub versions: u32,
}

const IN_LIBRARY: &str = "Bu oyun kütüphanede: yedekleri onun geçmişi, buradan silinmez";
const CLAIMED: &str = "Bu Drive klasörü kütüphanedeki bir oyunun yedeklerini tutuyor; silinmedi";
const RELABELLED: &str = "Drive'daki klasör artık başka bir kayda ait; önce \"Buluttan tara\" ile listeyi yenile";

/// What [`delete_backup`] would remove of `game_id`, or why it may not.
pub fn doomed(c: &Connection, game_id: &str) -> AppResult<Doomed> {
    if repo::in_library(c, game_id)? {
        return Err(AppError::Conflict(IN_LIBRARY.into()));
    }
    let snapshots = repo::snapshots(c, game_id)?;
    let mut folders = repo::snapshot_folders(c, game_id)?;
    let cfg = repo::config(c, game_id)?;
    if let Some(own) = cfg.as_ref().and_then(|cfg| cfg.drive_folder_id.clone())
        && !folders.contains(&own)
    {
        folders.push(own);
    }
    if folders.is_empty() {
        return Err(AppError::NotFound("Drive'da bu kaydın yedeği".into()));
    }
    let claimed = repo::library_folders(c)?;
    if folders.iter().any(|f| claimed.contains(f)) {
        return Err(AppError::Conflict(CLAIMED.into()));
    }
    let title = match snapshots.first() {
        Some(s) => s.game_title.clone(),
        None => repo::game(c, game_id).map(|g| g.title).unwrap_or_default(),
    };
    Ok(Doomed { title, folders, versions: u32::try_from(snapshots.len()).unwrap_or(u32::MAX) })
}

/// Moves the Drive folder(s) of `game_id`'s backups to the Drive trash and
/// forgets the cached versions. Drive is asked first whose each folder is:
/// one labelled for anything else stops it before anything is trashed.
/// Returns how many versions went.
pub async fn delete_backup<R: BackupFolders>(db: &Db, remote: &R, game_id: &str) -> AppResult<u32> {
    let id = game_id.to_owned();
    let doomed = db.run(move |c| doomed(c, &id)).await?;
    for folder in &doomed.folders {
        if remote.folder_owner(folder).await?.is_some_and(|owner| owner != game_id) {
            return Err(AppError::Conflict(RELABELLED.into()));
        }
    }
    for folder in &doomed.folders {
        remote.trash_folder(folder).await?;
    }
    let (id, folders) = (game_id.to_owned(), doomed.folders.clone());
    db.run(move |c| repo::forget_backups(c, &id, &folders, unix_now())).await?;
    tracing::info!(folders = doomed.folders.len(), versions = doomed.versions, "moved a backup to the Drive trash");
    Ok(doomed.versions)
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;
    use std::sync::Mutex;

    use super::*;
    use crate::modules::cloud_save::discovery;
    use crate::modules::cloud_save::repo::SnapshotRow;

    fn set(ids: &[&str]) -> HashSet<String> {
        ids.iter().map(|s| (*s).to_owned()).collect()
    }

    fn game(id: &str, title: &str) -> GameRef {
        GameRef { id: id.into(), title: title.into(), install_dir: String::new() }
    }

    fn snap(id: &str, game_id: &str, title: &str, at: i64) -> Snapshot {
        Snapshot {
            id: id.into(),
            game_id: game_id.into(),
            game_title: title.into(),
            file_name: String::new(),
            created_at: at,
            size_bytes: 7,
            file_count: 1,
            sha256: String::new(),
            content_hash: String::new(),
        }
    }

    /// Drive as a map of folder → the game id it is labelled for.
    #[derive(Default)]
    struct FakeDrive {
        labels: Mutex<HashMap<String, String>>,
        trashed: Mutex<Vec<String>>,
        /// Folder → its title and its playtime file.
        played: HashMap<String, (String, Vec<u8>)>,
        /// Folders whose title or playtime was asked for.
        asked: Mutex<Vec<String>>,
    }

    impl FakeDrive {
        fn with(folders: &[(&str, &str)]) -> Self {
            let labels = folders.iter().map(|(f, g)| ((*f).to_owned(), (*g).to_owned())).collect();
            Self { labels: Mutex::new(labels), ..Self::default() }
        }

        fn label(&self, folder: &str) -> Option<String> {
            self.labels.lock().ok()?.get(folder).cloned()
        }

        fn asked(&self) -> Vec<String> {
            self.asked.lock().map(|mut a| std::mem::take(&mut *a)).unwrap_or_default()
        }

        fn trashed(&self) -> Vec<String> {
            self.trashed.lock().map(|t| t.clone()).unwrap_or_default()
        }
    }

    impl BackupFolders for FakeDrive {
        async fn labelled_folder(&self, _root: &str, game_id: &str) -> AppResult<Option<String>> {
            let labels = self.labels.lock().map_err(|_| AppError::Conflict("poisoned".into()))?;
            Ok(labels.iter().find(|(_, g)| *g == game_id).map(|(f, _)| f.clone()))
        }

        async fn folder_owner(&self, folder: &str) -> AppResult<Option<String>> {
            Ok(self.label(folder))
        }

        async fn relabel_folder(&self, folder: &str, game_id: &str, _name: &str, _title: &str) -> AppResult<()> {
            let mut labels = self.labels.lock().map_err(|_| AppError::Conflict("poisoned".into()))?;
            let label = labels.get_mut(folder).ok_or_else(|| AppError::NotFound("Drive dosyası".into()))?;
            *label = game_id.to_owned();
            Ok(())
        }

        async fn trash_folder(&self, folder: &str) -> AppResult<()> {
            self.labels.lock().map_err(|_| AppError::Conflict("poisoned".into()))?.remove(folder);
            self.trashed.lock().map_err(|_| AppError::Conflict("poisoned".into()))?.push(folder.to_owned());
            Ok(())
        }

        async fn folder_title(&self, folder: &str) -> AppResult<Option<String>> {
            self.asked.lock().map_err(|_| AppError::Conflict("poisoned".into()))?.push(folder.to_owned());
            Ok(self.played.get(folder).map(|(title, _)| title.clone()))
        }

        async fn read_playtime(&self, folder: &str) -> AppResult<Vec<Vec<u8>>> {
            Ok(self.played.get(folder).map(|(_, file)| file.clone()).into_iter().collect())
        }
    }

    fn library(games: &[(&str, &str)]) -> AppResult<Db> {
        let db = Db::open_in_memory()?;
        db.run_blocking(|c| {
            for (id, title) in games {
                c.execute(
                    "INSERT INTO games (id, title, exe_path, install_dir, added_at, updated_at)
                     VALUES (?1, ?2, ?3, 'C:\\G', 0, 0)",
                    [*id, *title, &format!("C:\\G\\{id}.exe")],
                )?;
            }
            Ok(())
        })?;
        Ok(db)
    }

    /// Caches `snapshots` as a Drive scan would, each in its folder.
    fn scanned(db: &Db, snapshots: &[(Snapshot, &str)]) -> AppResult<()> {
        db.run_blocking(|c| {
            let rows: Vec<SnapshotRow<'_>> = snapshots.iter().map(|(s, f)| SnapshotRow { snapshot: s, folder_id: f }).collect();
            repo::replace_snapshots(c, &rows, &[], 1)
        })
    }

    fn plan(db: &Db) -> AppResult<Vec<(String, String)>> {
        db.run_blocking(|c| {
            let games = repo::games(c)?;
            let unmatched = group_unmatched(&repo::orphan_snapshots(c)?, &games);
            let links = plan_links(&unmatched, &games, &repo::configs(c)?, &repo::snapshot_counts(c)?);
            Ok(links.into_iter().map(|(g, o)| (g.id, o)).collect())
        })
    }

    #[test]
    fn orphans_group_per_game_with_a_title_suggestion() {
        let orphans = vec![snap("s3", "old1", "Hades", 3), snap("s2", "old2", "Celeste", 2), snap("s1", "old1", "Hades", 1)];
        let games = vec![game("new1", "HADES"), game("x", "Other")];
        let grouped = group_unmatched(&orphans, &games);
        assert_eq!(grouped.len(), 2);
        assert_eq!((grouped[0].game_id.as_str(), grouped[0].snapshot_count, grouped[0].latest_snapshot_id.as_str()), ("old1", 2, "s3"));
        assert_eq!((grouped[0].latest_size_bytes, grouped[0].total_size_bytes), (7, 14));
        assert_eq!(grouped[0].suggested_game_id.as_deref(), Some("new1"));
        assert_eq!(grouped[1].suggested_game_id, None);
    }

    #[test]
    fn a_title_two_library_games_share_suggests_neither() {
        let orphans = vec![snap("s1", "old1", "Hades", 1)];
        let games = vec![game("a", "Hades"), game("b", "HADES"), game("c", "Celeste")];
        assert_eq!(group_unmatched(&orphans, &games)[0].suggested_game_id, None);
    }

    #[test]
    fn a_game_takes_over_an_orphan_by_itself_only_when_it_is_the_only_one() {
        let orphans = vec![snap("s2", "old1", "Hades", 2), snap("s1", "old2", "Celeste", 1)];
        let games = vec![game("new1", "Hades"), game("new2", "Celeste")];
        let grouped = group_unmatched(&orphans, &games);
        assert_eq!(sole_match(&grouped, "new1").as_deref(), Some("old1"));
        assert_eq!(sole_match(&grouped, "new2").as_deref(), Some("old2"));
        assert_eq!(sole_match(&grouped, "other"), None);
        // Two earlier installs left a Hades folder each: the user picks.
        let twice = vec![snap("s3", "old1", "Hades", 3), snap("s4", "old3", "Hades", 4)];
        assert_eq!(sole_match(&group_unmatched(&twice, &games), "new1"), None);
    }

    #[test]
    fn only_plain_matches_link_themselves() -> AppResult<()> {
        let db = library(&[("hades", "Hades"), ("celeste", "Celeste"), ("doom1", "Doom"), ("doom2", "DOOM"), ("ori", "Ori"), ("gw", "Gwent")])?;
        scanned(
            &db,
            &[
                (snap("a", "old-hades", "Hades", 1), "f-hades"),
                // Two orphans for Celeste: the user picks.
                (snap("b", "old-celeste-1", "Celeste", 2), "f-c1"),
                (snap("c", "old-celeste-2", "Celeste", 3), "f-c2"),
                // Two library games with this title: neither.
                (snap("d", "old-doom", "Doom", 4), "f-doom"),
                // Ori has versions of its own already.
                (snap("e", "old-ori", "Ori", 5), "f-ori-old"),
                (snap("f", "ori", "Ori", 6), "f-ori"),
                // Gwent is ignored (online).
                (snap("g", "old-gw", "Gwent", 7), "f-gw"),
            ],
        )?;
        db.run_blocking(|c| repo::set_ignored(c, "gw", true, 1))?;
        assert_eq!(plan(&db)?, [("hades".to_owned(), "old-hades".to_owned())]);
        // A folder known for the game (its first backup chose one) also counts as its own.
        db.run_blocking(|c| repo::update_config(c, "hades", 2, |cfg| cfg.drive_folder_id = Some("f-new".into())).map(|_| ()))?;
        assert!(plan(&db)?.is_empty());
        Ok(())
    }

    #[tokio::test]
    async fn a_game_added_again_under_its_old_id_gets_its_folder_back_once() -> AppResult<()> {
        let db = library(&[("hades", "Hades"), ("ori", "Ori"), ("gw", "Gwent")])?;
        scanned(&db, &[(snap("a", "hades", "Hades", 1), "f-hades"), (snap("b", "ori", "Ori", 2), "f-ori"), (snap("c", "gw", "Gwent", 3), "f-gw")])?;
        db.run_blocking(|c| repo::set_ignored(c, "gw", true, 1))?;
        let back = |added: &[&str]| {
            let added: Vec<String> = added.iter().map(|id| (*id).to_owned()).collect();
            db.run_blocking(|c| Ok(back_again(&added, &repo::games(c)?, &repo::configs(c)?, &repo::snapshot_counts(c)?)))
        };
        assert!(back(&[])?.is_empty(), "a scan alone announces nothing");
        assert_eq!(back(&["hades", "gw"])?.iter().map(|g| g.id.as_str()).collect::<Vec<_>>(), ["hades"]);
        let drive = FakeDrive::with(&[("f-hades", "hades")]);
        assert_eq!(relink(&db, &drive, "root", &game("hades", "Hades")).await?.as_deref(), Some("f-hades"));
        assert!(back(&["hades"])?.is_empty());
        assert_eq!(relink(&db, &drive, "root", &game("ori", "Ori")).await?, None, "its folder is gone from Drive");
        Ok(())
    }

    #[tokio::test]
    async fn a_planned_link_relabels_the_folder_and_moves_the_versions() -> AppResult<()> {
        let db = library(&[("hades", "Hades")])?;
        scanned(&db, &[(snap("a", "old-hades", "Hades", 1), "f-hades"), (snap("b", "old-hades", "Hades", 2), "f-hades")])?;
        let drive = FakeDrive::with(&[("f-hades", "old-hades")]);
        let took = link_alone(&db, &drive, "root", &game("hades", "Hades"), "old-hades").await?;
        assert_eq!(took.as_deref(), Some("f-hades"));
        assert_eq!(drive.label("f-hades").as_deref(), Some("hades"));
        db.run_blocking(|c| {
            assert_eq!(repo::snapshot_counts(c)?.get("hades"), Some(&2));
            assert!(repo::orphan_snapshots(c)?.is_empty());
            assert_eq!(repo::config(c, "hades")?.and_then(|cfg| cfg.drive_folder_id).as_deref(), Some("f-hades"));
            Ok(())
        })?;
        assert!(drive.trashed().is_empty(), "linking removes nothing");
        Ok(())
    }

    #[tokio::test]
    async fn a_game_drive_already_has_a_folder_for_is_left_to_the_user() -> AppResult<()> {
        let db = library(&[("hades", "Hades")])?;
        scanned(&db, &[(snap("a", "old-hades", "Hades", 1), "f-old")])?;
        // Another PC made this game's folder after the scan.
        let drive = FakeDrive::with(&[("f-old", "old-hades"), ("f-mine", "hades")]);
        assert_eq!(link_alone(&db, &drive, "root", &game("hades", "Hades"), "old-hades").await?, None);
        assert_eq!(drive.label("f-old").as_deref(), Some("old-hades"));
        assert_eq!(db.run_blocking(|c| repo::orphan_snapshots(c))?.len(), 1);
        Ok(())
    }

    #[tokio::test]
    async fn a_library_game_is_never_deleted_from_drive() -> AppResult<()> {
        let db = library(&[("hades", "Hades")])?;
        scanned(&db, &[(snap("a", "hades", "Hades", 1), "f-hades")])?;
        let drive = FakeDrive::with(&[("f-hades", "hades")]);
        assert!(matches!(delete_backup(&db, &drive, "hades").await, Err(AppError::Conflict(_))));
        assert!(drive.trashed().is_empty());
        assert_eq!(db.run_blocking(|c| repo::snapshot_counts(c))?.get("hades"), Some(&1));
        Ok(())
    }

    #[tokio::test]
    async fn deleting_an_orphan_trashes_its_folder_only_and_forgets_its_versions() -> AppResult<()> {
        let db = library(&[("hades", "Hades")])?;
        scanned(
            &db,
            &[
                (snap("a", "old-celeste", "Celeste", 1), "f-celeste"),
                (snap("b", "old-celeste", "Celeste", 2), "f-celeste"),
                (snap("c", "hades", "Hades", 3), "f-hades"),
                (snap("d", "old-ori", "Ori", 4), "f-ori"),
            ],
        )?;
        db.run_blocking(|c| repo::replace_playtime(c, &[("f-celeste".into(), 60, 1), ("f-ori".into(), 90, 2)]))?;
        let drive = FakeDrive::with(&[("f-celeste", "old-celeste"), ("f-hades", "hades"), ("f-ori", "old-ori")]);
        assert_eq!(delete_backup(&db, &drive, "old-celeste").await?, 2);
        assert_eq!(drive.trashed(), ["f-celeste"]);
        assert_eq!(drive.label("f-hades").as_deref(), Some("hades"));
        db.run_blocking(|c| {
            let counts = repo::snapshot_counts(c)?;
            assert_eq!((counts.get("old-celeste"), counts.get("hades"), counts.get("old-ori")), (None, Some(&1), Some(&1)));
            let played = repo::playtime_by_game(c)?;
            assert_eq!((played.get("old-celeste"), played.get("old-ori")), (None, Some(&90)));
            Ok(())
        })?;
        // Nothing left to delete.
        assert!(matches!(delete_backup(&db, &drive, "old-celeste").await, Err(AppError::NotFound(_))));
        Ok(())
    }

    #[tokio::test]
    async fn a_folder_drive_labels_for_another_game_is_not_trashed() -> AppResult<()> {
        let db = library(&[("hades", "Hades")])?;
        // The cache still says "old", but the folder was linked to the library game since.
        scanned(&db, &[(snap("a", "old", "Hades", 1), "f-shared"), (snap("b", "old", "Hades", 2), "f-other")])?;
        let drive = FakeDrive::with(&[("f-shared", "hades"), ("f-other", "old")]);
        assert!(matches!(delete_backup(&db, &drive, "old").await, Err(AppError::Conflict(_))));
        assert!(drive.trashed().is_empty(), "nothing is trashed when one folder is not the backup's");
        // A library game's own folder never goes, whatever the cache says.
        db.run_blocking(|c| repo::update_config(c, "hades", 1, |cfg| cfg.drive_folder_id = Some("f-shared".into())).map(|_| ()))?;
        assert!(matches!(db.run_blocking(|c| doomed(c, "old")), Err(AppError::Conflict(_))));
        Ok(())
    }

    #[tokio::test]
    async fn deleting_an_archive_clears_what_it_knew_of_drive() -> AppResult<()> {
        let db = library(&[])?;
        let id = discovery::standalone_id("Celeste");
        db.run_blocking(|c| {
            repo::upsert_standalone(c, &id, "Celeste", &[], 1)?;
            let mark = repo::BackupMark { game_id: &id, folder_id: "f-sa", local_hash: "h", fingerprint: "p", at: 5 };
            repo::record_backup(c, &mark, &snap("a", &id, "Celeste", 5), &[], 5)
        })?;
        let drive = FakeDrive::with(&[("f-sa", id.as_str()), ("f-else", "x")]);
        assert_eq!(delete_backup(&db, &drive, &id).await?, 1);
        assert_eq!(drive.trashed(), ["f-sa"]);
        db.run_blocking(|c| {
            let cfg = repo::config(c, &id)?.ok_or_else(|| AppError::NotFound("cfg".into()))?;
            assert_eq!((cfg.drive_folder_id, cfg.last_local_hash, cfg.last_backup_at), (None, None, None), "the next backup uploads again");
            assert!(repo::snapshots(c, &id)?.is_empty());
            // With no backup and not found on the disk, the next scan lets it go.
            repo::prune_standalones(c, &[])?;
            assert!(repo::standalones(c)?.is_empty());
            Ok(())
        })?;
        Ok(())
    }

    #[test]
    fn the_folders_of_library_games_are_known() -> AppResult<()> {
        let db = library(&[("hades", "Hades"), ("gone", "Gone")])?;
        scanned(&db, &[(snap("a", "hades", "Hades", 1), "f-hades"), (snap("b", "orphan", "X", 1), "f-x"), (snap("c", "gone", "Gone", 1), "f-gone")])?;
        db.run_blocking(|c| {
            repo::update_config(c, "hades", 1, |cfg| cfg.drive_folder_id = Some("f-cfg".into()))?;
            c.execute("UPDATE games SET gone_at = 5 WHERE id = 'gone'", [])?;
            assert_eq!(repo::library_folders(c)?, set(&["f-hades", "f-cfg"]));
            assert!(repo::in_library(c, "hades")? && !repo::in_library(c, "gone")? && !repo::in_library(c, "orphan")?);
            Ok(())
        })
    }

    /// Two PCs on one account: once the other one labelled the folder for its
    /// own game, a backup from here would rotate that PC's versions away.
    #[tokio::test]
    async fn a_folder_labelled_for_another_game_is_not_the_games_own() -> AppResult<()> {
        let db = library(&[("hades", "Hades")])?;
        scanned(&db, &[(snap("a", "hades", "Hades", 1), "f-one")])?;
        let mine = FakeDrive::with(&[("f-one", "hades")]);
        assert_eq!(own_folder(&db, &mine, "root", Some("f-one"), "hades").await?.as_deref(), Some("f-one"), "one PC keeps its folder");
        assert_eq!(own_folder(&db, &mine, "root", None, "hades").await?.as_deref(), Some("f-one"), "found by its label");

        let taken = FakeDrive::with(&[("f-one", "laptop-hades")]);
        assert_eq!(own_folder(&db, &taken, "root", Some("f-one"), "hades").await?, None, "it needs a folder of its own");
        let apart = FakeDrive::with(&[("f-one", "laptop-hades"), ("f-two", "hades")]);
        assert_eq!(own_folder(&db, &apart, "root", Some("f-one"), "hades").await?.as_deref(), Some("f-two"));
        assert_eq!(own_folder(&db, &FakeDrive::default(), "root", Some("f-gone"), "hades").await?, None, "deleted on Drive");
        db.run_blocking(|c| {
            assert_eq!(repo::orphan_snapshots(c)?.first().map(|s| s.game_id.as_str()), Some("laptop-hades"), "known as the other PC's from now on");
            Ok(())
        })
    }

    /// Two PCs, two folders: each used to know only the time played on itself.
    #[tokio::test]
    async fn playtime_in_another_pcs_folder_is_read_for_the_one_game_with_that_title() -> AppResult<()> {
        let span = |start: i64| PlaySpan { started_at: start, ended_at: start + 60, duration_secs: 60, steam_app: None };
        let file = |title: &str, starts: &[i64]| -> AppResult<(String, Vec<u8>)> {
            Ok((title.to_owned(), playtime::encode(title, &starts.iter().map(|s| span(*s)).collect::<Vec<_>>())?))
        };
        let db = library(&[("hades", "Hades"), ("ori", "Ori"), ("doom1", "Doom"), ("doom2", "DOOM"), ("gone", "Hades")])?;
        db.run_blocking(|c| Ok(c.execute("UPDATE games SET gone_at = 5 WHERE id = 'gone'", [])?))?;
        let rows = [
            (snap("a", "hades", "Hades", 1), "f-mine"),
            (snap("b", "laptop-hades", "Hades", 2), "f-laptop"),
            (snap("c", "laptop-hades", "Hades", 3), "f-laptop"),
            (snap("d", "old-hades", "Hades", 4), "f-old"),
            (snap("e", "gone", "Hades", 5), "f-gone"),
            (snap("f", "like", "Hades 2", 6), "f-like"),
            (snap("g", "laptop-doom", "Doom", 7), "f-doom"),
            (snap("h", "broken", "Hades", 8), "f-broken"),
        ];
        scanned(&db, &rows)?;
        let known: Vec<(String, u64, usize)> = rows.iter().map(|(_, folder)| ((*folder).to_owned(), 60, 1)).collect();
        db.run_blocking(|c| repo::replace_playtime(c, &known))?;
        let mut drive = FakeDrive::default();
        for (folder, title, starts) in
            [("f-mine", "Hades", vec![1]), ("f-laptop", "Hades", vec![100, 500]), ("f-old", "Hades", vec![100, 900]), ("f-like", "Hades 2", vec![2]), ("f-doom", "Doom", vec![3])]
        {
            drive.played.insert(folder.into(), file(title, &starts)?);
        }
        drive.played.insert("f-broken".into(), ("Hades".into(), b"not json".to_vec()));

        let hades = game("hades", "Hades");
        assert_eq!(played_elsewhere(&db, &drive, &hades, "f-mine").await?, [span(100), span(500), span(900)], "each session once");
        assert_eq!(drive.asked(), ["f-broken", "f-laptop", "f-old"], "one that cannot be read does not stop the others");
        // Nothing with that title, or two library games with it: Drive is not even asked.
        assert_eq!(played_elsewhere(&db, &drive, &game("ori", "Ori"), "f-ori").await?, []);
        assert_eq!(played_elsewhere(&db, &drive, &game("doom1", "Doom"), "f-x").await?, []);
        assert!(drive.asked().is_empty());

        // Linked to another game since the scan, or in the trash.
        drive.played.insert("f-laptop".into(), file("Celeste", &[100, 500])?);
        drive.played.remove("f-old");
        assert_eq!(played_elsewhere(&db, &drive, &hades, "f-mine").await?, []);
        Ok(())
    }

    /// Tidied up on drive.google.com after the scan: every backup of a new
    /// game with that name used to fail on the folder that is gone.
    #[tokio::test]
    async fn an_orphan_whose_folder_is_gone_is_forgotten_instead_of_adopted() -> AppResult<()> {
        let db = library(&[("hades", "Hades")])?;
        let left = |db: &Db| db.run_blocking(|c| Ok(repo::orphan_snapshots(c)?.len()));
        scanned(&db, &[(snap("a", "old-hades", "Hades", 1), "f-hades"), (snap("b", "old-ori", "Ori", 1), "f-ori")])?;
        let drive = FakeDrive::with(&[]);
        assert_eq!(adopt(&db, &drive, &game("hades", "Hades"), "old-hades").await?, None);
        assert_eq!(left(&db)?, 1, "only the row of the folder that is gone goes");

        // A second folder of the same orphan is still there.
        scanned(&db, &[(snap("a", "old-hades", "Hades", 1), "f-1"), (snap("b", "old-hades", "Hades", 2), "f-2")])?;
        let drive = FakeDrive::with(&[("f-2", "old-hades")]);
        assert_eq!(adopt(&db, &drive, &game("hades", "Hades"), "old-hades").await?.as_deref(), Some("f-2"));
        assert_eq!(db.run_blocking(|c| repo::snapshot_counts(c))?.get("hades"), Some(&1));

        // Another PC took it since the scan: it stays that PC's.
        scanned(&db, &[(snap("a", "old-hades", "Hades", 1), "f-1")])?;
        let drive = FakeDrive::with(&[("f-1", "laptop-hades")]);
        assert_eq!(adopt(&db, &drive, &game("hades", "Hades"), "old-hades").await?, None);
        assert_eq!(drive.label("f-1").as_deref(), Some("laptop-hades"));
        Ok(())
    }
}
