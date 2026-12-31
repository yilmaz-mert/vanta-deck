//! Moves a folder to another place, so that at every moment a whole copy of it
//! exists. Shared by the game mover (`library::mover`, Step 7.1) and by the
//! finished downloads that need no installer (`torrent`, Step 11.4); both do
//! their own checks first and hand over a [`Route`].
//!
//! # Interface
//! - [`transfer`] (blocking) does the work in four phases:
//!   1. `scanning` — lists every file and folder; then the free space must
//!      cover the files plus [`SPACE_MARGIN`].
//!   2. `copying` — into `route.dest`, never over a file.
//!   3. `verifying` — every file of the copy is forced to the disk (not only
//!      to Windows' cache), then the copy is listed again and must match file
//!      for file (name, size, count); the source must still be what was listed.
//!   4. `finalizing` — `commit` points the caller's record at the copy, and
//!      only then the source is deleted.
//!
//!   A cancel or any failure before `commit` succeeds removes the copy and
//!   leaves the source exactly as it was.
//! - [`rename`]: the instant way, when both ends are on one drive.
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
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant, SystemTime};

use serde::Serialize;

use super::error::{AppError, AppResult, ErrorCode};
use super::folder_remove::remove_file;
use super::links::is_link;

/// Free space that must be left over on the destination drive.
pub const SPACE_MARGIN: u64 = 512 * 1024 * 1024;
/// Progress events at most this often (a new phase is always announced).
const PROGRESS_EVERY: Duration = Duration::from_millis(250);
/// The shown speed is the average over this long.
const SPEED_WINDOW: Duration = Duration::from_secs(3);
pub(crate) const COPY_BUFFER: usize = 4 * 1024 * 1024;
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

/// Why a folder was not moved. The original folder is untouched in every case.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum MoveError {
    #[error("Oyun çalışırken taşınamaz; önce oyunu kapat")]
    Running,
    #[error("Başka bir taşıma sürüyor; bitmesini bekle")]
    Busy,
    /// Another action on a game that is being moved.
    #[error("Dosyalar taşınıyor; taşıma bitince yeniden dene")]
    InProgress,
    #[error("Steam oyunlarını Steam → Ayarlar → Depolama üzerinden taşıyın")]
    Steam,
    /// An Xbox game lives in a package only Windows may move (Step 16 F1).
    #[error("Xbox oyunlarını Xbox uygulaması üzerinden taşıyın")]
    Xbox,
    #[error("Klasör bulunamadı")]
    SourceMissing,
    #[error("Klasör bir bağlantı (symlink/junction); taşınamaz")]
    SourceLink,
    #[error("Klasör ortak bir klasör ya da sürücünün kendisi; içindeki başka dosyalar da taşınırdı")]
    SourceShared,
    #[error("Bu klasörde kütüphanedeki başka bir oyun da var; taşınamaz")]
    SharedWithGame,
    #[error("Bu klasör kütüphanedeki başka bir oyunun klasörünün içinde; taşınsaydı o oyun eksik kalırdı")]
    InsideOtherGame,
    /// Something reads or writes in the game's folder or in the place it goes to.
    #[error("Klasör şu an kullanılıyor (indirme, paylaşım, kurulum, kayıt yedekleme ya da açık bir film); bitince ya da durdurunca yeniden dene")]
    InUse,
    #[error("Hedef, var olan bir klasör olmalı")]
    TargetInvalid,
    #[error("Sistem klasörlerine (Windows, Program Files, sistem sürücüsünün kökü) taşınamaz")]
    TargetSystem,
    #[error("Steam'in oyun klasörü seçilemez: Steam kendi kurmadığı oyunu ne taşır ne kaldırır")]
    TargetSteam,
    #[error("Zaten bu klasörde")]
    SameFolder,
    #[error("Bir klasör kendi içine ya da onu kapsayan klasörün üzerine taşınamaz")]
    Overlap,
    #[error("Hedefte aynı adda dolu bir klasör var; üzerine yazılmadı")]
    TargetExists,
    /// Bytes the move needs (margin included) and what the drive has.
    #[error("Hedef sürücüde yeterli boş alan yok")]
    NoSpace { needed: u64, free: u64 },
    #[error("Hedef sürücünün boş alanı okunamadı")]
    SpaceUnknown,
    #[error("Taşıma iptal edildi; dosyalar eski yerinde")]
    Cancelled,
    #[error("Kopya kaynakla eşleşmedi; silindi, dosyalar eski yerinde")]
    VerifyFailed,
    /// The record was edited or removed while its folder was copied.
    #[error("Kayıt taşıma sırasında değişti; dosyalar eski yerinde")]
    RecordChanged,
    /// A Windows error while reading or writing.
    #[error("Dosyalar taşınamadı (Windows hata kodu {0}); hepsi eski yerinde")]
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
            Self::Xbox => ErrorCode::new("move.xbox"),
            Self::SourceMissing => ErrorCode::new("move.sourceMissing"),
            Self::SourceLink => ErrorCode::new("move.sourceLink"),
            Self::SourceShared => ErrorCode::new("move.sourceShared"),
            Self::SharedWithGame => ErrorCode::new("move.sharedWithGame"),
            Self::InsideOtherGame => ErrorCode::new("move.insideOtherGame"),
            Self::InUse => ErrorCode::new("move.inUse"),
            Self::TargetInvalid => ErrorCode::new("move.targetInvalid"),
            Self::TargetSystem => ErrorCode::new("move.targetSystem"),
            Self::TargetSteam => ErrorCode::new("move.targetSteam"),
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

/// Whether the drive (or network share) of `path` can be reached now: a
/// missing folder may be on an unplugged one. A link on the way counts as the
/// drive it leads to.
pub fn drive_is_there(path: &Path) -> bool {
    drive_behind(path, 8)
}

fn drive_behind(path: &Path, links: u32) -> bool {
    if !path.ancestors().last().is_some_and(Path::is_dir) {
        return false;
    }
    // The deepest part that is there: a link is, also when its target is not.
    let there = path.ancestors().find_map(|at| Some((at, fs::symlink_metadata(at).ok()?)));
    match there {
        Some((at, meta)) if is_link(&meta) && fs::metadata(at).is_err() => {
            links > 0 && fs::read_link(at).is_ok_and(|to| to.is_absolute() && drive_behind(&to, links - 1))
        }
        there => there.is_some(),
    }
}

pub(crate) fn io_failed(err: &io::Error) -> MoveError {
    MoveError::Io(err.raw_os_error().and_then(|code| u32::try_from(code).ok()).unwrap_or(0))
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Where a game is and where it goes: both resolved, plain absolute paths.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Route {
    pub source: PathBuf,
    pub dest: PathBuf,
}

/// The folder a path really is (`\\?\`, short names, junctions on the way
/// resolved), without the `\\?\` prefix.
pub(crate) fn resolved(path: &Path) -> io::Result<PathBuf> {
    let real = fs::canonicalize(path)?;
    let text = real.to_string_lossy();
    Ok(match (text.strip_prefix(r"\\?\UNC\"), text.strip_prefix(r"\\?\")) {
        (Some(share), _) => PathBuf::from(format!(r"\\{share}")),
        (None, Some(rest)) => PathBuf::from(rest),
        (None, None) => real,
    })
}

/// [`resolved`], also for a path that is gone (or cannot be opened): the part
/// that is there is resolved, the rest stays as written. For comparing paths:
/// without it, one place has two spellings as soon as its file is deleted.
pub(crate) fn resolved_or_gone(path: &Path) -> PathBuf {
    let there = path.ancestors().find_map(|at| resolved(at).ok().map(|real| (at, real)));
    match there.and_then(|(at, real)| Some((real, path.strip_prefix(at).ok()?))) {
        // Joining an empty rest would leave a separator at the end.
        Some((real, rest)) if rest.as_os_str().is_empty() => real,
        Some((real, rest)) => real.join(rest),
        None => path.to_path_buf(),
    }
}

/// Nothing there, or a real, empty folder.
pub(crate) fn is_free(dest: &Path) -> io::Result<bool> {
    match fs::symlink_metadata(dest) {
        Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(true),
        Err(err) => Err(err),
        Ok(meta) if !meta.is_dir() || is_link(&meta) => Ok(false),
        Ok(_) => Ok(fs::read_dir(dest)?.next().is_none()),
    }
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
    /// Who moves: the library game's id, or the finished download's.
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
pub(crate) struct FileEntry {
    /// Relative to the game's folder.
    pub(crate) path: PathBuf,
    pub(crate) len: u64,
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
pub(crate) struct Inventory {
    /// Parents before their children.
    dirs: Vec<PathBuf>,
    pub(crate) files: Vec<FileEntry>,
    pub(crate) bytes: u64,
    links: u64,
}

impl Inventory {
    /// Strict: one entry that cannot be read fails the whole list (a move
    /// must not silently leave something behind).
    pub(crate) fn of(root: &Path, cancel: &AtomicBool) -> Result<Self, MoveError> {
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

/// Moves `route.source` to `route.dest` by renaming it: instant, and nothing is
/// copied or deleted. `false` = the two are on different drives, use
/// [`transfer`]. When `commit` fails the folder goes back to where it was.
pub fn rename(route: &Route, commit: impl FnOnce(&Path) -> AppResult<()>) -> AppResult<bool> {
    const ERROR_NOT_SAME_DEVICE: i32 = 17;
    let Route { source, dest } = route;
    if !is_free(dest).map_err(|err| io_failed(&err))? {
        return Err(MoveError::TargetExists.into());
    }
    // Windows does not rename over a folder, not even an empty one.
    let emptied = dest.exists();
    if emptied {
        fs::remove_dir(dest).map_err(|err| io_failed(&err))?;
    }
    if let Err(err) = fs::rename(source, dest) {
        if emptied {
            drop(fs::create_dir(dest));
        }
        return if err.raw_os_error() == Some(ERROR_NOT_SAME_DEVICE) { Ok(false) } else { Err(io_failed(&err).into()) };
    }
    if let Err(err) = commit(dest) {
        if let Err(back) = fs::rename(dest, source) {
            tracing::warn!(error = %back, "a folder could not be put back after its record was refused");
        }
        return Err(err);
    }
    Ok(true)
}

/// Moves `route.source` to `route.dest` (see the module docs). `commit` gets
/// the new folder and must make the record point at it; its error undoes the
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
