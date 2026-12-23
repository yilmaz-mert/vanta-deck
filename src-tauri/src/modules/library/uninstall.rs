//! Removes an installed game from the disk (Step 15.9).
//!
//! # Interface
//! - [`plan`]: how this game goes, or why it does not. Reads only.
//! - [`check`]: [`plan`]'s gates again, without measuring the folder: the
//!   confirmed dialog's second look.
//!   - [`Method::Steam`]: Steam removes it and asks the user itself.
//!   - [`Method::Own`]: the game's own Inno uninstaller does, in its own window.
//!   - [`Method::Windows`]: another installer registered the folder; only
//!     Windows' "Installed apps" page knows its command, we never run one.
//!     Xbox games always go this way: their package is Windows' own.
//!   - [`Method::Folder`]: nobody else feels responsible (the Vanta engine, a
//!     ready game): the folder is deleted, for good.
//!   - [`Method::Record`]: the folder is gone already; only the entry is left.
//! - [`run_own`]: starts the game's own uninstaller and waits for it.
//! - [`delete`]: deletes the folder of a [`Method::Folder`] plan.
//! - [`Removals`]: one removal at a time, whichever way it ends.
//!
//! The folder always comes from the library record. Before anything is
//! deleted it must pass the gates of a move (`mover::own_folder`: no link, no
//! drive root, no shared, personal or system folder, no other game in it;
//! `mover::holds_others`: nor one the library does not know), must not hold a
//! folder the user scans for games, and must not stand in the way of a
//! download, an install or a save backup (`core::held_folders`). A doubt that
//! is no evidence only warns ([`UninstallPlan::unsure`]).

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

use super::model::{Game, Store};
use super::mover::{self, Fence, MoveError};
use super::scanner;
use super::steam;
use super::tracker::{is_under, normalize_path};
use crate::core::busy::{BusyItem, BusyKind};
use crate::core::elevate::{self, StartPriority};
use crate::core::error::{AppError, AppResult, ErrorCode};
use crate::core::folder_move::resolved_or_gone;
use crate::core::folder_remove::{Removal, TreeSize, remove_tree, tree_size};
use crate::core::held_folders::{Held, Hold};
use crate::core::inno;

/// Names shown of what is in the folder, unless it is not clearly the game's.
const SHOWN_CONTENTS: usize = 6;
/// Inno's uninstaller works from a copy of itself and deletes the original
/// last, a moment after the process we started is gone.
const SETTLE: Duration = Duration::from_secs(10);
const SETTLE_TICK: Duration = Duration::from_millis(250);

/// Why a game was not removed. Nothing was deleted in any of these cases.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum UninstallError {
    #[error("Oyun çalışırken kaldırılamaz; önce oyunu kapat")]
    Running,
    #[error("Başka bir oyun kaldırılıyor; bitmesini bekle")]
    Busy,
    /// Another action on a game that is being removed.
    #[error("Oyun kaldırılıyor; bitince yeniden dene")]
    InProgress,
    #[error("Oyun Steam kütüphanesinde ama Steam kimliği bulunamadı; Steam'den kaldır")]
    Steam,
    #[error("Oyun klasörü bir bağlantı (symlink/junction); silinmez")]
    Link,
    #[error("Oyun klasörü ortak bir klasör, sistem klasörü ya da sürücünün kendisi; silinmez")]
    Shared,
    #[error("Bu klasörde kütüphanedeki başka bir oyun da var; önce onu kütüphaneden kaldır")]
    SharedWithGame,
    #[error("Bu klasör kütüphanedeki başka bir oyunun klasörünün içinde; silinseydi o oyun eksik kalırdı")]
    InsideOtherGame,
    #[error("Bu klasörün içinde indirmeler de var; silinmez")]
    HoldsDownload,
    #[error("Bu klasör şu an kullanılıyor (indirme, kurulum ya da kayıt yedekleme); bitince yeniden dene")]
    InUse,
    /// The record or the folder is not what the user was shown.
    #[error("Oyunun klasörü ya da kaldırma yolu değişti; pencereyi kapatıp yeniden aç")]
    Changed,
    /// Whether the game runs could not be found out.
    #[error("Oyunun çalışıp çalışmadığı anlaşılamadı; silinmedi")]
    Unchecked,
}

impl UninstallError {
    /// Codes are identities (`src/lib/error-text.ts`): never rename one.
    fn code(self) -> &'static str {
        match self {
            Self::Running => "uninstall.running",
            Self::Busy => "uninstall.busy",
            Self::InProgress => "uninstall.inProgress",
            Self::Steam => "uninstall.steam",
            Self::Link => "uninstall.link",
            Self::Shared => "uninstall.shared",
            Self::SharedWithGame => "uninstall.sharedWithGame",
            Self::InsideOtherGame => "uninstall.insideOtherGame",
            Self::HoldsDownload => "uninstall.holdsDownload",
            Self::InUse => "uninstall.inUse",
            Self::Changed => "uninstall.changed",
            Self::Unchecked => "uninstall.unchecked",
        }
    }
}

impl From<UninstallError> for AppError {
    fn from(err: UninstallError) -> Self {
        Self::InvalidCoded { message: err.to_string(), code: ErrorCode::new(err.code()) }
    }
}

// ── One removal at a time ─────────────────────────────────────────────────

struct Active {
    game_id: String,
    title: String,
    kind: BusyKind,
}

/// Cheap `Clone` handle over the single removal slot.
#[derive(Clone, Default)]
pub struct Removals {
    active: Arc<Mutex<Option<Active>>>,
}

/// The slot, held for one removal; free again when dropped.
pub struct RemovalSlot {
    active: Arc<Mutex<Option<Active>>>,
}

impl Drop for RemovalSlot {
    fn drop(&mut self) {
        *lock(&self.active) = None;
    }
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Removals {
    pub fn begin(&self, game: &Game, method: Method) -> Result<RemovalSlot, UninstallError> {
        let mut active = lock(&self.active);
        if active.is_some() {
            return Err(UninstallError::Busy);
        }
        // The game's own uninstaller goes on without the app; our deleting does not.
        let kind = if method == Method::Own { BusyKind::Uninstaller } else { BusyKind::GameRemoval };
        *active = Some(Active { game_id: game.id.clone(), title: game.title.clone(), kind });
        Ok(RemovalSlot { active: self.active.clone() })
    }

    pub fn is_removing(&self, game_id: &str) -> bool {
        lock(&self.active).as_ref().is_some_and(|a| a.game_id == game_id)
    }

    pub fn busy(&self) -> Option<BusyItem> {
        lock(&self.active).as_ref().map(|a| BusyItem { kind: a.kind, title: a.title.clone() })
    }

    /// Our own deleting is not at work (the game's own uninstaller may be).
    pub fn is_idle(&self) -> bool {
        lock(&self.active).as_ref().is_none_or(|a| a.kind != BusyKind::GameRemoval)
    }
}

// ── The plan ──────────────────────────────────────────────────────────────

/// Mirrored by `UninstallMethod` in `src/lib/tauri.ts`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Method {
    Steam,
    Own,
    Windows,
    Folder,
    Record,
}

/// What the dialog shows before anything happens. Mirrored by `UninstallPlan`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UninstallPlan {
    pub method: Method,
    /// As the library has it: what the user confirms.
    pub folder: String,
    pub files: u64,
    pub bytes: u64,
    /// Links and junctions in the folder: they (and it) stay.
    pub links: u64,
    /// The first names in the folder (all of them when `unsure`), folders first.
    pub contents: Vec<String>,
    pub more_contents: u64,
    /// The folder may hold more than this game (`scanner::may_hold_others`):
    /// the dialog says so, `contents` names everything.
    pub unsure: bool,
    /// File name of the game's own uninstaller.
    pub uninstaller: Option<String>,
}

/// Outcome of a removal. Mirrored by `UninstallReport`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UninstallReport {
    /// The game is not installed any more (Steam and Windows do not tell).
    pub gone: bool,
    pub files: u64,
    pub freed_bytes: u64,
    /// Files (and, after deleting, folders and links) still in the folder.
    pub left: u64,
    /// The game left the library too.
    pub record_removed: bool,
}

/// What this PC knows besides the game itself.
pub struct Surroundings {
    pub fence: Fence,
    /// Folders and exes of the rest of the library.
    pub others: Vec<String>,
    /// Folders the user scans for games.
    pub scan_roots: Vec<String>,
    pub held: Vec<Held>,
}

/// A plan and where the work happens.
#[derive(Debug)]
pub struct Route {
    pub plan: UninstallPlan,
    /// The folder the record leads to; empty for [`Method::Record`].
    pub folder: PathBuf,
    pub uninstaller: Option<PathBuf>,
    /// For [`Method::Steam`].
    pub steam_app_id: Option<u32>,
}

fn from_gate(err: MoveError) -> AppError {
    match err {
        MoveError::SourceLink => UninstallError::Link.into(),
        MoveError::SourceShared => UninstallError::Shared.into(),
        MoveError::SharedWithGame => UninstallError::SharedWithGame.into(),
        MoveError::InsideOtherGame => UninstallError::InsideOtherGame.into(),
        MoveError::Steam => UninstallError::Steam.into(),
        other => other.into(),
    }
}

/// `listed`: whether another installer registered a folder with Windows
/// (`inno::is_listed`; tests pass their own answer).
pub fn plan(game: &Game, around: &Surroundings, listed: &dyn Fn(&Path) -> bool) -> AppResult<Route> {
    route(game, around, listed, true)
}

/// Every gate of [`plan`], without walking the folder: `files`, `bytes`,
/// `links` and `contents` stay empty. No gate depends on that walk.
pub fn check(game: &Game, around: &Surroundings, listed: &dyn Fn(&Path) -> bool) -> AppResult<Route> {
    route(game, around, listed, false)
}

fn route(game: &Game, around: &Surroundings, listed: &dyn Fn(&Path) -> bool, measure: bool) -> AppResult<Route> {
    let stored = PathBuf::from(game.install_dir.trim());
    let bare = |method: Method| UninstallPlan {
        method,
        folder: game.install_dir.clone(),
        files: 0,
        bytes: 0,
        links: 0,
        contents: Vec::new(),
        more_contents: 0,
        unsure: false,
        uninstaller: None,
    };
    // Not `exists`: a folder that cannot be looked at is not a missing one.
    let missing = std::fs::symlink_metadata(&stored).is_err_and(|err| err.kind() == std::io::ErrorKind::NotFound);
    if missing {
        return Ok(Route { plan: bare(Method::Record), folder: PathBuf::new(), uninstaller: None, steam_app_id: None });
    }
    // An Xbox game's package is Windows' own: only its "Installed apps" page removes it.
    if game.store == Some(Store::Xbox) {
        return Ok(Route { plan: bare(Method::Windows), folder: stored, uninstaller: None, steam_app_id: None });
    }
    if mover::is_steam_managed(game) {
        let app_id = game.steam_app_id.or_else(|| steam::app_id_for(&stored)).ok_or(UninstallError::Steam)?;
        return Ok(Route { plan: bare(Method::Steam), folder: stored, uninstaller: None, steam_app_id: Some(app_id) });
    }
    let folder = mover::own_folder(&game.install_dir, &around.fence, &around.others).map_err(from_gate)?;
    let uninstaller = inno::uninstaller_in(&folder);
    let method = match uninstaller {
        Some(_) => Method::Own,
        None if listed(&stored) || listed(&folder) => Method::Windows,
        None => Method::Folder,
    };
    if method == Method::Folder {
        deletable(game, &folder, around)?;
    } else if around.held.iter().any(|held| held.hold == Hold::InUse && held.blocks(&folder)) {
        return Err(UninstallError::InUse.into());
    }
    let mut plan = UninstallPlan {
        uninstaller: uninstaller.as_deref().and_then(Path::file_name).map(|name| name.to_string_lossy().into_owned()),
        ..bare(method)
    };
    if measure {
        let TreeSize { files, bytes, links } = tree_size(&folder);
        let unsure = method == Method::Folder && unsure(game, &stored, around);
        let (contents, more_contents) = contents_of(&folder, if unsure { usize::MAX } else { SHOWN_CONTENTS });
        plan = UninstallPlan { files, bytes, links, contents, more_contents, unsure, ..plan };
    }
    Ok(Route { plan, folder, uninstaller, steam_app_id: None })
}

/// A comparable spelling: links and short names resolved, lower case.
fn key(path: &Path) -> String {
    normalize_path(&resolved_or_gone(path).to_string_lossy())
}

/// Nothing speaks against deleting the folder, but it may not be the game's alone.
fn unsure(game: &Game, folder: &Path, around: &Surroundings) -> bool {
    let own = key(folder);
    let scanned = around.scan_roots.iter().any(|root| key(Path::new(root)) == own);
    game.store.is_none() && scanner::may_hold_others(folder, Path::new(&game.exe_path), scanned)
}

/// The gates only deleting has, on top of `mover::own_folder`.
fn deletable(game: &Game, folder: &Path, around: &Surroundings) -> Result<(), UninstallError> {
    let own = key(folder);
    if mover::holds_others(game, folder) {
        return Err(UninstallError::Shared);
    }
    if around.fence.trees.iter().any(|tree| is_under(&own, &key(tree))) {
        return Err(UninstallError::Shared);
    }
    // One game's own folder may have been scanned; a folder around others not.
    if around.scan_roots.iter().any(|root| is_under(&key(Path::new(root)), &own)) {
        return Err(UninstallError::Shared);
    }
    match around.held.iter().find(|held| held.blocks(folder)) {
        Some(held) if held.hold == Hold::InUse => Err(UninstallError::InUse),
        Some(_) => Err(UninstallError::HoldsDownload),
        None => Ok(()),
    }
}

fn contents_of(folder: &Path, shown: usize) -> (Vec<String>, u64) {
    let Ok(read) = std::fs::read_dir(folder) else { return (Vec::new(), 0) };
    let mut names: Vec<(bool, String)> = read
        .filter_map(Result::ok)
        .map(|entry| (!entry.file_type().is_ok_and(|kind| kind.is_dir()), entry.file_name().to_string_lossy().into_owned()))
        .collect();
    names.sort_by_key(|(is_file, name)| (*is_file, name.to_lowercase()));
    let more = names.len().saturating_sub(shown) as u64;
    (names.into_iter().take(shown).map(|(_, name)| name).collect(), more)
}

// ── The work ──────────────────────────────────────────────────────────────

/// Deletes the folder of a [`Method::Folder`] route. Blocking.
pub fn delete(route: &Route) -> UninstallReport {
    let Removal { files, freed_bytes, left } = remove_tree(&route.folder);
    UninstallReport { gone: left == 0, files, freed_bytes, left, record_removed: false }
}

/// Starts the game's own uninstaller in its own window (through UAC when it
/// demands that) and waits until it closed. What it left is counted, not
/// deleted: saves and mods may be in it. Blocking.
pub fn run_own(route: &Route) -> AppResult<UninstallReport> {
    let exe = route.uninstaller.as_deref().ok_or(UninstallError::Changed)?;
    let before = tree_size(&route.folder);
    let code = start_and_wait(exe)?;
    let deadline = Instant::now() + SETTLE;
    while code == Some(0) && exe.exists() && Instant::now() < deadline {
        std::thread::sleep(SETTLE_TICK);
    }
    tracing::info!(?code, gone = !exe.exists(), "the game's own uninstaller closed");
    Ok(after_own(route, exe, before))
}

/// Waits inside this call; no argument is ever given. Started away from the
/// game's folder, which its working directory would otherwise hold open.
fn start_and_wait(exe: &Path) -> AppResult<Option<i32>> {
    let away = std::env::temp_dir();
    let spawned =
        Command::new(exe).current_dir(&away).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn();
    match spawned {
        Ok(mut child) => Ok(child.wait()?.code()),
        Err(err) if elevate::needs_elevation(&err) => Ok(elevate::spawn_elevated_waiting(exe, &away, "", StartPriority::Normal)?.wait()),
        Err(err) => Err(err.into()),
    }
}

/// The folder read again after the uninstaller: gone when its uninstaller is.
/// `before`: the folder as it was when the uninstaller started.
fn after_own(route: &Route, exe: &Path, before: TreeSize) -> UninstallReport {
    if exe.exists() {
        return UninstallReport { left: tree_size(&route.folder).files, ..UninstallReport::default() };
    }
    let rest = tree_size(&route.folder);
    if rest.files + rest.links == 0 {
        // Nothing but empty folders.
        remove_tree(&route.folder);
    }
    UninstallReport {
        gone: true,
        files: before.files.saturating_sub(rest.files),
        freed_bytes: before.bytes.saturating_sub(rest.bytes),
        left: rest.files + rest.links,
        record_removed: false,
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;
    use crate::core::db::Db;
    use crate::core::folder_move::resolved;
    use crate::core::links::is_link;
    use crate::core::test_support::{junction, scratch};
    use crate::modules::library::model::NewGame;
    use crate::modules::library::repo;

    fn text(path: &Path) -> String {
        path.to_string_lossy().into_owned()
    }

    fn record(dir: &Path, steam_app_id: Option<u32>) -> AppResult<Game> {
        let db = Db::open_in_memory()?;
        let game = NewGame { title: "Hades".into(), exe_path: text(&dir.join("h.exe")), install_dir: text(dir) };
        db.run_blocking(|c| {
            let (_, ids) = repo::insert_games(c, &[game], 1)?;
            if let Some(app_id) = steam_app_id {
                repo::set_steam_app_id(c, &ids[0], app_id)?;
            }
            repo::get_game(c, &ids[0])
        })
    }

    fn alone() -> Surroundings {
        Surroundings { fence: Fence::default(), others: Vec::new(), scan_roots: Vec::new(), held: Vec::new() }
    }

    const UNLISTED: &dyn Fn(&Path) -> bool = &|_| false;

    /// `<base>\Oyunlar\Hades` with two files.
    struct Bench {
        base: PathBuf,
        dir: PathBuf,
    }

    impl Bench {
        fn new(name: &str) -> AppResult<Self> {
            let base = resolved(&scratch(name)?)?;
            let dir = base.join("Oyunlar").join("Hades");
            fs::create_dir_all(dir.join("data"))?;
            fs::write(dir.join("h.exe"), b"game")?;
            fs::write(dir.join("data").join("level0"), b"level")?;
            Ok(Self { base, dir })
        }

        fn plan(&self, around: &Surroundings) -> AppResult<Route> {
            plan(&record(&self.dir, None)?, around, UNLISTED)
        }

        fn clean(self) -> AppResult<()> {
            fs::remove_dir_all(self.base)?;
            Ok(())
        }
    }

    fn code_of<T>(result: AppResult<T>) -> String {
        result.err().and_then(|err| err.code()).map(|code| code.code).unwrap_or_default()
    }

    #[test]
    fn a_game_without_an_uninstaller_is_deleted_with_its_folder() -> AppResult<()> {
        let bench = Bench::new("gone-folder")?;
        let neighbour = bench.base.join("Oyunlar").join("Hades II");
        fs::create_dir(&neighbour)?;
        let route = bench.plan(&alone())?;
        assert_eq!((route.plan.method, route.plan.files, route.plan.bytes, route.plan.links), (Method::Folder, 2, 9, 0));
        assert_eq!(route.plan.folder, text(&bench.dir), "what the user confirms");
        assert_eq!((route.plan.contents.as_slice(), route.plan.more_contents), (["data".to_owned(), "h.exe".to_owned()].as_slice(), 0));
        assert!(bench.dir.join("h.exe").exists(), "a plan touches nothing");
        let checked = check(&record(&bench.dir, None)?, &alone(), UNLISTED)?;
        assert_eq!((checked.plan.method, checked.plan.folder.as_str(), checked.folder.as_path()), (Method::Folder, route.plan.folder.as_str(), route.folder.as_path()));
        assert_eq!((checked.plan.files, checked.plan.bytes, checked.plan.contents.len()), (0, 0, 0), "the second look does not walk the folder");

        assert_eq!(delete(&route), UninstallReport { gone: true, files: 2, freed_bytes: 9, left: 0, record_removed: false });
        assert!(!bench.dir.exists() && neighbour.is_dir());
        let after = bench.plan(&alone())?;
        assert_eq!(after.plan.method, Method::Record, "only the entry is left");
        bench.clean()
    }

    #[test]
    fn links_in_the_folder_stay_and_so_does_the_game_s_entry() -> AppResult<()> {
        let bench = Bench::new("gone-links")?;
        let outside = bench.base.join("outside");
        fs::create_dir(&outside)?;
        fs::write(outside.join("precious.txt"), b"keep me")?;
        junction(&bench.dir.join("mods"), &outside)?;
        let route = bench.plan(&alone())?;
        assert_eq!(route.plan.links, 1);
        let report = delete(&route);
        assert!(!report.gone && report.left == 2 && report.files == 2, "{report:?}");
        assert!(fs::symlink_metadata(bench.dir.join("mods")).is_ok_and(|m| is_link(&m)));
        assert_eq!(fs::read(outside.join("precious.txt"))?, b"keep me");
        fs::remove_dir(bench.dir.join("mods"))?;
        bench.clean()
    }

    #[test]
    fn an_xbox_game_is_left_to_windows_and_nothing_is_deleted() -> AppResult<()> {
        let bench = Bench::new("gone-xbox")?;
        let mut game = record(&bench.dir, None)?;
        game.store = Some(Store::Xbox);
        game.store_id = Some("Microsoft.Ara_8wekyb3d8bbwe!Game".into());
        let route = plan(&game, &alone(), UNLISTED)?;
        assert_eq!((route.plan.method, route.plan.files), (Method::Windows, 0));
        assert!(bench.dir.join("h.exe").exists());
        bench.clean()
    }

    #[test]
    fn steam_and_other_installers_are_left_to_remove_their_own() -> AppResult<()> {
        let bench = Bench::new("gone-others")?;
        let route = plan(&record(&bench.dir, Some(1_145_360))?, &alone(), UNLISTED)?;
        assert_eq!((route.plan.method, route.steam_app_id), (Method::Steam, Some(1_145_360)));

        let common = bench.base.join("steamapps").join("common").join("Hades");
        fs::create_dir_all(&common)?;
        assert_eq!(code_of(plan(&record(&common, None)?, &alone(), UNLISTED)), "uninstall.steam", "no id, and never deleted by us");

        let listed = |dir: &Path| dir.ends_with("Hades");
        let route = plan(&record(&bench.dir, None)?, &alone(), &listed)?;
        assert_eq!(route.plan.method, Method::Windows);

        fs::write(bench.dir.join("unins000.exe"), b"x")?;
        fs::write(bench.dir.join("unins000.dat"), b"x")?;
        let route = plan(&record(&bench.dir, None)?, &alone(), &listed)?;
        assert_eq!((route.plan.method, route.plan.uninstaller.as_deref()), (Method::Own, Some("unins000.exe")));
        bench.clean()
    }

    #[test]
    fn what_the_own_uninstaller_left_is_counted_not_deleted() -> AppResult<()> {
        let bench = Bench::new("gone-own")?;
        let exe = bench.dir.join("unins000.exe");
        fs::write(&exe, b"x")?;
        fs::write(bench.dir.join("unins000.dat"), b"x")?;
        let route = check(&record(&bench.dir, None)?, &alone(), UNLISTED)?;
        let before = tree_size(&bench.dir);
        let still = after_own(&route, &exe, before);
        assert!(!still.gone && still.left == 4, "closed without removing: {still:?}");

        for removed in ["unins000.exe", "unins000.dat", "h.exe"] {
            fs::remove_file(bench.dir.join(removed))?;
        }
        let report = after_own(&route, &exe, before);
        assert_eq!((report.gone, report.files, report.left), (true, 3, 1));
        assert!(bench.dir.join("data").join("level0").exists(), "left for the user to decide");
        assert_eq!(bench.plan(&alone())?.plan.method, Method::Folder, "what is left can be deleted next");

        fs::remove_file(bench.dir.join("data").join("level0"))?;
        assert_eq!(after_own(&route, &exe, before).left, 0);
        assert!(!bench.dir.exists(), "empty folders are not worth a question");
        bench.clean()
    }

    #[test]
    fn folders_that_are_not_only_the_game_s_are_refused() -> AppResult<()> {
        let bench = Bench::new("gone-gates")?;
        let with = |change: &dyn Fn(&mut Surroundings)| {
            let mut around = alone();
            change(&mut around);
            code_of(bench.plan(&around))
        };
        let below = bench.dir.join("data");
        assert_eq!(with(&|s| s.fence.personal = vec![below.clone()]), "uninstall.shared", "holds a personal folder");
        assert_eq!(with(&|s| s.fence.trees = vec![bench.base.clone()]), "uninstall.shared", "inside Windows");
        assert_eq!(with(&|s| s.others = vec![text(&below.join("other.exe"))]), "uninstall.sharedWithGame");
        assert_eq!(with(&|s| s.others = vec![text(&bench.base.join("Oyunlar")), text(&bench.base.join("Oyunlar").join("a.exe"))]), "", "a loose exe beside it");
        let part = record(&below, None)?;
        let outer = Surroundings { others: vec![text(&bench.dir), text(&bench.dir.join("h.exe"))], ..alone() };
        assert_eq!(code_of(plan(&part, &outer, UNLISTED)), "uninstall.insideOtherGame", "a second record for a part of it");
        assert_eq!(with(&|s| s.scan_roots = vec![text(&below)]), "uninstall.shared", "a collection of games");
        assert_eq!(with(&|s| s.scan_roots = vec![text(&bench.dir), text(&bench.base)]), "", "its own folder, or one around it, was scanned");

        let held = |folder: &Path, hold: Hold| Held { folder: folder.to_path_buf(), hold };
        assert_eq!(with(&|s| s.held = vec![held(&below, Hold::Own)]), "uninstall.holdsDownload");
        assert_eq!(with(&|s| s.held = vec![held(&bench.dir, Hold::Shared)]), "uninstall.holdsDownload", "the download folder itself");
        assert_eq!(with(&|s| s.held = vec![held(&bench.dir, Hold::Own)]), "", "a ready game is its own download");
        assert_eq!(with(&|s| s.held = vec![held(&bench.dir, Hold::InUse)]), "uninstall.inUse");
        assert_eq!(with(&|s| s.held = vec![held(&bench.base, Hold::Shared)]), "", "games next to the downloads");

        let link = bench.base.join("Oyunlar").join("Linked");
        junction(&link, &bench.dir)?;
        assert_eq!(code_of(plan(&record(&link, None)?, &alone(), UNLISTED)), "uninstall.link");
        fs::remove_dir(&link)?;

        let pc = Surroundings { fence: Fence::of_this_pc(), ..alone() };
        let root = std::env::var_os("SystemDrive").map(|d| PathBuf::from(format!("{}\\", d.to_string_lossy())));
        let windows = std::env::var_os("SystemRoot").map(PathBuf::from);
        for shared in [dirs::home_dir(), dirs::download_dir(), root, windows.clone(), windows.map(|w| w.join("System32").join("drivers"))] {
            let Some(shared) = shared.filter(|dir| dir.is_dir()) else { continue };
            // Only the gates run: a refusal comes before anything is measured.
            assert_eq!(code_of(plan(&record(&shared, None)?, &pc, UNLISTED)), "uninstall.shared", "{}", shared.display());
        }
        assert!(bench.dir.join("h.exe").exists());
        bench.clean()
    }

    /// A folder with a loose exe that was added by hand, among other things.
    fn collection(base: &Path, name: &str, files: &[&str]) -> AppResult<Game> {
        let dir = base.join(name);
        for file in ["h.exe"].iter().chain(files) {
            let path = dir.join(file);
            fs::create_dir_all(path.parent().unwrap_or(&dir))?;
            fs::write(path, b"x")?;
        }
        record(&dir, None)
    }

    #[test]
    fn a_folder_around_other_games_is_refused_whatever_it_is_called() -> AppResult<()> {
        let base = resolved(&scratch("gone-collection")?)?;
        let games = ["Other\\Other.exe", "Third\\Third.exe", "notes.txt"];
        for name in ["Oyunlar", "Karisik"] {
            let game = collection(&base, name, &games)?;
            assert_eq!(code_of(plan(&game, &alone(), UNLISTED)), "uninstall.shared", "{name}");
            let around = Surroundings { scan_roots: vec![game.install_dir.clone()], ..alone() };
            assert_eq!(code_of(check(&game, &around, UNLISTED)), "uninstall.shared", "{name}: the folder the user scans");
        }
        // Its own uninstaller takes only its own files.
        fs::write(base.join("Karisik").join("unins000.exe"), b"x")?;
        fs::write(base.join("Karisik").join("unins000.dat"), b"x")?;
        assert_eq!(plan(&record(&base.join("Karisik"), None)?, &alone(), UNLISTED)?.plan.method, Method::Own);
        assert!(base.join("Karisik").join("Other").join("Other.exe").exists());
        fs::remove_dir_all(base)?;
        Ok(())
    }

    #[test]
    fn a_doubt_about_the_folder_is_said_and_everything_in_it_is_named() -> AppResult<()> {
        let base = resolved(&scratch("gone-unsure")?)?;
        let files = ["Notes\\x.txt", "a.zip", "b.zip", "c.zip", "d.zip", "e.zip", "f.zip"];
        let route = plan(&collection(&base, "Karisik", &files)?, &alone(), UNLISTED)?;
        assert_eq!((route.plan.method, route.plan.unsure), (Method::Folder, true));
        assert_eq!((route.plan.contents.len(), route.plan.more_contents), (8, 0));

        let bench = Bench::new("gone-sure")?;
        assert!(!bench.plan(&alone())?.plan.unsure, "a game's own folder");
        fs::remove_file(bench.dir.join("h.exe"))?;
        let left = bench.plan(&alone())?;
        assert_eq!((left.plan.method, left.plan.unsure), (Method::Folder, false), "what an uninstaller left");
        fs::remove_dir_all(base)?;
        bench.clean()
    }

    #[test]
    fn one_removal_at_a_time_and_quitting_asks_only_about_our_own() -> AppResult<()> {
        let game = record(Path::new(r"Q:\Games\Hades"), None)?;
        let removals = Removals::default();
        let slot = removals.begin(&game, Method::Folder)?;
        assert_eq!(removals.begin(&game, Method::Folder).err(), Some(UninstallError::Busy));
        assert!(removals.is_removing(&game.id) && !removals.is_removing("other") && !removals.is_idle());
        assert_eq!(removals.busy().map(|item| item.kind), Some(BusyKind::GameRemoval));
        drop(slot);
        assert!(removals.is_idle() && removals.busy().is_none());
        let _slot = removals.begin(&game, Method::Own)?;
        assert_eq!(removals.busy().map(|item| item.kind), Some(BusyKind::Uninstaller));
        assert!(removals.is_idle(), "the uninstaller goes on without the app");
        Ok(())
    }

    #[test]
    fn refusals_reach_the_frontend_with_their_code() -> Result<(), serde_json::Error> {
        let json = serde_json::to_value(AppError::from(UninstallError::HoldsDownload))?;
        assert_eq!((&json["kind"], &json["code"]), (&"invalidInput".into(), &"uninstall.holdsDownload".into()));
        Ok(())
    }
}
