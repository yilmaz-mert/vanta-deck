//! Removes an installed game from the disk (Step 15.9).
//!
//! # Interface
//! - [`plan`]: how this game goes, or why it does not. Reads only.
//!   What only has to end first (a backup, a program still open) is no
//!   refusal there: [`UninstallPlan::waits_for`] names it.
//! - [`peek`]: [`plan`] without measuring the folder: whether that is over.
//! - [`check`]: every gate again, also those: the confirmed dialog's second look.
//!   - [`Method::Steam`]: Steam removes it and asks the user itself.
//!   - [`Method::Own`]: the game's own Inno uninstaller does, in its own window.
//!   - [`Method::Windows`]: another installer registered the folder; only
//!     Windows' "Installed apps" page knows its command, we never run one.
//!     Xbox games always go this way: their package is Windows' own.
//!   - [`Method::Folder`]: nobody else feels responsible (the Vanta engine, a
//!     ready game): the folder is deleted, for good.
//!   - [`Method::Record`]: the folder is gone already; only the entry is left.
//!     Never while its drive is not connected: the game may still be on it.
//! - [`ensure_nothing_runs`]: the last gate before either of the next two.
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
use super::tracker::{ProcessInfo, is_under, normalize_path};
use crate::core::busy::{BusyItem, BusyKind};
use crate::core::elevate::{self, StartPriority};
use crate::core::error::{AppError, AppResult, ErrorCode};
use crate::core::folder_move::{drive_is_there, resolved_or_gone};
use crate::core::folder_remove::{Removal, TreeSize, remove_tree, tree_size};
use crate::core::held_folders::{Held, Hold, Holder};
use crate::core::inno;

/// Names shown of what is in the folder, unless it is not clearly the game's.
const SHOWN_CONTENTS: usize = 6;
/// Inno's uninstaller works from a copy of itself and deletes the original
/// last, a moment after the process we started is gone.
const SETTLE: Duration = Duration::from_secs(10);
const SETTLE_TICK: Duration = Duration::from_millis(250);

/// Why a game was not removed. Nothing was deleted in any of these cases
/// (`DriveMissing` alone can also come in the middle of it).
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum UninstallError {
    #[error("Oyun çalışırken silinemez; önce oyunu kapat")]
    Running,
    /// Not the session the library follows: any program of the game's folder,
    /// a crash reporter it left behind for example.
    #[error("Oyunun klasöründeki bir program hâlâ çalışıyor; kapatıp yeniden dene")]
    RunningInside,
    #[error("Başka bir oyun siliniyor; bitmesini bekle")]
    Busy,
    /// Another action on a game that is being removed.
    #[error("Oyun siliniyor; bitince yeniden dene")]
    InProgress,
    #[error("Oyun Steam kütüphanesinde ama Steam kimliği bulunamadı; Steam'den kaldır")]
    Steam,
    #[error("Oyun klasörü bir bağlantı (symlink/junction); silinmez")]
    Link,
    #[error("Oyun klasörü ortak bir klasör, sistem klasörü ya da sürücünün kendisi; silinmez")]
    Shared,
    #[error("Bu klasörde kütüphanedeki başka bir oyun da var; önce onu listeden çıkar")]
    SharedWithGame,
    #[error("Bu klasör kütüphanedeki başka bir oyunun klasörünün içinde; silinseydi o oyun eksik kalırdı")]
    InsideOtherGame,
    #[error("Bu klasörün içinde indirmeler de var; silinmez")]
    HoldsDownload,
    #[error("Bu klasörü İndirmeler'deki bir indirme kullanıyor; bitmesini bekle ya da onu listeden çıkar")]
    InUseDownload,
    #[error("Bu klasördeki indirme hâlâ paylaşılıyor; İndirmeler'de paylaşımı durdur, sonra yeniden dene")]
    InUseSharing,
    #[error("Bu klasörde bir kurulum ya da dosya denetimi sürüyor; bitince yeniden dene")]
    InUseInstall,
    #[error("Bu oyunun kayıtları şu an yedekleniyor ya da geri yükleniyor; kendiliğinden biter, birazdan yeniden dene")]
    InUseSaves,
    #[error("Bu klasördeki bir video şu an oynatıcıda açık; oynatıcıyı kapatıp yeniden dene")]
    InUseWatching,
    /// The record or the folder is not what the user was shown.
    #[error("Oyunun klasörü ya da silinme yolu değişti; pencereyi kapatıp yeniden aç")]
    Changed,
    /// Nobody can tell what is still on it: the entry stays.
    #[error("Oyunun bulunduğu sürücü bağlı değil; oyun kütüphanede kalıyor. Sürücüyü bağlayıp yeniden dene")]
    DriveMissing,
    /// Whether the game runs could not be found out.
    #[error("Oyunun çalışıp çalışmadığı anlaşılamadı; silinmedi")]
    Unchecked,
}

impl UninstallError {
    /// Codes are identities (`src/lib/error-text.ts`): never rename one.
    fn code(self) -> &'static str {
        match self {
            Self::Running => "uninstall.running",
            Self::RunningInside => "uninstall.runningInside",
            Self::Busy => "uninstall.busy",
            Self::InProgress => "uninstall.inProgress",
            Self::Steam => "uninstall.steam",
            Self::Link => "uninstall.link",
            Self::Shared => "uninstall.shared",
            Self::SharedWithGame => "uninstall.sharedWithGame",
            Self::InsideOtherGame => "uninstall.insideOtherGame",
            Self::HoldsDownload => "uninstall.holdsDownload",
            Self::InUseDownload => "uninstall.inUseDownload",
            Self::InUseSharing => "uninstall.inUseSharing",
            Self::InUseInstall => "uninstall.inUseInstall",
            Self::InUseSaves => "uninstall.inUseSaves",
            Self::InUseWatching => "uninstall.inUseWatching",
            Self::Changed => "uninstall.changed",
            Self::DriveMissing => "uninstall.driveMissing",
            Self::Unchecked => "uninstall.unchecked",
        }
    }
}

impl From<Holder> for UninstallError {
    fn from(holder: Holder) -> Self {
        match holder {
            Holder::Download => Self::InUseDownload,
            Holder::Sharing => Self::InUseSharing,
            Holder::Install => Self::InUseInstall,
            Holder::Saves => Self::InUseSaves,
            Holder::Watching => Self::InUseWatching,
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

/// What keeps the game's files for now; it ends by itself or the user ends it.
/// Mirrored by `UninstallWait`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum Wait {
    Download,
    Sharing,
    Install,
    Saves,
    Watching,
    /// A program of the game's folder still runs.
    Program { name: String },
}

impl From<Holder> for Wait {
    fn from(holder: Holder) -> Self {
        match holder {
            Holder::Download => Self::Download,
            Holder::Sharing => Self::Sharing,
            Holder::Install => Self::Install,
            Holder::Saves => Self::Saves,
            Holder::Watching => Self::Watching,
        }
    }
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
    /// The dialog waits for this to end, and asks again by itself.
    pub waits_for: Option<Wait>,
}

/// Outcome of a removal. Mirrored by `UninstallReport`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UninstallReport {
    /// The game is not installed any more (Steam and Windows do not tell).
    /// Empty folders that stayed do not count.
    pub gone: bool,
    pub files: u64,
    pub freed_bytes: u64,
    /// Files still in the folder.
    pub left: u64,
    /// Those of `left` that another program holds open. After our own deleting
    /// Windows refused the others; an uninstaller does not say why.
    pub held: u64,
    /// Links and junctions still in the folder: never deleted.
    pub links: u64,
    /// Some of the files we could not delete, relative to the folder.
    pub left_names: Vec<String>,
    /// The game left the library too.
    pub record_removed: bool,
}

impl UninstallReport {
    /// No file and no link is left where the game was.
    pub fn nothing_left(&self) -> bool {
        self.gone && self.left == 0 && self.links == 0
    }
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
    route(game, around, listed, Look::Plan)
}

/// [`plan`] without walking the folder: `files`, `bytes`, `links` and
/// `contents` stay empty. No gate depends on that walk.
pub fn peek(game: &Game, around: &Surroundings, listed: &dyn Fn(&Path) -> bool) -> AppResult<Route> {
    route(game, around, listed, Look::Peek)
}

/// Every gate of [`plan`], and what it would wait for is a refusal. The folder
/// is not walked.
pub fn check(game: &Game, around: &Surroundings, listed: &dyn Fn(&Path) -> bool) -> AppResult<Route> {
    route(game, around, listed, Look::Check)
}

/// [`plan`], [`peek`] or [`check`].
pub type LookAt = fn(&Game, &Surroundings, &dyn Fn(&Path) -> bool) -> AppResult<Route>;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Look {
    Plan,
    Peek,
    Check,
}

fn route(game: &Game, around: &Surroundings, listed: &dyn Fn(&Path) -> bool, look: Look) -> AppResult<Route> {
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
        waits_for: None,
    };
    // Not `exists`: a folder that cannot be looked at is not a missing one.
    let missing = std::fs::symlink_metadata(&stored).is_err_and(|err| err.kind() == std::io::ErrorKind::NotFound);
    if missing {
        if !drive_is_there(&stored) {
            return Err(UninstallError::DriveMissing.into());
        }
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
    // What never goes away is said before what only has to end.
    if method == Method::Folder {
        deletable(game, &folder, around)?;
    }
    let holder = around.held.iter().filter(|held| held.blocks(&folder)).find_map(in_use_by);
    if let Some(holder) = holder.filter(|_| look == Look::Check) {
        return Err(UninstallError::from(holder).into());
    }
    let mut plan = UninstallPlan {
        uninstaller: uninstaller.as_deref().and_then(Path::file_name).map(|name| name.to_string_lossy().into_owned()),
        waits_for: holder.map(Wait::from),
        ..bare(method)
    };
    if look == Look::Plan {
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
    if around.held.iter().any(|held| held.blocks(folder) && in_use_by(held).is_none()) {
        return Err(UninstallError::HoldsDownload);
    }
    Ok(())
}

fn in_use_by(held: &Held) -> Option<Holder> {
    match held.hold {
        Hold::InUse(holder) => Some(holder),
        Hold::Shared | Hold::Own => None,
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

/// The program of the game's folder a dialog has to wait for.
pub fn running_program(procs: &[ProcessInfo], game: &Game, folder: &Path) -> Option<Wait> {
    mover::running_inside(procs, game, folder).map(|process| Wait::Program { name: process.name.clone() })
}

/// Refuses while a program of the game's folder runs: its files could not go.
/// Which one is only logged, under a key the diagnostics mask (`core::redact`).
pub fn ensure_nothing_runs(procs: &[ProcessInfo], game: &Game, folder: &Path) -> Result<(), UninstallError> {
    let Some(process) = mover::running_inside(procs, game, folder) else { return Ok(()) };
    tracing::info!(file = %process.name, "a program from the game's folder still runs");
    Err(UninstallError::RunningInside)
}

// ── The work ──────────────────────────────────────────────────────────────

/// Deletes the folder of a [`Method::Folder`] route. When only empty folders
/// stay (a program works in one), the game is gone all the same; when its
/// drive went meanwhile, nobody knows, and that is an error. Blocking.
pub fn delete(route: &Route) -> AppResult<UninstallReport> {
    let removal = remove_tree(&route.folder);
    let gone = removal.is_done();
    let Removal { files, freed_bytes, left, held, links, names, drive_gone, .. } = removal;
    if drive_gone {
        return Err(UninstallError::DriveMissing.into());
    }
    Ok(UninstallReport { gone, files, freed_bytes, left, held, links, left_names: names, record_removed: false })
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
    after_own(route, exe, before)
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

/// The folder read again after the uninstaller: gone when its uninstaller is
/// and the drive still answers.
/// `before`: the folder as it was when the uninstaller started.
fn after_own(route: &Route, exe: &Path, before: TreeSize) -> AppResult<UninstallReport> {
    let rest = tree_size(&route.folder);
    if exe.exists() {
        return Ok(UninstallReport { left: rest.files, links: rest.links, ..UninstallReport::default() });
    }
    // Nothing but empty folders: they go too. One that could not be read shows up here.
    let stayed = if rest.files + rest.links == 0 { remove_tree(&route.folder) } else { Removal::default() };
    if stayed.drive_gone || !drive_is_there(&route.folder) {
        return Err(UninstallError::DriveMissing.into());
    }
    Ok(UninstallReport {
        gone: true,
        files: before.files.saturating_sub(rest.files),
        freed_bytes: before.bytes.saturating_sub(rest.bytes),
        left: rest.files + stayed.left,
        held: stayed.held,
        links: rest.links + stayed.links,
        left_names: stayed.names,
        record_removed: false,
    })
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::os::windows::fs::OpenOptionsExt;

    use super::*;
    use crate::core::db::Db;
    use crate::core::folder_move::resolved;
    use crate::core::links::is_link;
    use crate::core::test_support::{drive_away, end_program, junction, program_in, scratch, shell};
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

        let report = delete(&route)?;
        assert_eq!(report, UninstallReport { gone: true, files: 2, freed_bytes: 9, ..UninstallReport::default() });
        assert!(report.nothing_left());
        assert!(!bench.dir.exists() && neighbour.is_dir());
        let after = bench.plan(&alone())?;
        assert_eq!(after.plan.method, Method::Record, "only the entry is left");
        bench.clean()
    }

    /// An unplugged drive answers like a folder that was deleted.
    #[test]
    fn a_game_on_a_drive_that_is_away_is_never_called_gone() -> AppResult<()> {
        let bench = Bench::new("gone-away")?;
        if let Some(dir) = drive_away().map(|drive| drive.join("Games").join("Hades")) {
            for looked in [plan(&record(&dir, None)?, &alone(), UNLISTED), check(&record(&dir, Some(7))?, &alone(), UNLISTED)] {
                assert_eq!(code_of(looked), "uninstall.driveMissing");
            }
            // It went after the plan was made: in the middle of our deleting, or of its own uninstaller.
            let route = Route { folder: dir.clone(), ..bench.plan(&alone())? };
            assert_eq!(code_of(delete(&route)), "uninstall.driveMissing");
            assert_eq!(code_of(after_own(&route, &dir.join("unins000.exe"), TreeSize::default())), "uninstall.driveMissing");
        }
        // A link whose target was deleted leads to a drive that is there.
        let (real, link) = (bench.base.join("Real"), bench.base.join("ToReal"));
        fs::create_dir(&real)?;
        junction(&link, &real)?;
        fs::remove_dir(&real)?;
        for gone in [bench.base.join("Gone"), link.join("Hades")] {
            assert_eq!(plan(&record(&gone, None)?, &alone(), UNLISTED)?.plan.method, Method::Record, "deleted by hand: {}", gone.display());
        }
        fs::remove_dir(&link)?;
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
        let report = delete(&route)?;
        assert_eq!(report, UninstallReport { files: 2, freed_bytes: 9, links: 1, ..UninstallReport::default() }, "no file failed");
        assert!(!report.nothing_left());
        assert!(fs::symlink_metadata(bench.dir.join("mods")).is_ok_and(|m| is_link(&m)));
        assert_eq!(fs::read(outside.join("precious.txt"))?, b"keep me");
        fs::remove_dir(bench.dir.join("mods"))?;
        bench.clean()
    }

    #[test]
    fn a_game_is_gone_when_only_its_empty_folder_stays() -> AppResult<()> {
        let bench = Bench::new("gone-empty")?;
        let route = bench.plan(&alone())?;
        let program = program_in(&shell(), &bench.dir)?;
        let report = delete(&route)?;
        let stayed = bench.dir.is_dir();
        end_program(program)?;
        assert!(stayed, "Windows kept the folder");
        assert_eq!(report, UninstallReport { gone: true, files: 2, freed_bytes: 9, ..UninstallReport::default() });
        assert!(report.nothing_left());
        bench.clean()
    }

    #[test]
    fn another_program_from_the_folder_is_not_called_the_game() -> AppResult<()> {
        let bench = Bench::new("gone-helper")?;
        let game = record(&bench.dir, None)?;
        let process = |exe: &Path| ProcessInfo {
            pid: 7,
            parent: None,
            name: exe.file_name().map(|name| name.to_string_lossy().to_lowercase()).unwrap_or_default(),
            started: 1,
            exe: Some(normalize_path(&text(exe))),
        };
        let refused = |exe: &Path| ensure_nothing_runs(&[process(exe)], &game, &bench.dir).map_err(AppError::from);
        assert_eq!(code_of(refused(&bench.dir.join("data").join("crash_reporter.exe"))), "uninstall.runningInside");
        let named = running_program(&[process(&bench.dir.join("data").join("crash_reporter.exe"))], &game, &bench.dir);
        let json = serde_json::to_value(&named).map_err(|err| AppError::InvalidInput(err.to_string()))?;
        assert_eq!(json, serde_json::json!({ "kind": "program", "name": "crash_reporter.exe" }));
        assert_eq!(code_of(refused(&bench.base.join("Oyunlar").join("Hades II").join("h.exe"))), "", "a longer name is another folder");
        assert_eq!(code_of::<()>(Err(UninstallError::Running.into())), "uninstall.running", "the followed session keeps its own");
        bench.clean()
    }

    #[test]
    fn a_file_that_stayed_is_reported_with_its_name_and_reason() -> AppResult<()> {
        let bench = Bench::new("gone-held")?;
        let route = bench.plan(&alone())?;
        let held = fs::OpenOptions::new().read(true).share_mode(0x1).open(bench.dir.join("data").join("level0"))?;
        let report = delete(&route)?;
        drop(held);
        let expected = UninstallReport { files: 1, freed_bytes: 4, left: 1, held: 1, left_names: vec![r"data\level0".into()], ..UninstallReport::default() };
        assert_eq!(report, expected);
        assert!(!report.gone && !report.nothing_left());
        let json = serde_json::to_value(&report).map_err(|err| AppError::InvalidInput(err.to_string()))?;
        assert_eq!((&json["left"], &json["held"], &json["links"], &json["leftNames"][0]), (&1.into(), &1.into(), &0.into(), &r"data\level0".into()));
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
        let still = after_own(&route, &exe, before)?;
        assert!(!still.gone && still.left == 4, "closed without removing: {still:?}");

        for removed in ["unins000.exe", "unins000.dat", "h.exe"] {
            fs::remove_file(bench.dir.join(removed))?;
        }
        let report = after_own(&route, &exe, before)?;
        assert_eq!((report.gone, report.files, report.left, report.links), (true, 3, 1, 0));
        assert!(!report.nothing_left(), "the entry stays until the user decided");
        assert!(bench.dir.join("data").join("level0").exists(), "left for the user to decide");
        assert_eq!(bench.plan(&alone())?.plan.method, Method::Folder, "what is left can be deleted next");

        fs::remove_file(bench.dir.join("data").join("level0"))?;
        assert_eq!(after_own(&route, &exe, before)?.left, 0);
        assert!(!bench.dir.exists(), "empty folders are not worth a question");
        bench.clean()
    }

    #[test]
    fn folders_that_are_not_only_the_game_s_are_refused() -> AppResult<()> {
        let bench = Bench::new("gone-gates")?;
        let with = |change: &dyn Fn(&mut Surroundings)| {
            let mut around = alone();
            change(&mut around);
            code_of(record(&bench.dir, None).and_then(|game| check(&game, &around, UNLISTED)))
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
        let uses = [
            (Holder::Download, "uninstall.inUseDownload"),
            (Holder::Sharing, "uninstall.inUseSharing"),
            (Holder::Install, "uninstall.inUseInstall"),
            (Holder::Saves, "uninstall.inUseSaves"),
            (Holder::Watching, "uninstall.inUseWatching"),
        ];
        for (holder, code) in uses {
            for folder in [&bench.dir, &below, &bench.base] {
                assert_eq!(with(&|s| s.held = vec![held(folder, Hold::InUse(holder))]), code, "{}", folder.display());
                let around = Surroundings { held: vec![held(folder, Hold::InUse(holder))], ..alone() };
                let (shown, peeked) = (bench.plan(&around)?.plan, peek(&record(&bench.dir, None)?, &around, UNLISTED)?.plan);
                assert_eq!((shown.waits_for, shown.files), (Some(Wait::from(holder)), 2), "the dialog shows the game and waits");
                assert_eq!((peeked.waits_for, peeked.files), (Some(Wait::from(holder)), 0));
            }
        }
        let around = Surroundings { held: vec![held(&bench.dir, Hold::InUse(Holder::Saves)), held(&below, Hold::Own)], ..alone() };
        assert_eq!(code_of(bench.plan(&around)), "uninstall.holdsDownload", "nothing to wait for: that stays");
        // Its own uninstaller is stopped by what is in use, not by a finished download beside it.
        let own = [bench.dir.join("unins000.exe"), bench.dir.join("unins000.dat")];
        for file in &own {
            fs::write(file, b"x")?;
        }
        let finished = held(&below, Hold::Own);
        assert_eq!(with(&|s| s.held = vec![finished.clone(), held(&bench.dir, Hold::InUse(Holder::Saves))]), "uninstall.inUseSaves");
        assert_eq!(with(&|s| s.held = vec![finished.clone()]), "");
        for file in &own {
            fs::remove_file(file)?;
        }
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
