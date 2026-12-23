//! Moves one library game's folder to another place (Step 7.1), so that at
//! every moment a whole copy of the game exists and the library points at it.
//!
//! # Interface
//! - [`Mover::begin`] takes the single move slot (one move at a time, however
//!   it ends); [`Mover::cancel`] asks the running one to stop.
//! - [`is_steam_managed`], [`runs_inside`], [`own_folder`], [`holds_others`],
//!   [`plan`]: the gates; the first four also guard deleting (`uninstall`).
//!   `plan` turns the stored folder and the picked parent into a [`Route`], or
//!   refuses: links, drive roots and shared or personal folders as the
//!   source; system folders, Steam's own games folder, the same place, a
//!   folder inside the game (or holding it) and a taken name as the
//!   destination.
//! - [`may_be_own`]: whether a folder above a hand-picked exe may be its game's.
//! - [`held_back`]: whether another module uses either end of a [`Route`]
//!   (`core::held_folders`).
//! - [`transfer`]: the work itself (`core::folder_move`): copy, verify, point
//!   the library at the copy, and only then delete the source.
//! - [`relocated`]: a path inside the old folder → its place in the new one.
//! - [`store_record_left_behind`]: whether the game's store keeps a record of
//!   the folder that the move leaves pointing at the old place.

use std::fs;
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use super::model::Game;
use super::scanner;
use super::steam;
use super::stores::Store;
use super::tracker::{GameFingerprint, ProcessInfo, claimable_dir, is_under, normalize_path};
pub use crate::core::folder_move::{MoveError, MoveProgress, Route, transfer};
use crate::core::folder_move::{io_failed, is_free, resolved, resolved_or_gone};
use crate::core::held_folders::{Held, Hold};
use crate::core::links::is_link;

// ── One move at a time ────────────────────────────────────────────────────

struct Active {
    game_id: String,
    title: String,
    cancel: Arc<AtomicBool>,
}

/// Cheap `Clone` handle over the single move slot.
#[derive(Clone, Default)]
pub struct Mover {
    active: Arc<Mutex<Option<Active>>>,
}

/// The slot, held for one move; free again when dropped.
pub struct MoveSlot {
    active: Arc<Mutex<Option<Active>>>,
    cancel: Arc<AtomicBool>,
}

impl MoveSlot {
    pub fn cancel_flag(&self) -> &AtomicBool {
        &self.cancel
    }
}

impl Drop for MoveSlot {
    fn drop(&mut self) {
        *lock(&self.active) = None;
    }
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Mover {
    pub fn begin(&self, game_id: &str, title: &str) -> Result<MoveSlot, MoveError> {
        let mut active = lock(&self.active);
        if active.is_some() {
            return Err(MoveError::Busy);
        }
        let cancel = Arc::new(AtomicBool::new(false));
        *active = Some(Active { game_id: game_id.to_owned(), title: title.to_owned(), cancel: cancel.clone() });
        Ok(MoveSlot { active: self.active.clone(), cancel })
    }

    pub fn is_moving(&self, game_id: &str) -> bool {
        lock(&self.active).as_ref().is_some_and(|a| a.game_id == game_id)
    }

    /// The title of the game being moved, if any.
    pub fn moving(&self) -> Option<String> {
        lock(&self.active).as_ref().map(|a| a.title.clone())
    }

    /// Asks the move of `game_id` to stop; `false` when it is not moving.
    /// Once the library points at the copy there is nothing left to cancel.
    pub fn cancel(&self, game_id: &str) -> bool {
        match lock(&self.active).as_ref().filter(|a| a.game_id == game_id) {
            Some(active) => {
                active.cancel.store(true, Ordering::SeqCst);
                true
            }
            None => false,
        }
    }

    /// Asks whatever runs to stop (the app is closing).
    pub fn cancel_any(&self) {
        if let Some(active) = lock(&self.active).as_ref() {
            active.cancel.store(true, Ordering::SeqCst);
        }
    }

    pub fn is_idle(&self) -> bool {
        lock(&self.active).is_none()
    }
}

// ── Gates ─────────────────────────────────────────────────────────────────

/// Steam keeps its own record of where the game is (`appmanifest_*.acf`):
/// only Steam may move it.
pub fn is_steam_managed(game: &Game) -> bool {
    game.steam_app_id.is_some() || steam::in_steam_library(&game.install_dir)
}

/// Whether the game's store keeps its own record of the folder, which a move
/// leaves pointing at the old place: Epic's manifest, GOG's and Ubisoft's
/// registry keys. Those records are never written (that needs admin, and they
/// are another program's data): the user is told before, and starting through
/// the store is turned off after. Steam and Xbox games are refused before this;
/// a game of no store has no such record.
pub fn store_record_left_behind(store: Option<Store>) -> bool {
    matches!(store, Some(Store::Epic | Store::Gog | Store::Ubisoft))
}

/// Whether anything of the game runs, tracked by us or not: one of its own
/// processes, or any program inside its folder.
pub fn runs_inside(procs: &[ProcessInfo], game: &Game, source: &Path) -> bool {
    running_inside(procs, game, source).is_some()
}

/// The first process [`runs_inside`] finds.
pub fn running_inside<'a>(procs: &'a [ProcessInfo], game: &Game, source: &Path) -> Option<&'a ProcessInfo> {
    let own = GameFingerprint::new(&game.exe_path, &game.install_dir);
    let dirs = [normalize_path(&game.install_dir), normalize_path(&source.to_string_lossy())];
    procs.iter().find(|p| own.claim(p).is_some() || p.exe.as_deref().is_some_and(|exe| dirs.iter().any(|dir| is_under(exe, dir))))
}

/// Folders a move must keep away from.
#[derive(Debug, Clone, Default)]
pub struct Fence {
    /// Nothing is moved into these or anything below them (Windows).
    pub trees: Vec<PathBuf>,
    /// Nothing is moved directly into these (Program Files, the system
    /// drive's root); a folder below them is fine.
    pub exactly: Vec<PathBuf>,
    /// A source that is or holds one of these is not a game's own folder
    /// (the user's profile, Desktop, Downloads, the app itself…).
    pub personal: Vec<PathBuf>,
}

impl Fence {
    pub fn of_this_pc() -> Self {
        let var = |name: &str| std::env::var_os(name).map(PathBuf::from);
        let mut exactly: Vec<PathBuf> =
            ["ProgramFiles", "ProgramFiles(x86)", "ProgramW6432", "ProgramData"].into_iter().filter_map(var).collect();
        if let Some(drive) = var("SystemDrive") {
            // `C:` names the current folder on that drive; the root is `C:\`.
            let root = PathBuf::from(format!("{}\\", drive.to_string_lossy()));
            exactly.push(root.join("Users"));
            exactly.push(root);
        }
        let trees: Vec<PathBuf> = ["SystemRoot", "windir"].into_iter().filter_map(var).collect();
        let own_folder = std::env::current_exe().ok().and_then(|exe| exe.parent().map(Path::to_path_buf));
        let personal = [
            dirs::home_dir(),
            dirs::desktop_dir(),
            dirs::document_dir(),
            dirs::download_dir(),
            dirs::picture_dir(),
            dirs::video_dir(),
            dirs::audio_dir(),
            dirs::public_dir(),
            dirs::data_dir(),
            dirs::data_local_dir(),
            own_folder,
        ];
        let clouds = ["OneDrive", "OneDriveConsumer", "OneDriveCommercial"].into_iter().filter_map(var);
        let personal = personal.into_iter().flatten().chain(clouds).chain(trees.iter().cloned()).chain(exactly.iter().cloned()).collect();
        Self { trees, exactly, personal }
    }
}

/// A comparable spelling: links and short names resolved, lower case.
fn key(path: &Path) -> String {
    normalize_path(&resolved_or_gone(path).to_string_lossy())
}

/// Whether `folder` lies in another record's game. A record of a loose exe
/// names a folder of games, not a game's: what lies in it stands on its own.
fn is_part_of(folder: &str, other: &Path) -> bool {
    let other_key = key(other);
    is_under(folder, &other_key) && claimable_dir(&other_key).is_some() && !scanner::holds_several_games(other, None)
}

/// The folder a record leads to, resolved, when it is the game's own: real (no
/// link), not Steam's, not a drive root, not a shared or personal folder and
/// neither one that holds another game nor a part of one. Asked before it is
/// moved and before it is deleted (`uninstall`). `others`: folders and exes of
/// the rest of the library.
pub fn own_folder(install_dir: &str, fence: &Fence, others: &[String]) -> Result<PathBuf, MoveError> {
    let stored = PathBuf::from(install_dir.trim());
    if !stored.is_absolute() {
        return Err(MoveError::SourceMissing);
    }
    let meta = fs::symlink_metadata(&stored).map_err(|_| MoveError::SourceMissing)?;
    if is_link(&meta) {
        return Err(MoveError::SourceLink);
    }
    if !meta.is_dir() {
        return Err(MoveError::SourceMissing);
    }
    let source = resolved(&stored).map_err(|err| io_failed(&err))?;
    if steam::in_steam_library(&source.to_string_lossy()) {
        return Err(MoveError::Steam);
    }
    let source_key = normalize_path(&source.to_string_lossy());
    let in_source = |path: &str| path == source_key || is_under(path, &source_key);
    if claimable_dir(&source_key).is_none() || fence.personal.iter().any(|p| in_source(&key(p))) {
        return Err(MoveError::SourceShared);
    }
    if others.iter().any(|path| in_source(&key(Path::new(path)))) {
        return Err(MoveError::SharedWithGame);
    }
    if others.iter().any(|path| is_part_of(&source_key, Path::new(path))) {
        return Err(MoveError::InsideOtherGame);
    }
    if source.file_name().is_none() { Err(MoveError::SourceShared) } else { Ok(source) }
}

/// Whether `dir`, above a hand-picked exe, may be recorded as its game's
/// folder (`scanner::game_root`): not a shared or personal one, not one the
/// user scans for games, and no other game in it. Blocking.
pub fn may_be_own(dir: &Path, fence: &Fence, scan_roots: &[String], others: &[String]) -> bool {
    let own = key(dir);
    let holds = |path: &Path| {
        let path = key(path);
        path == own || is_under(&path, &own)
    };
    claimable_dir(&own).is_some()
        && !fence.personal.iter().any(|p| holds(p))
        && !scan_roots.iter().chain(others).any(|p| holds(Path::new(p)))
        && !scanner::holds_game_beside(dir)
}

/// Whether other games, in the library or not, lie in the folder the game's
/// record leads to. Asked before Vanta moves or deletes it; the game's own
/// uninstaller takes only its own files. A store's word on the folder is not
/// doubted. Blocking.
pub fn holds_others(game: &Game, folder: &Path) -> bool {
    game.store.is_none() && scanner::holds_several_games(folder, Some(Path::new(&game.exe_path)))
}

/// Checks both ends of a move without changing anything. `others`: as for
/// [`own_folder`].
pub fn plan(install_dir: &str, target_parent: &str, fence: &Fence, others: &[String]) -> Result<Route, MoveError> {
    let source = own_folder(install_dir, fence, others)?;
    let source_key = normalize_path(&source.to_string_lossy());
    let (Some(name), Some(home)) = (source.file_name(), source.parent()) else {
        return Err(MoveError::SourceShared);
    };

    let picked = PathBuf::from(target_parent.trim());
    if !picked.is_absolute() || picked.components().any(|c| matches!(c, Component::ParentDir)) || !picked.is_dir() {
        return Err(MoveError::TargetInvalid);
    }
    let parent = resolved(&picked).map_err(|_| MoveError::TargetInvalid)?;
    let parent_key = normalize_path(&parent.to_string_lossy());
    let in_tree = fence.trees.iter().map(|t| key(t)).any(|tree| parent_key == tree || is_under(&parent_key, &tree));
    if in_tree || fence.exactly.iter().any(|e| key(e) == parent_key) {
        return Err(MoveError::TargetSystem);
    }
    if parent_key == normalize_path(&home.to_string_lossy()) {
        return Err(MoveError::SameFolder);
    }
    let dest = parent.join(name);
    let dest_key = normalize_path(&dest.to_string_lossy());
    if parent_key == source_key || is_under(&parent_key, &source_key) || dest_key == source_key || is_under(&source_key, &dest_key) {
        return Err(MoveError::Overlap);
    }
    // It would count as Steam's from then on, and Steam does not know it.
    if steam::in_steam_library(&dest_key) {
        return Err(MoveError::TargetSteam);
    }
    if !is_free(&dest).map_err(|err| io_failed(&err))? {
        return Err(MoveError::TargetExists);
    }
    Ok(Route { source, dest })
}

/// Refuses a move while something else uses either end of it: a folder of
/// everybody's downloads in the game's, or files being read or written
/// (a download, sharing, an install, a save backup). A finished download may
/// be the game's folder or lie in it: it goes along.
pub fn held_back(route: &Route, held: &[Held]) -> Result<(), MoveError> {
    for held in held {
        match held.hold {
            Hold::Shared if held.blocks(&route.source) => return Err(MoveError::SourceShared),
            Hold::InUse(_) if held.blocks(&route.source) || held.blocks(&route.dest) => return Err(MoveError::InUse),
            _ => {}
        }
    }
    Ok(())
}

/// Free bytes of the drive `path` is on; `None` when Windows does not say.
pub fn free_space(path: &Path) -> Option<u64> {
    let refresh = sysinfo::DiskRefreshKind::nothing().with_storage();
    let disks = sysinfo::Disks::new_with_refreshed_list_specifics(refresh).ok()?;
    let wanted = normalize_path(&path.to_string_lossy());
    disks
        .iter()
        .map(|d| (normalize_path(&d.mount_point().to_string_lossy()), d.available_space()))
        .filter(|(mount, _)| wanted == *mount || is_under(&wanted, mount))
        // A drive mounted into a folder is more specific than the one around it.
        .max_by_key(|(mount, _)| mount.len())
        .map(|(_, free)| free)
}

/// The moved folder's old paths, for those who wrote it down: the real one, and
/// the library's own spelling when that led there through a link.
pub fn old_spellings(install_dir: &str, route: &Route) -> Vec<String> {
    let real = route.source.to_string_lossy().into_owned();
    let stored = install_dir.trim();
    if normalize_path(stored) == normalize_path(&real) { vec![real] } else { vec![real, stored.to_owned()] }
}

/// `path` with the folder `from` replaced by `to` (Windows case rules);
/// `None` when it is not inside `from`.
pub fn relocated(path: &str, from: &Path, to: &Path) -> Option<PathBuf> {
    let mut rest = Path::new(path).components();
    for expected in from.components() {
        let found = rest.next()?;
        if found.as_os_str().to_string_lossy().to_lowercase() != expected.as_os_str().to_string_lossy().to_lowercase() {
            return None;
        }
    }
    (!rest.as_path().as_os_str().is_empty()).then(|| to.join(rest.as_path()))
}

#[cfg(test)]
mod tests {
    use std::fs::OpenOptions;
    use std::os::windows::fs::OpenOptionsExt;

    use super::*;
    use crate::core::db::Db;
    use crate::core::error::{AppError, AppResult};
    use crate::core::folder_move::{COPY_BUFFER, Inventory, MovePhase, SPACE_MARGIN};
    use crate::core::folder_remove::remove_file;
    use crate::core::held_folders::Holder;
    use crate::core::test_support::{junction, scratch};
    use crate::modules::library::model::NewGame;
    use crate::modules::library::repo;

    const PLENTY: u64 = 1 << 50;

    fn plenty(_: &Path) -> Option<u64> {
        Some(PLENTY)
    }

    fn text(path: &Path) -> String {
        path.to_string_lossy().into_owned()
    }

    fn off() -> AtomicBool {
        AtomicBool::new(false)
    }

    /// `<base>\from\Hades` with a few files, and an empty `<base>\to`.
    struct Bench {
        base: PathBuf,
        game: PathBuf,
        to: PathBuf,
    }

    impl Bench {
        fn new(name: &str) -> AppResult<Self> {
            let base = resolved(&scratch(name)?)?;
            let (game, to) = (base.join("from").join("Hades"), base.join("to"));
            fs::create_dir_all(game.join("x64").join("data"))?;
            fs::create_dir_all(game.join("empty"))?;
            fs::create_dir_all(&to)?;
            fs::write(game.join("readme.txt"), b"hello")?;
            fs::write(game.join("x64").join("Hades.exe"), vec![7_u8; 3_000])?;
            // More than one copy buffer, so a cancel can land inside a file.
            fs::write(game.join("x64").join("data").join("big.pak"), vec![1_u8; COPY_BUFFER * 2 + 123])?;
            Ok(Self { base, game, to })
        }

        fn plan(&self, to: &Path) -> Result<Route, MoveError> {
            plan(&text(&self.game), &text(to), &Fence::default(), &[])
        }

        fn files(&self) -> AppResult<Vec<(PathBuf, u64)>> {
            Ok(Inventory::of(&self.game, &off())?.files.into_iter().map(|f| (f.path, f.len)).collect())
        }

        fn clean(self) -> AppResult<()> {
            fs::remove_dir_all(&self.base)?;
            Ok(())
        }
    }

    fn code_of<T: std::fmt::Debug>(result: AppResult<T>) -> String {
        match result {
            Err(AppError::InvalidCoded { code, .. }) => code.code,
            other => format!("{other:?}"),
        }
    }

    fn stored_game(dir: &str, steam_app_id: Option<u32>) -> AppResult<Game> {
        let db = Db::open_in_memory()?;
        let game = NewGame { title: "Hades".into(), exe_path: format!("{dir}\\h.exe"), install_dir: dir.into() };
        db.run_blocking(|c| {
            let (_, ids) = repo::insert_games(c, &[game], 1)?;
            if let Some(app_id) = steam_app_id {
                repo::set_steam_app_id(c, &ids[0], app_id)?;
            }
            repo::get_game(c, &ids[0])
        })
    }

    #[test]
    fn steam_games_are_left_to_steam() -> AppResult<()> {
        assert!(is_steam_managed(&stored_game(r"D:\SteamLibrary\steamapps\common\Hades", None)?));
        assert!(is_steam_managed(&stored_game(r"D:\Elsewhere\Hades", Some(1_145_360))?), "an app id comes from Steam's manifest");
        assert!(!is_steam_managed(&stored_game(r"D:\Games\Hades", None)?));

        // Also when the stored path only leads into a Steam library.
        let bench = Bench::new("move-steam")?;
        let common = bench.base.join("steamapps").join("common");
        fs::create_dir_all(&common)?;
        assert_eq!(bench.plan(&common), Err(MoveError::TargetSteam), "it would count as a Steam game Steam does not know");
        let hidden = bench.base.join("hidden");
        junction(&hidden, &common)?;
        assert_eq!(bench.plan(&hidden), Err(MoveError::TargetSteam), "a junction does not hide it");
        fs::remove_dir(&hidden)?;
        let real = bench.base.join("steamapps").join("common").join("Hades");
        fs::create_dir_all(&real)?;
        let alias = bench.base.join("alias");
        junction(&alias, &bench.base.join("steamapps").join("common"))?;
        let refused = plan(&text(&alias.join("Hades")), &text(&bench.to), &Fence::default(), &[]);
        assert_eq!(refused, Err(MoveError::Steam));
        fs::remove_dir(&alias)?;
        bench.clean()
    }

    #[test]
    fn only_epic_gog_and_ubisoft_keep_a_record_a_move_leaves_behind() -> AppResult<()> {
        for store in [Store::Epic, Store::Gog, Store::Ubisoft] {
            assert!(store_record_left_behind(Some(store)), "{store:?}");
        }
        // Steam and Xbox are refused before; a game of no store has no record.
        for store in [None, Some(Store::Steam), Some(Store::Xbox)] {
            assert!(!store_record_left_behind(store), "{store:?}");
        }
        Ok(())
    }

    #[test]
    fn a_running_game_is_seen_even_when_nobody_tracks_it() -> AppResult<()> {
        let game = stored_game(r"D:\Games\Hades", None)?;
        let source = Path::new(r"E:\Real\Hades");
        let proc = |exe: &str| ProcessInfo {
            pid: 1,
            parent: None,
            name: exe.rsplit('\\').next().unwrap_or_default().to_lowercase(),
            started: 0,
            exe: Some(normalize_path(exe)),
        };
        assert!(runs_inside(&[proc(r"D:\Games\Hades\h.exe")], &game, source));
        assert!(runs_inside(&[proc(r"D:\Games\Hades\tools\editor.exe")], &game, source), "any program in the folder holds files");
        assert!(runs_inside(&[proc(r"E:\Real\Hades\h.exe")], &game, source), "through the resolved folder");
        assert!(!runs_inside(&[proc(r"D:\Games\Hades II\h2.exe"), proc(r"C:\Windows\explorer.exe")], &game, source));
        Ok(())
    }

    #[test]
    fn one_move_at_a_time() -> AppResult<()> {
        let mover = Mover::default();
        let slot = mover.begin("a", "Hades")?;
        assert_eq!(mover.begin("b", "Celeste").err(), Some(MoveError::Busy));
        assert!(mover.is_moving("a") && !mover.is_moving("b"));
        assert_eq!(mover.moving().as_deref(), Some("Hades"));
        assert!(!mover.cancel("b"), "only the game that is moving");
        assert!(!slot.cancel_flag().load(Ordering::SeqCst));
        assert!(mover.cancel("a") && slot.cancel_flag().load(Ordering::SeqCst));
        drop(slot);
        assert!(mover.is_idle() && mover.moving().is_none() && mover.begin("b", "Celeste").is_ok());
        Ok(())
    }

    #[test]
    fn same_nested_and_taken_places_are_refused() -> AppResult<()> {
        let bench = Bench::new("move-gates")?;
        let from = bench.base.join("from");
        assert_eq!(bench.plan(&bench.to)?, Route { source: bench.game.clone(), dest: bench.to.join("Hades") });

        assert_eq!(bench.plan(&from), Err(MoveError::SameFolder));
        assert_eq!(bench.plan(&PathBuf::from(text(&from).to_uppercase())), Err(MoveError::SameFolder), "case does not matter");
        assert_eq!(bench.plan(&bench.game), Err(MoveError::Overlap), "into itself");
        assert_eq!(bench.plan(&bench.game.join("x64")), Err(MoveError::Overlap), "into a folder of its own");

        // `<base>\Hades\Hades` → `<base>`: the destination would hold the source.
        let nested = bench.base.join("Hades").join("Hades");
        fs::create_dir_all(&nested)?;
        let refused = plan(&text(&nested), &text(&bench.base), &Fence::default(), &[]);
        assert_eq!(refused, Err(MoveError::Overlap));

        let taken = bench.to.join("Hades");
        fs::create_dir(&taken)?;
        assert!(bench.plan(&bench.to).is_ok(), "an empty folder of that name is fine");
        fs::write(taken.join("save.dat"), b"mine")?;
        assert_eq!(bench.plan(&bench.to), Err(MoveError::TargetExists));
        assert_eq!(fs::read(taken.join("save.dat"))?, b"mine");

        assert_eq!(bench.plan(&bench.base.join("missing")), Err(MoveError::TargetInvalid));
        assert_eq!(bench.plan(&bench.game.join("readme.txt")), Err(MoveError::TargetInvalid), "a file");
        assert_eq!(bench.plan(Path::new("relative")), Err(MoveError::TargetInvalid));
        assert_eq!(bench.plan(&bench.to.join("..").join("to")), Err(MoveError::TargetInvalid));
        let gone = plan(&text(&bench.base.join("nope")), &text(&bench.to), &Fence::default(), &[]);
        assert_eq!(gone, Err(MoveError::SourceMissing));
        bench.clean()
    }

    #[test]
    fn system_personal_and_shared_folders_are_refused() -> AppResult<()> {
        let bench = Bench::new("move-fence")?;
        let system = bench.base.join("Windows");
        let programs = bench.base.join("Program Files");
        fs::create_dir_all(system.join("System32"))?;
        fs::create_dir_all(programs.join("Games"))?;
        let fence = Fence { trees: vec![system.clone()], exactly: vec![programs.clone()], personal: vec![bench.game.join("x64")] };
        let to = |dir: &Path| plan(&text(&bench.game), &text(dir), &Fence { personal: Vec::new(), ..fence.clone() }, &[]);
        assert_eq!(to(&system), Err(MoveError::TargetSystem));
        assert_eq!(to(&system.join("System32")), Err(MoveError::TargetSystem));
        assert_eq!(to(&programs), Err(MoveError::TargetSystem), "the root itself…");
        assert!(to(&programs.join("Games")).is_ok(), "…not what is below it");
        let alias = bench.base.join("alias");
        junction(&alias, &system)?;
        assert_eq!(to(&alias), Err(MoveError::TargetSystem), "a junction does not hide it");
        fs::remove_dir(&alias)?;

        assert_eq!(plan(&text(&bench.game), &text(&bench.to), &fence, &[]), Err(MoveError::SourceShared), "holds a personal folder");
        let pc = Fence::of_this_pc();
        for shared in [dirs::home_dir(), std::env::var_os("SystemDrive").map(|d| PathBuf::from(format!("{}\\", d.to_string_lossy())))] {
            let Some(shared) = shared else { continue };
            assert_eq!(plan(&text(&shared), &text(&bench.to), &pc, &[]), Err(MoveError::SourceShared), "{}", shared.display());
        }
        if let Some(windows) = std::env::var_os("SystemRoot") {
            let refused = plan(&text(&bench.game), &windows.to_string_lossy(), &pc, &[]);
            assert_eq!(refused, Err(MoveError::TargetSystem));
        }

        let launcher = [text(&bench.game.join("launcher").join("l.exe"))];
        assert_eq!(plan(&text(&bench.game), &text(&bench.to), &Fence::default(), &launcher), Err(MoveError::SharedWithGame));
        let neighbour = [text(&bench.base.join("from").join("Hades II"))];
        assert!(plan(&text(&bench.game), &text(&bench.to), &Fence::default(), &neighbour).is_ok());

        let link = bench.base.join("from").join("Linked");
        junction(&link, &bench.game)?;
        assert_eq!(plan(&text(&link), &text(&bench.to), &Fence::default(), &[]), Err(MoveError::SourceLink));
        fs::remove_dir(&link)?;
        bench.clean()
    }

    #[test]
    fn a_folder_with_other_games_is_not_the_game_s_own_unless_a_store_says_so() -> AppResult<()> {
        let bench = Bench::new("move-several")?;
        let mixed = bench.base.join("Karisik");
        for (dir, exe) in [("Other", "Other.exe"), ("Third", "Third.exe")] {
            fs::create_dir_all(mixed.join(dir))?;
            fs::write(mixed.join(dir).join(exe), b"x")?;
        }
        fs::write(mixed.join("h.exe"), b"x")?;
        let mut game = stored_game(&text(&mixed), None)?;
        assert!(holds_others(&game, &mixed));
        game.store = Some(Store::Gog);
        assert!(!holds_others(&game, &mixed), "the store named the folder");
        assert!(!holds_others(&stored_game(&text(&bench.game), None)?, &bench.game));
        bench.clean()
    }

    #[test]
    fn a_part_of_another_game_is_no_game_of_its_own() -> AppResult<()> {
        let bench = Bench::new("move-inside")?;
        let own = |dir: &Path, others: &[String]| own_folder(&text(dir), &Fence::default(), others);
        let outer = [text(&bench.game), text(&bench.game.join("Hades.exe"))];
        assert_eq!(own(&bench.game.join("x64"), &outer), Err(MoveError::InsideOtherGame));

        // A loose exe's record names a folder of games: that is no game around them.
        let games = bench.base.join("Karisik");
        for dir in ["Other", "Third"] {
            fs::create_dir_all(games.join(dir))?;
            fs::write(games.join(dir).join(format!("{dir}.exe")), b"x")?;
        }
        fs::write(games.join("a.exe"), b"x")?;
        assert!(own(&games.join("Other"), &[text(&games), text(&games.join("a.exe"))]).is_ok());
        let named = bench.base.join("Oyunlar");
        fs::create_dir_all(named.join("Hades"))?;
        assert!(own(&named.join("Hades"), &[text(&named), text(&named.join("a.exe"))]).is_ok());
        bench.clean()
    }

    /// Another record's program is gone and was stored through a link.
    #[test]
    fn a_folder_around_another_game_is_known_when_that_game_is_gone() -> AppResult<()> {
        let bench = Bench::new("move-gone")?;
        let link = bench.base.join("link");
        junction(&link, &bench.base.join("from"))?;
        let game = bench.game.file_name().ok_or(MoveError::SourceMissing)?;
        let others = [text(&link.join(game).join("mods").join("tool.exe"))];
        assert!(own_folder(&text(&bench.game), &Fence::default(), &others).is_err());
        assert!(own_folder(&text(&bench.game), &Fence::default(), &[text(&link.join("Gone II").join("g.exe"))]).is_ok());
        fs::remove_dir(&link)?;
        bench.clean()
    }

    #[test]
    fn a_picked_exe_s_game_never_reaches_into_a_shared_folder() -> AppResult<()> {
        let bench = Bench::new("move-climb")?;
        let exe = bench.game.join("x64").join("Hades.exe");
        let none = Fence::default();
        let root = |fence: &Fence, roots: &[String], others: &[String]| scanner::game_root(&exe, &|dir| may_be_own(dir, fence, roots, others));
        let (whole, part) = (bench.game.clone(), bench.game.join("x64"));
        assert_eq!(root(&none, &[], &[]), whole);
        assert_eq!(root(&none, &[text(&bench.base.join("from"))], &[text(&bench.to)]), whole, "scanned folders around it, other games beside it");
        let personal = Fence { personal: vec![bench.game.join("empty")], ..Fence::default() };
        assert_eq!(root(&personal, &[], &[]), part, "holds a personal folder");
        assert_eq!(root(&none, &[text(&bench.game)], &[]), part, "a folder the user scans for games");
        assert_eq!(root(&none, &[], &[text(&bench.game)]), part, "another record's folder");

        assert!(!may_be_own(&bench.base.join("Oyunlar"), &none, &[], &[]), "a collection by its name");
        let mixed = bench.base.join("Karisik");
        for dir in ["game", "Other", "Third"] {
            fs::create_dir_all(mixed.join(dir))?;
            fs::write(mixed.join(dir).join(format!("{dir}.exe")), b"x")?;
        }
        assert!(!may_be_own(&mixed, &none, &[], &[]), "a collection by what is in it");
        let stuff = bench.base.join("Karma");
        for (dir, exe) in [("bin", "foo.exe"), ("Other", "Other.exe")] {
            fs::create_dir_all(stuff.join(dir))?;
            fs::write(stuff.join(dir).join(exe), b"x")?;
        }
        assert!(!may_be_own(&stuff, &none, &[], &[]), "one other game beside it is enough");
        fs::rename(stuff.join("Other"), stuff.join("Launcher"))?;
        assert!(may_be_own(&stuff, &none, &[], &[]), "a launcher is no other game");
        bench.clean()
    }

    #[test]
    fn a_move_names_the_old_folder_as_the_library_wrote_it_too() {
        let route = Route { source: PathBuf::from(r"E:\X\Hades"), dest: PathBuf::from(r"F:\Games\Hades") };
        assert_eq!(old_spellings(r"D:\Oyunlar\Hades", &route), [r"E:\X\Hades", r"D:\Oyunlar\Hades"], "D:\\Oyunlar is a junction");
        assert_eq!(old_spellings(r"E:\X\Hades", &route), [r"E:\X\Hades"]);
        assert_eq!(old_spellings(r"e:/x/hades/", &route), [r"E:\X\Hades"], "the same path");
    }

    #[test]
    fn paths_are_remapped_into_the_new_folder() {
        let (from, to) = (Path::new(r"D:\Games\Hades"), Path::new(r"E:\Oyunlar\Hades"));
        assert_eq!(relocated(r"d:\games\HADES\x64\Hades.exe", from, to), Some(PathBuf::from(r"E:\Oyunlar\Hades\x64\Hades.exe")));
        assert_eq!(relocated(r"D:/Games/Hades/Hades.exe", from, to), Some(PathBuf::from(r"E:\Oyunlar\Hades\Hades.exe")));
        assert_eq!(relocated(r"D:\Games\Hades II\h.exe", from, to), None, "a neighbour");
        assert_eq!(relocated(r"C:\Launcher\l.exe", from, to), None);
        assert_eq!(relocated(r"D:\Games\Hades", from, to), None, "the folder itself is no file in it");
    }

    #[test]
    fn a_game_is_moved_verified_and_remapped_in_the_library() -> AppResult<()> {
        let bench = Bench::new("move-full")?;
        let before = bench.files()?;
        let mut read_only = fs::metadata(bench.game.join("readme.txt"))?.permissions();
        read_only.set_readonly(true);
        fs::set_permissions(bench.game.join("readme.txt"), read_only)?;
        let exe = bench.game.join("x64").join("Hades.exe");
        let modified = fs::metadata(&exe)?.modified()?;

        let db = Db::open_in_memory()?;
        let record = NewGame { title: "Hades".into(), exe_path: text(&exe), install_dir: text(&bench.game) };
        let game = db.run_blocking(|c| {
            let (_, ids) = repo::insert_games(c, &[record], 1)?;
            repo::get_game(c, &ids[0])
        })?;

        let route = bench.plan(&bench.to)?;
        let seen = Mutex::new(Vec::new());
        let moved = transfer(&game.id, &route, &off(), &plenty, &|p| lock(&seen).push(p.clone()), |dest| {
            assert!(exe.exists(), "the original is still there when the library switches over");
            let new_exe = relocated(&game.exe_path, &bench.game, dest).ok_or(MoveError::RecordChanged)?;
            db.run_blocking(|c| repo::relocate_game(c, &game, &text(dest), &text(&new_exe), false, 50).map(|_| ()))
        })?;

        let dest = bench.to.join("Hades");
        assert_eq!((moved.files, moved.skipped_links, moved.leftover), (3, 0, None));
        assert!(!bench.game.exists(), "the old folder is gone, read-only file included");
        let after: Vec<(PathBuf, u64)> = Inventory::of(&dest, &off())?.files.into_iter().map(|f| (f.path, f.len)).collect();
        assert_eq!(after, before);
        assert!(dest.join("empty").is_dir(), "empty folders too");
        assert_eq!(fs::read(dest.join("x64").join("Hades.exe"))?, vec![7_u8; 3_000]);
        assert_eq!(fs::metadata(dest.join("x64").join("Hades.exe"))?.modified()?, modified, "file times are kept");
        assert!(fs::metadata(dest.join("readme.txt"))?.permissions().readonly());

        let stored = db.run_blocking(|c| repo::get_game(c, &game.id))?;
        assert_eq!(stored.install_dir, text(&dest));
        assert_eq!(stored.exe_path, text(&dest.join("x64").join("Hades.exe")));
        assert!(Path::new(&stored.exe_path).is_file());

        let seen = lock(&seen);
        let phases: Vec<MovePhase> = seen.iter().map(|p| p.phase).collect();
        assert_eq!(phases.first(), Some(&MovePhase::Scanning));
        assert_eq!(phases.last(), Some(&MovePhase::Finalizing));
        assert!(phases.contains(&MovePhase::Copying) && phases.contains(&MovePhase::Verifying));
        assert_eq!(seen.last().map(|p| (p.copied_bytes, p.copied_files)), seen.last().map(|p| (p.total_bytes, p.total_files)));
        drop(seen);
        drop(remove_file(&dest.join("readme.txt"), &fs::metadata(dest.join("readme.txt"))?));
        bench.clean()
    }

    #[test]
    fn too_little_space_starts_nothing() -> AppResult<()> {
        let bench = Bench::new("move-space")?;
        let route = bench.plan(&bench.to)?;
        let size = Inventory::of(&bench.game, &off())?.bytes;
        let never = |_: &Path| -> AppResult<()> { Err(MoveError::RecordChanged.into()) };
        let tight = |_: &Path| Some(size + SPACE_MARGIN - 1);
        match transfer("g", &route, &off(), &tight, &|_| {}, never) {
            Err(AppError::InvalidCoded { code, .. }) => {
                assert_eq!(code.code, "move.noSpace");
                assert_eq!((code.params.get("needed"), code.params.get("free")), (Some(&(size + SPACE_MARGIN)), Some(&(size + SPACE_MARGIN - 1))));
            }
            other => assert!(other.is_err(), "{other:?}"),
        }
        assert_eq!(code_of(transfer("g", &route, &off(), &|_| None, &|_| {}, never)), "move.spaceUnknown");
        assert!(!route.dest.exists() && bench.game.exists());

        let exact = |_: &Path| Some(size + SPACE_MARGIN);
        assert!(transfer("g", &route, &off(), &exact, &|_| {}, |_| Ok(())).is_ok(), "exactly enough is enough");
        bench.clean()
    }

    #[test]
    fn a_cancel_removes_the_partial_copy_and_leaves_the_game_alone() -> AppResult<()> {
        let bench = Bench::new("move-cancel")?;
        let before = bench.files()?;
        let route = bench.plan(&bench.to)?;
        let committed = AtomicBool::new(false);
        let commit = |_: &Path| -> AppResult<()> {
            committed.store(true, Ordering::SeqCst);
            Ok(())
        };
        for phase in [MovePhase::Scanning, MovePhase::Copying, MovePhase::Verifying] {
            let cancel = off();
            let stop = |p: &MoveProgress| {
                if p.phase == phase {
                    cancel.store(true, Ordering::SeqCst);
                }
            };
            assert_eq!(code_of(transfer("g", &route, &cancel, &plenty, &stop, commit)), "move.cancelled", "{phase:?}");
            assert!(!route.dest.exists(), "{phase:?}: nothing is left at the destination");
            assert_eq!(bench.files()?, before, "{phase:?}: the game is untouched");
        }
        assert!(!committed.load(Ordering::SeqCst), "the library never pointed at the copy");

        // An empty folder of the user's stays, only our files go.
        fs::create_dir(&route.dest)?;
        let cancel = off();
        let stop = |p: &MoveProgress| cancel.store(p.phase == MovePhase::Verifying, Ordering::SeqCst);
        assert_eq!(code_of(transfer("g", &route, &cancel, &plenty, &stop, commit)), "move.cancelled");
        assert!(route.dest.is_dir() && fs::read_dir(&route.dest)?.next().is_none());
        bench.clean()
    }

    #[test]
    fn a_failure_before_the_switch_undoes_the_copy() -> AppResult<()> {
        let bench = Bench::new("move-undo")?;
        let before = bench.files()?;
        let route = bench.plan(&bench.to)?;
        // The library refuses (edited meanwhile).
        let refuse = |_: &Path| -> AppResult<()> { Err(MoveError::RecordChanged.into()) };
        assert_eq!(code_of(transfer("g", &route, &off(), &plenty, &|_| {}, refuse)), "move.recordChanged");
        assert!(!route.dest.exists());
        assert_eq!(bench.files()?, before);

        // The copy loses a byte, and the source gains a file, before the check.
        for spoil in [route.dest.join("readme.txt"), bench.game.join("new.sav")] {
            let damage = |p: &MoveProgress| {
                if p.phase == MovePhase::Verifying {
                    drop(fs::write(&spoil, b"x"));
                }
            };
            let result = transfer("g", &route, &off(), &plenty, &damage, |_| Ok(()));
            assert_eq!(code_of(result), "move.verifyFailed", "{}", spoil.display());
            assert!(!route.dest.exists() && bench.game.join("x64").join("Hades.exe").exists());
        }
        assert_eq!(fs::read(bench.game.join("new.sav"))?, b"x", "what was saved meanwhile is kept");

        // A small file of the copy cannot be forced to the disk: nothing is
        // deleted on the strength of it.
        let held = Mutex::new(None);
        let hold = |p: &MoveProgress| {
            if p.phase == MovePhase::Verifying {
                *lock(&held) = OpenOptions::new().read(true).share_mode(0).open(route.dest.join("readme.txt")).ok();
            }
        };
        assert_eq!(code_of(transfer("g", &route, &off(), &plenty, &hold, |_| Ok(()))), "move.io");
        assert!(lock(&held).take().is_some(), "it was held");
        assert!(bench.game.join("readme.txt").exists() && bench.game.join("x64").join("Hades.exe").exists());
        fs::remove_dir_all(&route.dest)?;

        // A file another program holds exclusively stops the move at once.
        let held = OpenOptions::new().read(true).share_mode(0).open(bench.game.join("readme.txt"))?;
        assert_eq!(code_of(transfer("g", &route, &off(), &plenty, &|_| {}, |_| Ok(()))), "move.io");
        assert!(!route.dest.exists());
        drop(held);
        bench.clean()
    }

    #[test]
    fn a_folder_in_use_at_either_end_stays_but_a_finished_download_goes_along() {
        let route = Route { source: PathBuf::from(r"Q:\Old\Hades"), dest: PathBuf::from(r"R:\New\Hades") };
        let answer = |folder: &str, hold: Hold| held_back(&route, &[Held { folder: PathBuf::from(folder), hold }]);
        assert_eq!(answer(r"q:\old\hades", Hold::InUse(Holder::Sharing)), Err(MoveError::InUse), "shared with others, backed up");
        assert_eq!(answer(r"Q:\Old\Hades\setup", Hold::InUse(Holder::Saves)), Err(MoveError::InUse));
        assert_eq!(answer(r"R:\New\Hades", Hold::InUse(Holder::Install)), Err(MoveError::InUse), "an install goes there");
        assert_eq!(answer(r"R:\New", Hold::InUse(Holder::Download)), Err(MoveError::InUse), "a download into the folder around it");
        assert_eq!(answer(r"Q:\Old\Hades\Downloads", Hold::Shared), Err(MoveError::SourceShared));
        for own in [r"Q:\Old\Hades", r"Q:\Old\Hades\setup", r"R:\New"] {
            assert_eq!(answer(own, Hold::Own), Ok(()), "{own}");
        }
        assert_eq!(answer(r"Q:\Old", Hold::Shared), Ok(()), "the game lies in it");
        assert_eq!(answer(r"Q:\Old\Hades II", Hold::InUse(Holder::Download)), Ok(()), "a neighbour");
    }

    #[test]
    fn links_are_neither_followed_nor_deleted() -> AppResult<()> {
        let bench = Bench::new("move-links")?;
        let outside = bench.base.join("outside");
        fs::create_dir(&outside)?;
        fs::write(outside.join("precious.txt"), b"keep me")?;
        junction(&bench.game.join("mods"), &outside)?;
        junction(&bench.game.join("x64").join("loop"), &bench.game)?;

        let route = bench.plan(&bench.to)?;
        let moved = transfer("g", &route, &off(), &plenty, &|_| {}, |_| Ok(()))?;
        assert_eq!((moved.files, moved.skipped_links), (3, 2));
        assert!(!route.dest.join("mods").exists() && !route.dest.join("x64").join("loop").exists());
        assert_eq!(moved.leftover.as_deref(), Some(bench.game.as_path()), "the links are still in the old folder");
        assert!(fs::symlink_metadata(bench.game.join("mods")).is_ok_and(|m| is_link(&m)));
        assert!(!bench.game.join("readme.txt").exists(), "what was moved is gone from there");
        assert_eq!(fs::read(outside.join("precious.txt"))?, b"keep me");

        fs::remove_dir(bench.game.join("mods"))?;
        fs::remove_dir(bench.game.join("x64").join("loop"))?;
        bench.clean()
    }

    #[test]
    fn a_locked_old_file_is_a_warning_not_a_failure() -> AppResult<()> {
        let bench = Bench::new("move-locked")?;
        let route = bench.plan(&bench.to)?;
        // Readable but not deletable, like a file Explorer previews.
        let held = OpenOptions::new().read(true).share_mode(0x1).open(bench.game.join("readme.txt"))?;
        let moved = transfer("g", &route, &off(), &plenty, &|_| {}, |_| Ok(()))?;
        assert_eq!(moved.leftover.as_deref(), Some(bench.game.as_path()));
        assert!(bench.game.join("readme.txt").exists() && !bench.game.join("x64").exists(), "only the locked file is left");
        assert_eq!(fs::read(route.dest.join("readme.txt"))?, b"hello", "the move itself stands");
        drop(held);
        bench.clean()
    }

    #[test]
    fn the_free_space_of_a_real_folder_is_known() -> AppResult<()> {
        let dir = scratch("move-free")?;
        assert!(free_space(&resolved(&dir)?).is_some_and(|free| free > 0));
        assert_eq!(free_space(Path::new(r"\\nowhere\share")), None);
        fs::remove_dir_all(dir)?;
        Ok(())
    }

    #[test]
    fn refusals_reach_the_frontend_with_their_code() -> Result<(), serde_json::Error> {
        let json = serde_json::to_value(AppError::from(MoveError::Steam))?;
        assert_eq!((&json["kind"], &json["code"]), (&"invalidInput".into(), &"move.steam".into()));
        assert_eq!(json["message"], "Steam oyunlarını Steam → Ayarlar → Depolama üzerinden taşıyın");
        let json = serde_json::to_value(AppError::from(MoveError::NoSpace { needed: 10, free: 4 }))?;
        assert_eq!((&json["params"]["needed"], &json["params"]["free"]), (&10.into(), &4.into()));
        Ok(())
    }
}
