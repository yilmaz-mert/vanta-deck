//! Where `tracing` writes (Step 16 F5): the console as before, and a log file
//! a user can send when something went wrong.
//!
//! - The file is `%LOCALAPPDATA%\<identifier>\logs\vanta.YYYY-MM-DD.log`
//!   (Tauri's `app_log_dir`; the date is UTC, as `tracing-appender` rotates).
//! - Only `info` and above, without colours, and the torrent engine only with
//!   its warnings: peers' addresses and tracker passkeys never reach the disk.
//! - At most [`KEEP_DAYS`] files and [`FOLDER_CAP`] bytes. Once a day's file
//!   passes [`DAY_BUDGET`], only warnings and errors are written that day.
//! - The file stays raw and on this PC; what leaves it goes through
//!   `core::redact` first (`core::diagnostics`).
//!
//! Logging never keeps the app from starting: without a folder, only the
//! console is written to.
//!
//! A release build has no console: [`log_panics`] is what makes a panic in a
//! library's task or thread leave a line.

use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use tracing::{Level, Metadata};
use tracing_appender::non_blocking::{NonBlocking, NonBlockingBuilder, WorkerGuard};
use tracing_appender::rolling::{RollingFileAppender, Rotation};
use tracing_subscriber::EnvFilter;
use tracing_subscriber::fmt::MakeWriter;
use tracing_subscriber::fmt::writer::OptionalWriter;
use tracing_subscriber::layer::SubscriberExt;
use tracing_subscriber::util::SubscriberInitExt;
use tracing_subscriber::{Layer, fmt};

/// At most this many daily files (`tracing-appender` deletes the oldest when the day turns).
pub const KEEP_DAYS: u32 = 7;
/// Lines that may wait for the file; more than that at once and the newest are
/// dropped (a log never holds up the app). The room for all of them is taken at
/// the start: `tracing-appender`'s own 128,000 cost about 4 MB for as long as the app
/// runs, and a busy day has a hundred or so.
const QUEUE_LINES: usize = 4096;
/// The whole folder; the oldest files go first, the newest is never deleted.
pub const FOLDER_CAP: u64 = 20 * 1024 * 1024;
/// After this much in one day's file, only warnings and errors are written.
pub const DAY_BUDGET: u64 = 4 * 1024 * 1024;

const PREFIX: &str = "vanta";
const SUFFIX: &str = "log";

/// The console's default (`RUST_LOG` overrides it). The torrent engine's task
/// and tracker logs name peers' addresses and tracker URLs (which may hold a
/// passkey): only its warnings are kept.
const CONSOLE_FILTER: &str =
    "info,vanta_deck_lib=debug,librqbit=warn,librqbit_dht=warn,librqbit_core=off,librqbit_tracker_comms=off";
/// The file's, fixed: no debug, nothing `RUST_LOG` could widen.
const FILE_FILTER: &str = "info,librqbit=warn,librqbit_dht=warn,librqbit_core=off,librqbit_tracker_comms=off";

/// Keeps the file writer's thread alive; dropped when `run()` returns, which
/// writes out what is still queued.
pub struct Logging {
    _guard: Option<WorkerGuard>,
    dir: Option<PathBuf>,
}

impl Logging {
    /// The folder the file goes to; `None` when there is no file.
    pub fn dir(&self) -> Option<&Path> {
        self.dir.as_deref()
    }
}

/// `%LOCALAPPDATA%\<identifier>\logs`: what Tauri's `app_log_dir` gives on
/// Windows, known before the app is built.
pub fn log_dir(identifier: &str) -> Option<PathBuf> {
    dirs::data_local_dir().map(|local| local.join(identifier).join("logs"))
}

/// Sets up the console and, when its folder can be made, the file. A second
/// call (tests) changes nothing.
pub fn init(identifier: &str) -> Logging {
    let console_filter = EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new(CONSOLE_FILTER));
    let console = fmt::layer().with_filter(console_filter);
    let opened = log_dir(identifier).ok_or_else(|| io::Error::other("no local app data folder")).and_then(|dir| open_file(&dir).map(|f| (f, dir)));
    let (file, logging, note) = match opened {
        Ok((File { writer, guard, pruned }, dir)) => {
            let layer = fmt::layer().with_ansi(false).with_writer(writer).with_filter(EnvFilter::new(FILE_FILTER));
            let note = pruned.err().map(|err| (err, "could not delete old log files"));
            (Some(layer), Logging { _guard: Some(guard), dir: Some(dir) }, note)
        }
        Err(err) => (None, Logging { _guard: None, dir: None }, Some((err, "no log file; logging to the console only"))),
    };
    // `try_init` so a second call is a no-op, not a panic.
    if tracing_subscriber::registry().with(console).with(file).try_init().is_ok()
        && let Some((err, what)) = note
    {
        tracing::warn!(error = %err, "{what}");
    }
    logging
}

/// From now on a panic anywhere in the process is logged, then handled as
/// before. Process-wide, so only `run()` calls it, never [`init`] (tests do).
pub fn log_panics() {
    let before = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let at = info.location().map(|l| format!("{}:{}", short_source(l.file()), l.line())).unwrap_or_default();
        tracing::error!(%at, panic = info.payload_as_str().unwrap_or("?"), "a thread panicked");
        before(info);
    }));
}

/// A library's source file from its own folder on (`tokio-1.52.0\src\…`):
/// what stands before it is a folder of the PC that built the app.
fn short_source(file: &str) -> &str {
    file.rsplit_once("index.crates.io-").and_then(|(_, rest)| rest.split_once(['\\', '/'])).map_or(file, |(_, rest)| rest)
}

/// Says once at start-up when the folder written to is not the one Tauri
/// reports (the diagnostics read Tauri's).
pub fn check_dir(logging: Option<&Path>, tauri: &Path) {
    if logging.is_some_and(|ours| ours != tauri) {
        tracing::warn!("the log folder is not Tauri's app_log_dir; the diagnostics will not find the log");
    }
}

struct File {
    writer: LogBudget,
    guard: WorkerGuard,
    /// Told once tracing is set up; the app goes on either way.
    pruned: io::Result<usize>,
}

fn open_file(dir: &Path) -> io::Result<File> {
    fs::create_dir_all(dir)?;
    let pruned = prune(dir, FOLDER_CAP);
    let appender = RollingFileAppender::builder()
        .rotation(Rotation::DAILY)
        .filename_prefix(PREFIX)
        .filename_suffix(SUFFIX)
        .max_log_files(KEEP_DAYS as usize)
        .build(dir)
        .map_err(io::Error::other)?;
    let today = today();
    let spent = fs::metadata(dir.join(file_name(today))).map(|m| m.len()).unwrap_or(0);
    let budget = Arc::new(Budget::new(today, spent, DAY_BUDGET));
    let counted = Counted { inner: appender, budget: Arc::clone(&budget), dir: dir.to_path_buf() };
    let (writer, guard) = NonBlockingBuilder::default().buffered_lines_limit(QUEUE_LINES).finish(counted);
    Ok(File { writer: LogBudget { inner: writer, budget }, guard, pruned })
}

/// One log file, newest first in [`log_files`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LogFile {
    pub path: PathBuf,
    pub bytes: u64,
}

/// Our log files in `dir`, newest first (the date is in the name). A missing
/// folder has none.
pub fn log_files(dir: &Path) -> io::Result<Vec<LogFile>> {
    let entries = match fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(err) => return Err(err),
    };
    let mut files = Vec::new();
    for entry in entries {
        let entry = entry?;
        let name = entry.file_name();
        let Some(name) = name.to_str() else { continue };
        if !(name.starts_with(&format!("{PREFIX}.")) && name.ends_with(&format!(".{SUFFIX}"))) {
            continue;
        }
        let meta = entry.metadata()?;
        if meta.is_file() {
            files.push(LogFile { path: entry.path(), bytes: meta.len() });
        }
    }
    files.sort_by(|a, b| b.path.file_name().cmp(&a.path.file_name()));
    Ok(files)
}

/// Deletes the oldest log files until the folder holds at most `cap` bytes.
/// The newest file stays, however big. Returns how many were deleted.
pub fn prune(dir: &Path, cap: u64) -> io::Result<usize> {
    let mut total = 0u64;
    let mut removed = 0;
    for (i, file) in log_files(dir)?.into_iter().enumerate() {
        total = total.saturating_add(file.bytes);
        if i > 0 && total > cap {
            fs::remove_file(&file.path)?;
            removed += 1;
        }
    }
    Ok(removed)
}

/// The day's byte count, shared by the writer thread (which counts) and the
/// threads that log (which ask whether the day's budget is spent).
struct Budget {
    day: AtomicU64,
    spent: AtomicU64,
    told: AtomicBool,
    cap: u64,
}

impl Budget {
    fn new(day: u64, spent: u64, cap: u64) -> Self {
        Self { day: AtomicU64::new(day), spent: AtomicU64::new(spent), told: AtomicBool::new(spent >= cap), cap }
    }

    fn spent_on(&self, day: u64) -> bool {
        self.day.load(Ordering::Relaxed) == day && self.spent.load(Ordering::Relaxed) >= self.cap
    }

    /// Counts `bytes` written on `day`. `turned` = a new day began;
    /// `crossed` = this write spent the budget.
    fn count(&self, day: u64, bytes: u64) -> Tally {
        let turned = self.day.swap(day, Ordering::Relaxed) != day;
        if turned {
            self.spent.store(0, Ordering::Relaxed);
            self.told.store(false, Ordering::Relaxed);
        }
        let after = self.spent.fetch_add(bytes, Ordering::Relaxed).saturating_add(bytes);
        let crossed = after >= self.cap && !self.told.swap(true, Ordering::Relaxed);
        Tally { turned, crossed }
    }
}

struct Tally {
    turned: bool,
    crossed: bool,
}

/// The file itself, on the writer thread: counts the day's bytes, prunes the
/// folder when the day turns and notes once when the budget is spent.
struct Counted<W: Write> {
    inner: W,
    budget: Arc<Budget>,
    dir: PathBuf,
}

impl<W: Write> Write for Counted<W> {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        let now = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
        let day = now / 86_400;
        let written = self.inner.write(buf)?;
        let counted = self.budget.count(day, written as u64);
        if counted.turned {
            // Errors here cannot be logged (we are the log); the next day tries again.
            let _ = prune(&self.dir, FOLDER_CAP);
        }
        if counted.crossed {
            let line = format!(
                "{}  WARN vanta_deck_lib::core::logging: log budget reached ({} MB today); only warnings and errors are written until the day turns (UTC)\n",
                stamp(now),
                self.budget.cap / (1024 * 1024)
            );
            self.inner.write_all(line.as_bytes())?;
        }
        Ok(written)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.inner.flush()
    }
}

/// What the file layer writes through: everything until the day's budget is
/// spent, then only warnings and errors.
struct LogBudget {
    inner: NonBlocking,
    budget: Arc<Budget>,
}

impl<'a> MakeWriter<'a> for LogBudget {
    type Writer = OptionalWriter<NonBlocking>;

    fn make_writer(&'a self) -> Self::Writer {
        OptionalWriter::some(self.inner.clone())
    }

    fn make_writer_for(&'a self, meta: &Metadata<'_>) -> Self::Writer {
        if passes(meta.level(), &self.budget, today()) { OptionalWriter::some(self.inner.clone()) } else { OptionalWriter::none() }
    }
}

fn passes(level: &Level, budget: &Budget, day: u64) -> bool {
    *level == Level::ERROR || *level == Level::WARN || !budget.spent_on(day)
}

/// Days since 1970-01-01, UTC.
fn today() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs() / 86_400).unwrap_or(0)
}

/// `vanta.2026-12-18.log`, as `tracing-appender` names a day's file.
fn file_name(day: u64) -> String {
    let (y, m, d) = civil(day);
    format!("{PREFIX}.{y:04}-{m:02}-{d:02}.{SUFFIX}")
}

/// `2026-12-18T13:02:11.000000Z`, the shape of the fmt layer's own stamps.
fn stamp(secs: u64) -> String {
    let (y, m, d) = civil(secs / 86_400);
    let s = secs % 86_400;
    format!("{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}.000000Z", s / 3600, s / 60 % 60, s % 60)
}

/// The calendar date of a day since 1970-01-01 (H. Hinnant's `civil_from_days`).
fn civil(day: u64) -> (u64, u64, u64) {
    let z = day + 719_468;
    let era = z / 146_097;
    let doe = z % 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + u64::from(m <= 2);
    (y, m, d)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::error::AppResult;
    use crate::core::test_support::scratch;

    fn write(dir: &Path, name: &str, bytes: usize) -> AppResult<()> {
        fs::write(dir.join(name), vec![b'x'; bytes])?;
        Ok(())
    }

    fn names(dir: &Path) -> AppResult<Vec<String>> {
        Ok(log_files(dir)?.into_iter().filter_map(|f| f.path.file_name().and_then(|n| n.to_str()).map(str::to_owned)).collect())
    }

    #[test]
    fn dates_match_the_appenders_names() {
        assert_eq!(civil(0), (1970, 1, 1));
        assert_eq!(civil(11_016), (2000, 2, 29));
        assert_eq!(civil(11_017), (2000, 3, 1));
        assert_eq!(civil(20_805), (2026, 12, 18));
        assert_eq!(file_name(20_805), "vanta.2026-12-18.log");
        assert_eq!(stamp(20_805 * 86_400 + 13 * 3600 + 2 * 60 + 11), "2026-12-18T13:02:11.000000Z");
    }

    #[test]
    fn lists_only_our_files_newest_first() -> AppResult<()> {
        let dir = scratch("logs-list")?;
        write(&dir, "vanta.2026-12-16.log", 10)?;
        write(&dir, "vanta.2026-12-18.log", 30)?;
        write(&dir, "vanta.2026-12-17.log", 20)?;
        write(&dir, "other.log", 5)?;
        write(&dir, "vanta.2026-12-18.txt", 5)?;
        fs::create_dir(dir.join("vanta.folder.log"))?;
        assert_eq!(names(&dir)?, ["vanta.2026-12-18.log", "vanta.2026-12-17.log", "vanta.2026-12-16.log"]);
        assert_eq!(log_files(&dir.join("missing"))?, []);
        fs::remove_dir_all(&dir)?;
        Ok(())
    }

    #[test]
    fn prune_deletes_the_oldest_over_the_cap() -> AppResult<()> {
        let dir = scratch("logs-prune")?;
        for (day, size) in [(14, 40), (15, 40), (16, 40), (17, 40), (18, 40)] {
            write(&dir, &format!("vanta.2026-12-{day}.log"), size)?;
        }
        write(&dir, "notes.txt", 500)?;
        assert_eq!(prune(&dir, 120)?, 2);
        assert_eq!(names(&dir)?, ["vanta.2026-12-18.log", "vanta.2026-12-17.log", "vanta.2026-12-16.log"]);
        assert!(dir.join("notes.txt").exists());
        assert_eq!(prune(&dir, 120)?, 0);
        fs::remove_dir_all(&dir)?;
        Ok(())
    }

    #[test]
    fn prune_keeps_the_newest_however_big() -> AppResult<()> {
        let dir = scratch("logs-prune-big")?;
        write(&dir, "vanta.2026-12-17.log", 10)?;
        write(&dir, "vanta.2026-12-18.log", 500)?;
        assert_eq!(prune(&dir, 100)?, 1);
        assert_eq!(names(&dir)?, ["vanta.2026-12-18.log"]);
        fs::remove_dir_all(&dir)?;
        Ok(())
    }

    #[test]
    fn the_budget_keeps_warnings_once_spent() {
        let budget = Budget::new(5, 0, 100);
        assert!(passes(&Level::INFO, &budget, 5));
        let first = budget.count(5, 60);
        assert!(!first.turned && !first.crossed);
        let second = budget.count(5, 60);
        assert!(second.crossed, "the line that spends the budget is noted once");
        assert!(!budget.count(5, 10).crossed);
        assert!(!passes(&Level::INFO, &budget, 5));
        assert!(!passes(&Level::DEBUG, &budget, 5));
        assert!(passes(&Level::WARN, &budget, 5));
        assert!(passes(&Level::ERROR, &budget, 5));
        // A new day starts over.
        assert!(passes(&Level::INFO, &budget, 6));
        let next = budget.count(6, 10);
        assert!(next.turned && !next.crossed);
        assert!(passes(&Level::INFO, &budget, 6));
    }

    #[test]
    fn a_panic_names_the_library_not_the_folders_of_the_build_pc() {
        let theirs = r"C:\Users\ci\.cargo\registry\src\index.crates.io-1949cf8c6b5b557f\librqbit-9.1.0\src\session.rs";
        assert_eq!(short_source(theirs), r"librqbit-9.1.0\src\session.rs");
        assert_eq!(short_source(r"src\core\db.rs"), r"src\core\db.rs");
    }

    #[test]
    fn a_restart_remembers_the_days_bytes() {
        let budget = Budget::new(5, 150, 100);
        assert!(!passes(&Level::INFO, &budget, 5));
        assert!(!budget.count(5, 10).crossed, "already noted before the restart");
    }

    #[test]
    fn the_writer_counts_and_notes_the_budget() -> AppResult<()> {
        let dir = scratch("logs-writer")?;
        let budget = Arc::new(Budget::new(today(), 0, 100));
        let mut sink = Counted { inner: Vec::new(), budget: Arc::clone(&budget), dir: dir.clone() };
        sink.write_all(&[b'a'; 60])?;
        sink.write_all(&[b'b'; 60])?;
        sink.write_all(&[b'c'; 10])?;
        let text = String::from_utf8_lossy(&sink.inner).into_owned();
        assert_eq!(text.matches("log budget reached").count(), 1);
        assert!(text.contains("  WARN vanta_deck_lib::core::logging: "));
        assert!(!passes(&Level::INFO, &budget, today()));
        fs::remove_dir_all(&dir)?;
        Ok(())
    }
}
