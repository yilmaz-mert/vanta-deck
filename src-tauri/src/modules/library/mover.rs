//! Moves one library game's folder to another place (Step 7.1), so that at
//! every moment a whole copy of the game exists and the library points at it.
//!
//! # Interface
//! - [`Mover::begin`] takes the single move slot (one move at a time, however
//!   it ends); [`Mover::cancel`] asks the running one to stop.
//! - [`is_steam_managed`], [`runs_inside`], [`plan`]: the gates. `plan` turns
//!   the stored folder and the picked parent into a [`Route`], or refuses:
//!   links, drive roots and shared or personal folders as the source; system
//!   folders, the same place, a folder inside the game (or holding it) and a
//!   taken name as the destination.
//! - [`transfer`] (blocking) does the work in four phases:
//!   1. `scanning` — lists every file and folder; then the free space must
//!      cover the files plus [`SPACE_MARGIN`].
//!   2. `copying` — into `<parent>\<folder name>`, never over a file.
//!   3. `verifying` — every file of the copy is forced to the disk (not only
//!      to Windows' cache), then the copy is listed again and must match file
//!      for file (name, size, count); the source must still be what was listed.
//!   4. `finalizing` — `commit` points the library at the copy, and only then
//!      the source is deleted.
//!
//!   A cancel or any failure before `commit` succeeds removes the copy and
//!   leaves the source exactly as it was.
//! - [`relocated`]: a path inside the old folder → its place in the new one.
//! - [`MoveError`]: every refusal, with a code the frontend words itself.
//!
//! Links and junctions are never entered or copied, and never deleted: they
//! stay in the old folder and are counted ([`Moved::skipped_links`]). The
//! source is deleted from the list of what was copied — a file that appeared
//! or changed meanwhile, or that Windows holds locked, stays where it is and
//! the old folder is reported ([`Moved::leftover`]).

use std::collections::VecDeque;
use std::fs::{self, File, Metadata, OpenOptions};
use std::io::{self, Read, Write};
use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant, SystemTime};

use serde::Serialize;

use super::model::Game;
use super::steam;
use super::tracker::{GameFingerprint, ProcessInfo, claimable_dir, is_under, normalize_path};
use crate::core::error::{AppError, AppResult, ErrorCode};
use crate::core::links::is_link;

/// Free space that must be left over on the destination drive.
pub const SPACE_MARGIN: u64 = 512 * 1024 * 1024;
/// Progress events at most this often (a new phase is always announced).
const PROGRESS_EVERY: Duration = Duration::from_millis(250);
/// The shown speed is the average over this long.
const SPEED_WINDOW: Duration = Duration::from_secs(3);
const COPY_BUFFER: usize = 4 * 1024 * 1024;
/// Files from this size are forced to the disk as they are written; smaller
/// ones afterwards, [`FLUSH_AT_ONCE`] at a time.
const FLUSH_FROM: u64 = 1024 * 1024;
/// Small files flushed together: the drive writes them in one go (measured on
/// an SSD: 4 000 files in 1.1 s instead of 4.5 s one after another).
const FLUSH_AT_ONCE: usize = 8;
const FILE_ATTRIBUTE_READONLY: u32 = 0x1;
/// How long Windows gets to let go of the old files before a second try.
const RETRY_DELETE_AFTER: Duration = Duration::from_millis(700);
/// Read-only, hidden, system, archive: carried over to the copy.
const KEPT_ATTRIBUTES: u32 = FILE_ATTRIBUTE_READONLY | 0x2 | 0x4 | 0x20;

/// Why a game was not moved. The original folder is untouched in every case.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum MoveError {
    #[error("Oyun çalışırken taşınamaz; önce oyunu kapat")]
    Running,
    #[error("Başka bir oyun taşınıyor; bitmesini bekle")]
    Busy,
    /// Another action on a game that is being moved.
    #[error("Oyun taşınıyor; taşıma bitince yeniden dene")]
    InProgress,
    #[error("Steam oyunlarını Steam → Ayarlar → Depolama üzerinden taşıyın")]
    Steam,
    #[error("Oyun klasörü bulunamadı")]
    SourceMissing,
    #[error("Oyun klasörü bir bağlantı (symlink/junction); taşınamaz")]
    SourceLink,
    #[error("Oyun klasörü ortak bir klasör ya da sürücünün kendisi; içindeki başka dosyalar da taşınırdı")]
    SourceShared,
    #[error("Bu klasörde kütüphanedeki başka bir oyun da var; taşınamaz")]
    SharedWithGame,
    #[error("Hedef, var olan bir klasör olmalı")]
    TargetInvalid,
    #[error("Sistem klasörlerine (Windows, Program Files, sistem sürücüsünün kökü) taşınamaz")]
    TargetSystem,
    #[error("Oyun zaten bu klasörde")]
    SameFolder,
    #[error("Oyun kendi klasörünün içine ya da onu kapsayan klasörün üzerine taşınamaz")]
    Overlap,
    #[error("Hedefte aynı adda dolu bir klasör var; üzerine yazılmadı")]
    TargetExists,
    /// Bytes the move needs (margin included) and what the drive has.
    #[error("Hedef sürücüde yeterli boş alan yok")]
    NoSpace { needed: u64, free: u64 },
    #[error("Hedef sürücünün boş alanı okunamadı")]
    SpaceUnknown,
    #[error("Taşıma iptal edildi; oyun eski yerinde")]
    Cancelled,
    #[error("Kopya kaynakla eşleşmedi; silindi, oyun eski yerinde")]
    VerifyFailed,
    /// The record was edited or removed while its folder was copied.
    #[error("Oyun kaydı taşıma sırasında değişti; oyun eski yerinde")]
    RecordChanged,
    /// A Windows error while reading or writing.
    #[error("Dosyalar taşınamadı (Windows hata kodu {0}); oyun eski yerinde")]
    Io(u32),
}

impl MoveError {
    /// Codes are identities (`src/lib/error-text.ts`): never rename one.
    fn code(self) -> ErrorCode {
        match self {
            Self::Running => ErrorCode::new("move.running"),
            Self::Busy => ErrorCode::new("move.busy"),
            Self::InProgress => ErrorCode::new("move.inProgress"),
            Self::Steam => ErrorCode::new("move.steam"),
            Self::SourceMissing => ErrorCode::new("move.sourceMissing"),
            Self::SourceLink => ErrorCode::new("move.sourceLink"),
            Self::SourceShared => ErrorCode::new("move.sourceShared"),
            Self::SharedWithGame => ErrorCode::new("move.sharedWithGame"),
            Self::TargetInvalid => ErrorCode::new("move.targetInvalid"),
            Self::TargetSystem => ErrorCode::new("move.targetSystem"),
            Self::SameFolder => ErrorCode::new("move.sameFolder"),
            Self::Overlap => ErrorCode::new("move.overlap"),
            Self::TargetExists => ErrorCode::new("move.targetExists"),
            Self::NoSpace { needed, free } => {
                let mut coded = ErrorCode::with("move.noSpace", "needed", needed);
                coded.params.insert("free".into(), free);
                coded
            }
            Self::SpaceUnknown => ErrorCode::new("move.spaceUnknown"),
            Self::Cancelled => ErrorCode::new("move.cancelled"),
            Self::VerifyFailed => ErrorCode::new("move.verifyFailed"),
            Self::RecordChanged => ErrorCode::new("move.recordChanged"),
            Self::Io(os) => ErrorCode::with("move.io", "os", u64::from(os)),
        }
    }
}

impl From<MoveError> for AppError {
    fn from(err: MoveError) -> Self {
        Self::InvalidCoded { message: err.to_string(), code: err.code() }
    }
}

fn io_failed(err: &io::Error) -> MoveError {
    MoveError::Io(err.raw_os_error().and_then(|code| u32::try_from(code).ok()).unwrap_or(0))
}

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

/// Whether anything of the game runs, tracked by us or not: one of its own
/// processes, or any program inside its folder.
pub fn runs_inside(procs: &[ProcessInfo], game: &Game, source: &Path) -> bool {
    let own = GameFingerprint::new(&game.exe_path, &game.install_dir);
    let dirs = [normalize_path(&game.install_dir), normalize_path(&source.to_string_lossy())];
    procs.iter().any(|p| own.claim(p).is_some() || p.exe.as_deref().is_some_and(|exe| dirs.iter().any(|dir| is_under(exe, dir))))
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
        let personal = personal.into_iter().flatten().chain(trees.iter().cloned()).chain(exactly.iter().cloned()).collect();
        Self { trees, exactly, personal }
    }
}

/// Where a game is and where it goes: both resolved, plain absolute paths.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Route {
    pub source: PathBuf,
    pub dest: PathBuf,
}

/// The folder a path really is (`\\?\`, short names, junctions on the way
/// resolved), without the `\\?\` prefix.
fn resolved(path: &Path) -> io::Result<PathBuf> {
    let real = fs::canonicalize(path)?;
    let text = real.to_string_lossy();
    Ok(match (text.strip_prefix(r"\\?\UNC\"), text.strip_prefix(r"\\?\")) {
        (Some(share), _) => PathBuf::from(format!(r"\\{share}")),
        (None, Some(rest)) => PathBuf::from(rest),
        (None, None) => real,
    })
}

/// A comparable spelling: resolved when it exists, lower case.
fn key(path: &Path) -> String {
    normalize_path(&resolved(path).unwrap_or_else(|_| path.to_path_buf()).to_string_lossy())
}

/// Checks both ends of a move without changing anything. `others`: folders
/// and exes of the rest of the library.
pub fn plan(install_dir: &str, target_parent: &str, fence: &Fence, others: &[String]) -> Result<Route, MoveError> {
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
    if in_source(&parent_key) || dest_key == source_key || is_under(&source_key, &dest_key) {
        return Err(MoveError::Overlap);
    }
    if !is_free(&dest).map_err(|err| io_failed(&err))? {
        return Err(MoveError::TargetExists);
    }
    Ok(Route { source, dest })
}

/// Nothing there, or a real, empty folder.
fn is_free(dest: &Path) -> io::Result<bool> {
    match fs::symlink_metadata(dest) {
        Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(true),
        Err(err) => Err(err),
        Ok(meta) if !meta.is_dir() || is_link(&meta) => Ok(false),
        Ok(_) => Ok(fs::read_dir(dest)?.next().is_none()),
    }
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

// ── Progress ──────────────────────────────────────────────────────────────

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum MovePhase {
    Scanning,
    Copying,
    Verifying,
    Finalizing,
}

/// Payload of `vanta://game-move-progress`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MoveProgress {
    pub game_id: String,
    pub phase: MovePhase,
    pub copied_bytes: u64,
    pub total_bytes: u64,
    pub copied_files: u64,
    pub total_files: u64,
    /// `None` until it can be measured, and outside the copy.
    pub bytes_per_sec: Option<u64>,
}

/// Counts the work and reports it, at most every [`PROGRESS_EVERY`].
struct Meter<'a> {
    progress: MoveProgress,
    emit: &'a dyn Fn(&MoveProgress),
    last_sent: Instant,
    /// `(when, bytes copied)`, oldest first.
    window: VecDeque<(Instant, u64)>,
}

impl<'a> Meter<'a> {
    fn new(game_id: &str, emit: &'a dyn Fn(&MoveProgress)) -> Self {
        let progress = MoveProgress {
            game_id: game_id.to_owned(),
            phase: MovePhase::Scanning,
            copied_bytes: 0,
            total_bytes: 0,
            copied_files: 0,
            total_files: 0,
            bytes_per_sec: None,
        };
        let mut meter = Self { progress, emit, last_sent: Instant::now(), window: VecDeque::new() };
        meter.send();
        meter
    }

    fn send(&mut self) {
        self.last_sent = Instant::now();
        (self.emit)(&self.progress);
    }

    fn enter(&mut self, phase: MovePhase) {
        self.progress.phase = phase;
        self.progress.bytes_per_sec = None;
        self.window.clear();
        self.window.push_back((Instant::now(), self.progress.copied_bytes));
        self.send();
    }

    fn copied(&mut self, bytes: u64) {
        self.progress.copied_bytes += bytes;
        let now = Instant::now();
        if now.duration_since(self.last_sent) < PROGRESS_EVERY {
            return;
        }
        self.window.push_back((now, self.progress.copied_bytes));
        while self.window.len() > 2 && self.window.front().is_some_and(|(at, _)| now.duration_since(*at) > SPEED_WINDOW) {
            self.window.pop_front();
        }
        self.progress.bytes_per_sec = self.window.front().and_then(|(at, bytes)| {
            let millis = u64::try_from(now.duration_since(*at).as_millis()).ok().filter(|ms| *ms > 0)?;
            Some((self.progress.copied_bytes - bytes).saturating_mul(1000) / millis)
        });
        self.send();
    }
}

// ── The work ──────────────────────────────────────────────────────────────

#[derive(Debug, Clone, PartialEq, Eq)]
struct FileEntry {
    /// Relative to the game's folder.
    path: PathBuf,
    len: u64,
    modified: Option<SystemTime>,
    attributes: u32,
}

impl FileEntry {
    fn new(path: PathBuf, meta: &Metadata) -> Self {
        Self { path, len: meta.len(), modified: meta.modified().ok(), attributes: meta.file_attributes() }
    }

    fn is_still(&self, meta: &Metadata) -> bool {
        meta.len() == self.len && meta.modified().ok() == self.modified
    }

    /// Forced to the disk while it is written: a big file, and a read-only
    /// one, which cannot be opened for it again.
    fn flushed_at_once(&self) -> bool {
        self.len >= FLUSH_FROM || self.attributes & FILE_ATTRIBUTE_READONLY != 0
    }
}

/// Everything in a folder, links left out. Sorted, so two can be compared.
#[derive(Debug, Default)]
struct Inventory {
    /// Parents before their children.
    dirs: Vec<PathBuf>,
    files: Vec<FileEntry>,
    bytes: u64,
    links: u64,
}

impl Inventory {
    /// Strict: one entry that cannot be read fails the whole list (a move
    /// must not silently leave something behind).
    fn of(root: &Path, cancel: &AtomicBool) -> Result<Self, MoveError> {
        let mut found = Self::default();
        let mut open = vec![PathBuf::new()];
        while let Some(dir) = open.pop() {
            for entry in fs::read_dir(root.join(&dir)).map_err(|err| io_failed(&err))? {
                stop_if(cancel)?;
                let entry = entry.map_err(|err| io_failed(&err))?;
                let path = dir.join(entry.file_name());
                // Asked of the file itself: the size in a folder listing can
                // be out of date.
                let meta = fs::symlink_metadata(entry.path()).map_err(|err| io_failed(&err))?;
                if is_link(&meta) {
                    found.links += 1;
                } else if meta.is_dir() {
                    found.dirs.push(path.clone());
                    open.push(path);
                } else {
                    found.bytes += meta.len();
                    found.files.push(FileEntry::new(path, &meta));
                }
            }
        }
        found.dirs.sort();
        found.files.sort_by(|a, b| a.path.cmp(&b.path));
        Ok(found)
    }

    /// The same folders and files, each of the same size.
    fn matches(&self, other: &Self) -> bool {
        self.bytes == other.bytes
            && self.dirs == other.dirs
            && self.files.len() == other.files.len()
            && self.files.iter().zip(&other.files).all(|(a, b)| a.path == b.path && a.len == b.len)
    }
}

fn stop_if(cancel: &AtomicBool) -> Result<(), MoveError> {
    if cancel.load(Ordering::SeqCst) { Err(MoveError::Cancelled) } else { Ok(()) }
}

/// What a finished move did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Moved {
    pub bytes: u64,
    pub files: u64,
    /// Links and junctions that stayed in the old folder.
    pub skipped_links: u64,
    /// The old folder, when something in it could not be deleted.
    pub leftover: Option<PathBuf>,
}

/// The copy being made: removed again unless it is [`kept`](Self::keep).
struct PartialCopy<'a> {
    root: &'a Path,
    /// We made `root` itself (it was not an empty folder of the user's).
    created: bool,
    listed: &'a Inventory,
    kept: bool,
}

impl PartialCopy<'_> {
    fn keep(mut self) {
        self.kept = true;
    }
}

impl Drop for PartialCopy<'_> {
    fn drop(&mut self) {
        if self.kept {
            return;
        }
        let left = remove_listed(self.root, self.listed, false);
        let gone = !self.created || fs::remove_dir(self.root).is_ok();
        if left > 0 || !gone {
            tracing::warn!(left, "an unfinished game copy could not be removed completely");
        }
    }
}

/// Moves `route.source` to `route.dest` (see the module docs). `commit` gets
/// the new folder and must make the library point at it; its error undoes the
/// copy.
pub fn transfer(
    game_id: &str,
    route: &Route,
    cancel: &AtomicBool,
    free_space: &dyn Fn(&Path) -> Option<u64>,
    emit: &dyn Fn(&MoveProgress),
    commit: impl FnOnce(&Path) -> AppResult<()>,
) -> AppResult<Moved> {
    let Route { source, dest } = route;
    let mut meter = Meter::new(game_id, emit);
    let listed = Inventory::of(source, cancel)?;
    meter.progress.total_bytes = listed.bytes;
    meter.progress.total_files = listed.files.len() as u64;

    let needed = listed.bytes.saturating_add(SPACE_MARGIN);
    let free = dest.parent().and_then(free_space).ok_or(MoveError::SpaceUnknown)?;
    if free < needed {
        return Err(MoveError::NoSpace { needed, free }.into());
    }

    meter.enter(MovePhase::Copying);
    let created = match fs::create_dir(dest) {
        Ok(()) => true,
        Err(err) if err.kind() == io::ErrorKind::AlreadyExists => {
            if !is_free(dest).map_err(|err| io_failed(&err))? {
                return Err(MoveError::TargetExists.into());
            }
            false
        }
        Err(err) => return Err(io_failed(&err).into()),
    };
    let copy = PartialCopy { root: dest, created, listed: &listed, kept: false };
    copy_all(source, dest, &listed, cancel, &mut meter)?;

    meter.enter(MovePhase::Verifying);
    flush_rest(dest, &listed, cancel)?;
    let made = Inventory::of(dest, cancel)?;
    let now = Inventory::of(source, cancel)?;
    let unchanged = now.matches(&listed) && now.files.iter().zip(&listed.files).all(|(a, b)| a.modified == b.modified);
    if made.links > 0 || !made.matches(&listed) || !unchanged {
        tracing::warn!(files = listed.files.len(), copied = made.files.len(), unchanged, "a game copy did not match its source");
        return Err(MoveError::VerifyFailed.into());
    }
    stop_if(cancel)?;

    meter.enter(MovePhase::Finalizing);
    commit(dest)?;
    copy.keep();
    let leftover = delete_source(source, &listed).then(|| source.clone());
    Ok(Moved { bytes: listed.bytes, files: listed.files.len() as u64, skipped_links: listed.links, leftover })
}

fn copy_all(source: &Path, dest: &Path, listed: &Inventory, cancel: &AtomicBool, meter: &mut Meter<'_>) -> Result<(), MoveError> {
    for dir in &listed.dirs {
        stop_if(cancel)?;
        fs::create_dir(dest.join(dir)).map_err(|err| io_failed(&err))?;
    }
    let mut buffer = vec![0_u8; COPY_BUFFER];
    for file in &listed.files {
        stop_if(cancel)?;
        copy_file(&source.join(&file.path), &dest.join(&file.path), file, &mut buffer, cancel, meter)?;
        meter.progress.copied_files += 1;
    }
    Ok(())
}

fn copy_file(
    from: &Path,
    to: &Path,
    file: &FileEntry,
    buffer: &mut [u8],
    cancel: &AtomicBool,
    meter: &mut Meter<'_>,
) -> Result<(), MoveError> {
    let mut input = File::open(from).map_err(|err| io_failed(&err))?;
    // Never over a file; a read-only copy is still writable through this handle.
    let mut output = OpenOptions::new()
        .write(true)
        .create_new(true)
        .attributes(file.attributes & KEPT_ATTRIBUTES)
        .open(to)
        .map_err(|err| io_failed(&err))?;
    loop {
        stop_if(cancel)?;
        let read = input.read(buffer).map_err(|err| io_failed(&err))?;
        if read == 0 {
            break;
        }
        output.write_all(buffer.get(..read).unwrap_or_default()).map_err(|err| io_failed(&err))?;
        meter.copied(read as u64);
    }
    if let Some(modified) = file.modified {
        output.set_modified(modified).map_err(|err| io_failed(&err))?;
    }
    if file.flushed_at_once() {
        output.sync_all().map_err(|err| io_failed(&err))?;
    }
    Ok(())
}

/// Forces the files [`copy_file`] left in Windows' cache to the disk: the
/// original is deleted on the strength of the copy, so a power cut right
/// after the move must not be able to lose a part of it.
fn flush_rest(dest: &Path, listed: &Inventory, cancel: &AtomicBool) -> Result<(), MoveError> {
    let rest: Vec<&FileEntry> = listed.files.iter().filter(|file| !file.flushed_at_once()).collect();
    let next = AtomicUsize::new(0);
    let failed: Mutex<Option<MoveError>> = Mutex::new(None);
    std::thread::scope(|scope| {
        for _ in 0..FLUSH_AT_ONCE.min(rest.len()) {
            scope.spawn(|| {
                while let Some(file) = rest.get(next.fetch_add(1, Ordering::Relaxed)) {
                    if stop_if(cancel).is_err() || lock(&failed).is_some() {
                        return;
                    }
                    let flushed = OpenOptions::new().write(true).open(dest.join(&file.path)).and_then(|copy| copy.sync_all());
                    if let Err(err) = flushed {
                        lock(&failed).get_or_insert(io_failed(&err));
                    }
                }
            });
        }
    });
    stop_if(cancel)?;
    let failed = *lock(&failed);
    failed.map_or(Ok(()), Err)
}

/// Deletes the old folder after the move; `true` when something is left.
fn delete_source(source: &Path, listed: &Inventory) -> bool {
    for attempt in 0..2 {
        if attempt > 0 {
            std::thread::sleep(RETRY_DELETE_AFTER);
        }
        remove_listed(source, listed, true);
        match fs::remove_dir(source) {
            Ok(()) => return false,
            Err(err) if err.kind() == io::ErrorKind::NotFound => return false,
            Err(err) => tracing::debug!(error = %err, attempt, "the old game folder is not empty yet"),
        }
    }
    true
}

/// Deletes the listed files under `root`, then the listed folders that are
/// empty; nothing else. `unchanged_only` spares a file that is no longer what
/// was listed. Returns how many files stayed.
fn remove_listed(root: &Path, listed: &Inventory, unchanged_only: bool) -> u64 {
    // A folder swapped for a link meanwhile would lead the deletes elsewhere.
    let linked = |path: &Path| fs::symlink_metadata(path).is_ok_and(|meta| is_link(&meta));
    if linked(root) || listed.dirs.iter().any(|dir| linked(&root.join(dir))) {
        return listed.files.len() as u64;
    }
    let mut left = 0;
    for file in &listed.files {
        let path = root.join(&file.path);
        let Ok(meta) = fs::symlink_metadata(&path) else { continue };
        if (unchanged_only && !file.is_still(&meta)) || remove_file(&path, &meta).is_err() {
            left += 1;
        }
    }
    for dir in listed.dirs.iter().rev() {
        // Fails while something is inside: that is the point.
        drop(fs::remove_dir(root.join(dir)));
    }
    left
}

fn remove_file(path: &Path, meta: &Metadata) -> io::Result<()> {
    if meta.permissions().readonly() {
        let mut writable = meta.permissions();
        #[allow(clippy::permissions_set_readonly_false)] // Windows: only clears the read-only attribute.
        writable.set_readonly(false);
        fs::set_permissions(path, writable)?;
    }
    fs::remove_file(path)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::db::Db;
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
            db.run_blocking(|c| repo::relocate_game(c, &game, &text(dest), &text(&new_exe), 50).map(|_| ()))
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
