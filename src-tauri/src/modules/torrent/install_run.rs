//! The repack installer run on screen: one at a time, followed until it
//! closes, and never able to stay "running" for good.
//!
//! # Interface
//! - [`Installs::with_emitter`]: every snapshot goes to the closure, in order
//!   and with the state lock held: it must never wait for the main thread.
//! - [`Installs::claim`] takes the single install slot. The [`InstallSlot`]
//!   numbers the run and frees the slot when dropped, whichever way the start
//!   or the run ends (error, close, dismissal).
//! - [`Installs::begin`] publishes the started run and follows it on a task of
//!   its own until it ends, whichever comes first:
//!   - wizard ([`Started::Wizard`]): every [`INSTALL_TICK`] the helper
//!     processes, the folder size (walked less often as it fills,
//!     [`walk_every`]) and whether the installer process (pid + start
//!     time) is still there. The run ends on the installer's exit code
//!     ([`RunningSetup::wait`]) **or** when its process is gone for
//!     [`MISSES_TO_END`] ticks (the code is then given [`LATE_EXIT_GRACE`]
//!     to arrive), then it is classified by `installer::classify`.
//!   - engine ([`Started::Engine`], Step 4.6c): every [`ENGINE_TICK`] the new
//!     bytes of the engine's `events.jsonl` (plain `File::open`, which shares
//!     writing and deleting as the engine's handle needs) go through
//!     `engine::EngineState`; a changed state is sent, so at most 4 a second.
//!     It ends on the `done` line, the waiter's exit code, or the process
//!     gone ([`Liveness`], checked every [`INSTALL_TICK`]); then
//!     `engine::classify_engine`.
//! - [`Installs::cancel`] (engine): makes the run's cancel file; the engine
//!   stops within 30 s (or is ended by its own watchdog).
//! - [`Installs::dismiss`] ("Takibi bırak", wizard only): the user stops
//!   following a run. Nothing is ended or hidden; the run becomes
//!   `uncertain` and the slot is free again.
//! - [`Installs::partial_target`] + [`Installs::partial_removed`]: the folder
//!   of an unfinished engine run that may be cleaned, and the snapshot after;
//!   [`Installs::kept_entries`]: the library entries that were there first.
//! - [`Installs::restore`]: a run that ended while the app was closed
//!   (`sidecar::RunDir::unfinished`) shown again, as `interrupted`.
//! - [`Installs::answered`]: what the library said of the completed run on
//!   screen, once; it never makes a run "running" again.
//! - [`Installs::setup_fate`]: what became of the downloaded files the user
//!   wanted gone after it.
//! - [`Installs::status`], [`Installs::is_running_for`],
//!   [`Installs::finished_target`], [`Installs::forget`]: what the service
//!   needs to know about the run on screen.
//! - [`start_setup`]: starts `setup.exe` as the user, through UAC when its
//!   manifest demands it, at the priority the user picked (inherited by the
//!   decoders it starts).
//!
//! Every snapshot (`vanta://install-progress`) carries `(run_id, seq)`; it is
//! sent while the state lock is held, so snapshots leave in order and a stale
//! one can be told apart by the webview.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant, SystemTime};

use super::engine::{self, EngineState, LineBuffer};
use super::installer::{self, Helper};
use super::model::{ComponentAudit, InstallEngine, InstallPhase, InstallProgress, SetupFate};
use super::sidecar::{RunDir, RunMeta};
use crate::core::elevate::{self, StartPriority};
use crate::core::error::{AppError, AppResult};
use crate::core::event_bus::InstallLibraryOutcome;
use crate::core::inno;

/// A running repack installer (`InstallProgress`), about every 2 s.
pub const INSTALL_EVENT: &str = "vanta://install-progress";
/// `BELOW_NORMAL_PRIORITY_CLASS`: inherited by everything the setup starts.
const BELOW_NORMAL_PRIORITY_CLASS: u32 = 0x0000_4000;
/// How often a running installer's folder and processes are looked at.
const INSTALL_TICK: Duration = Duration::from_secs(2);
/// The wizard's folder is walked every tick while it is small; each
/// [`FILES_PER_EXTRA_SECOND`] files it holds add a second, up to [`WALK_SLOWEST`].
const FILES_PER_EXTRA_SECOND: u64 = 5_000;
const WALK_SLOWEST: Duration = Duration::from_secs(10);
/// Ticks in a row the installer's process may be missing before the run ends
/// without its exit code.
const MISSES_TO_END: u8 = 2;
/// Once the process is gone, how long the waiter still gets to report its code.
const LATE_EXIT_GRACE: Duration = Duration::from_secs(3);
/// How often an engine run's events file is read (and at most how often its
/// snapshot is sent).
const ENGINE_TICK: Duration = Duration::from_millis(250);
/// Engine ticks between two looks at the process table.
const LIVENESS_EVERY: u32 = 8;
/// After the `done` line, how long the engine gets to exit.
const ENGINE_EXIT_GRACE: Duration = Duration::from_secs(5);
/// Read from the events file per tick at most (the rest comes next tick).
const MAX_READ_PER_TICK: u64 = 1024 * 1024;

type Emit = Box<dyn Fn(&InstallProgress) + Send + Sync>;

/// Cheap `Clone` handle; all clones share the run on screen.
#[derive(Clone)]
pub struct Installs {
    inner: Arc<Shared>,
}

struct Shared {
    emit: Emit,
    /// The run holding the install slot.
    busy: Mutex<Option<u64>>,
    next_run: AtomicU64,
    next_seq: AtomicU64,
    /// The run on screen (also after it ended).
    current: Mutex<Option<InstallProgress>>,
    /// The engine run on screen: its folder and whether its target was fresh.
    engine_run: Mutex<Option<EngineRunInfo>>,
}

#[derive(Debug, Clone)]
struct EngineRunInfo {
    run: u64,
    dir: RunDir,
    fresh_target: bool,
    kept: KeptEntries,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The single install slot, held by one run; freed when dropped.
pub struct InstallSlot {
    inner: Arc<Shared>,
    run: u64,
}

impl Drop for InstallSlot {
    fn drop(&mut self) {
        let mut busy = lock(&self.inner.busy);
        // A dismissed run gave the slot up already; it may be another run's now.
        if *busy == Some(self.run) {
            *busy = None;
        }
    }
}

impl Installs {
    pub fn with_emitter(emit: impl Fn(&InstallProgress) + Send + Sync + 'static) -> Self {
        Self {
            inner: Arc::new(Shared {
                emit: Box::new(emit),
                busy: Mutex::new(None),
                next_run: AtomicU64::new(0),
                next_seq: AtomicU64::new(0),
                current: Mutex::new(None),
                engine_run: Mutex::new(None),
            }),
        }
    }

    /// Takes the install slot for a new run, or refuses while another holds it.
    pub fn claim(&self) -> AppResult<InstallSlot> {
        // The next run takes this one's place on screen, and with it the news of its setup files.
        let current = lock(&self.inner.current);
        if current.as_ref().is_some_and(InstallProgress::is_settling) {
            return Err(AppError::Conflict("Az önce kurulan oyun denetleniyor; bitince yeniden dene".into()));
        }
        let mut busy = lock(&self.inner.busy);
        if busy.is_some() {
            return Err(AppError::Conflict("Başka bir kurulum sürüyor".into()));
        }
        let run = self.inner.next_run.fetch_add(1, Ordering::SeqCst) + 1;
        *busy = Some(run);
        Ok(InstallSlot { inner: self.inner.clone(), run })
    }

    /// Whether a run holds the install slot, also before it shows (its prompt
    /// is being answered) and until it lets go, its setup files seen to.
    pub fn is_claimed(&self) -> bool {
        lock(&self.inner.current).as_ref().is_some_and(InstallProgress::is_settling) || lock(&self.inner.busy).is_some()
    }

    pub fn status(&self) -> Option<InstallProgress> {
        lock(&self.inner.current).clone()
    }

    /// The run on screen is still running and was started from record `id`.
    pub fn is_running_for(&self, id: i64) -> bool {
        lock(&self.inner.current).as_ref().is_some_and(|p| p.completed_id == id && p.phase == InstallPhase::Running)
    }

    /// The folder the last run from record `id` installed into, once it ended
    /// in anything but a cancel.
    pub fn finished_target(&self, id: i64) -> Option<PathBuf> {
        lock(&self.inner.current)
            .as_ref()
            .filter(|p| p.completed_id == id && !matches!(p.phase, InstallPhase::Running | InstallPhase::Cancelled))
            .map(|p| PathBuf::from(&p.target))
    }

    /// Forgets the run of record `id` once it is over (its record is gone).
    /// One the library is still asked about stays: its answer is how the user
    /// hears that the game was installed.
    pub fn forget(&self, id: i64) {
        let mut current = lock(&self.inner.current);
        if current.as_ref().is_some_and(|p| p.completed_id == id && p.phase != InstallPhase::Running && !p.is_settling() && !p.is_unanswered()) {
            *current = None;
        }
    }

    /// Record `id` was downloaded once more: a run that ended with its files
    /// deleted says nothing about the new ones.
    pub fn downloaded_again(&self, id: i64) {
        let mut current = lock(&self.inner.current);
        if current.as_ref().is_some_and(|p| p.completed_id == id && p.setup_fate == Some(SetupFate::Deleted)) {
            *current = None;
        }
    }

    /// Publishes a started run (`progress` with its run number) and follows
    /// it until it ends; returns the first snapshot.
    pub fn begin(&self, slot: InstallSlot, mut progress: InstallProgress, started: Started, started_at: i64) -> InstallProgress {
        match started {
            Started::Wizard(running) => {
                progress.engine = InstallEngine::Wizard;
                let first = self.publish_start(&slot, progress);
                self.spawn_monitor(slot, running, PathBuf::from(&first.target), started_at);
                first
            }
            Started::Engine(run) => {
                progress.engine = InstallEngine::Arc;
                *lock(&self.inner.engine_run) =
                    Some(EngineRunInfo { run: slot.run, dir: run.dir.clone(), fresh_target: run.fresh_target, kept: run.kept.clone() });
                let first = self.publish_start(&slot, progress);
                self.spawn_engine_monitor(slot, run);
                first
            }
        }
    }

    /// Asks the running engine run of record `id` to stop: its cancel file is
    /// made (only its existence counts). Nothing is ended from here.
    pub fn cancel(&self, id: i64) -> AppResult<InstallProgress> {
        let mut current = lock(&self.inner.current);
        let progress = current
            .as_mut()
            .filter(|p| p.completed_id == id && p.phase == InstallPhase::Running)
            .ok_or_else(|| AppError::NotFound("Süren kurulum".into()))?;
        if progress.engine != InstallEngine::Arc {
            return Err(AppError::Conflict("Repack sihirbazı kendi penceresinden iptal edilir".into()));
        }
        let cancel_file = lock(&self.inner.engine_run)
            .as_ref()
            .filter(|info| info.run == progress.run_id)
            .map(|info| info.dir.cancel_file())
            .ok_or_else(|| AppError::NotFound("Süren kurulum".into()))?;
        if !progress.cancel_requested {
            std::fs::OpenOptions::new().write(true).create(true).truncate(false).open(&cancel_file)?;
            progress.cancel_requested = true;
            tracing::info!(run = progress.run_id, "the user cancelled an engine install");
        }
        self.send(progress);
        Ok(progress.clone())
    }

    /// The folder of record `id`'s ended engine run, when its unfinished
    /// files may be removed (fresh target, nothing writing there any more).
    pub fn partial_target(&self, id: i64) -> AppResult<(u64, PathBuf, bool)> {
        let current = lock(&self.inner.current);
        let progress = current
            .as_ref()
            .filter(|p| p.completed_id == id && p.phase != InstallPhase::Running && p.partial_cleanable)
            .ok_or_else(|| AppError::NotFound("Temizlenebilir yarım kurulum".into()))?;
        let fresh = lock(&self.inner.engine_run).as_ref().is_some_and(|info| info.run == progress.run_id && info.fresh_target);
        Ok((progress.run_id, PathBuf::from(&progress.target), fresh))
    }

    /// What was known of run `run`'s folder at its start and when it ended;
    /// nothing for one that was read back ([`Installs::restore`]).
    pub fn kept_entries(&self, run: u64) -> KeptEntries {
        lock(&self.inner.engine_run).as_ref().filter(|info| info.run == run).map(|info| info.kept.clone()).unwrap_or_default()
    }

    /// Some of run `run`'s unfinished files could not be deleted, or the drive
    /// went away in the middle of it. Deleting the
    /// others changed the folders: that is nothing new in there, so the next try
    /// is not refused for it.
    pub fn partly_removed(&self, run: u64) {
        if let Some(info) = lock(&self.inner.engine_run).as_mut().filter(|info| info.run == run && info.kept.ended_at.is_some()) {
            info.kept.ended_at = Some(SystemTime::now());
        }
    }

    /// After the unfinished files of run `run` were removed.
    pub fn partial_removed(&self, run: u64) -> Option<InstallProgress> {
        let mut current = lock(&self.inner.current);
        let progress = current.as_mut().filter(|p| p.run_id == run && p.phase != InstallPhase::Running)?;
        progress.partial_cleanable = false;
        progress.written_bytes = 0;
        self.send(progress);
        Some(progress.clone())
    }

    /// The library's answer for run `run`: only while it is the one on
    /// screen, completed and not answered yet (`false` otherwise). Not from
    /// inside the emitter: the state is locked there.
    pub fn answered(&self, run: u64, outcome: InstallLibraryOutcome, game_id: Option<String>) -> bool {
        let mut current = lock(&self.inner.current);
        let waiting = |p: &&mut InstallProgress| p.run_id == run && p.phase == InstallPhase::Completed && p.library.is_none();
        let Some(progress) = current.as_mut().filter(waiting) else { return false };
        progress.library = Some(outcome);
        progress.game_id = game_id.filter(|_| outcome != InstallLibraryOutcome::Pick);
        self.send(progress);
        true
    }

    /// Where the downloaded files of completed run `run` stand, when they were
    /// to go (`false`: another run is on screen, or nobody asked for it).
    /// `freed`: with `Deleted`.
    /// `None`: nothing will, the run ended in a way that keeps them.
    pub fn setup_fate(&self, run: u64, fate: impl Into<Option<SetupFate>>, freed: Option<u64>) -> bool {
        let mut current = lock(&self.inner.current);
        let asked = |p: &&mut InstallProgress| p.run_id == run && p.phase == InstallPhase::Completed && p.setup_fate.is_some();
        let Some(progress) = current.as_mut().filter(asked) else { return false };
        progress.setup_fate = fate.into();
        progress.setup_freed = freed;
        self.send(progress);
        true
    }

    /// Shows a run that ended while the app was closed (read back from its
    /// folder): numbered like a new run, never running, `interrupted`.
    pub fn restore(&self, mut progress: InstallProgress, dir: RunDir, fresh_target: bool) {
        let mut current = lock(&self.inner.current);
        if current.is_some() || lock(&self.inner.busy).is_some() {
            return;
        }
        let run = self.inner.next_run.fetch_add(1, Ordering::SeqCst) + 1;
        progress.run_id = run;
        progress.interrupted = true;
        *lock(&self.inner.engine_run) = Some(EngineRunInfo { run, dir, fresh_target, kept: KeptEntries::default() });
        self.send(&mut progress);
        *current = Some(progress);
    }

    fn publish_start(&self, slot: &InstallSlot, mut progress: InstallProgress) -> InstallProgress {
        let mut current = lock(&self.inner.current);
        progress.run_id = slot.run;
        progress.phase = InstallPhase::Running;
        progress.dismissed = false;
        self.send(&mut progress);
        *current = Some(progress.clone());
        progress
    }

    /// "Takibi bırak": the running run of record `id` is no longer followed.
    /// Nothing is ended or hidden; it ends as `uncertain` and frees the slot.
    pub fn dismiss(&self, id: i64) -> AppResult<InstallProgress> {
        let mut current = lock(&self.inner.current);
        let progress = current
            .as_mut()
            .filter(|p| p.completed_id == id && p.phase == InstallPhase::Running)
            .ok_or_else(|| AppError::NotFound("Süren kurulum".into()))?;
        if progress.engine == InstallEngine::Arc {
            return Err(AppError::Conflict("Vanta kurulum motoru İptal ile durdurulur".into()));
        }
        progress.phase = InstallPhase::Uncertain;
        progress.dismissed = true;
        progress.pid = None;
        progress.redist_running = false;
        progress.file_check_open = false;
        let run = progress.run_id;
        {
            let mut busy = lock(&self.inner.busy);
            if *busy == Some(run) {
                *busy = None;
            }
        }
        self.send(progress);
        tracing::info!(run, "the user stopped following an installer run");
        Ok(progress.clone())
    }

    /// Whether run `run` is the one on screen and still running.
    fn is_live(&self, run: u64) -> bool {
        lock(&self.inner.current).as_ref().is_some_and(|p| p.run_id == run && p.phase == InstallPhase::Running)
    }

    /// Changes run `run` while it is still running and sends the snapshot;
    /// a dismissed or replaced run is left alone (`false`).
    fn update(&self, run: u64, change: impl FnOnce(&mut InstallProgress)) -> bool {
        let mut current = lock(&self.inner.current);
        let Some(progress) = current.as_mut().filter(|p| p.run_id == run && p.phase == InstallPhase::Running) else {
            return false;
        };
        change(progress);
        self.send(progress);
        true
    }

    /// Numbers and sends a snapshot. Called with the state lock held, so
    /// snapshots leave in `seq` order.
    fn send(&self, progress: &mut InstallProgress) {
        progress.seq = self.inner.next_seq.fetch_add(1, Ordering::SeqCst) + 1;
        (self.inner.emit)(progress);
    }

    /// Follows the installer until it closes (or its process is gone): the
    /// growing folder and the helpers every [`INSTALL_TICK`], then how it ended.
    fn spawn_monitor(&self, slot: InstallSlot, running: RunningSetup, target: PathBuf, started_at: i64) {
        let installs = self.clone();
        tauri::async_runtime::spawn(async move {
            let run = slot.run;
            let pid = running.pid();
            let closed = tokio::task::spawn_blocking(move || running.wait());
            tokio::pin!(closed);
            let mut scanner = HelperScan::new();
            let mut liveness = Liveness::default();
            let mut next_walk = Instant::now();
            let exit = loop {
                let gone = tokio::select! {
                    exit = &mut closed => break joined(exit),
                    () = tokio::time::sleep(INSTALL_TICK) => {
                        if !installs.is_live(run) {
                            // Dismissed: the slot is free already; nothing more to report.
                            return;
                        }
                        let folder = target.clone();
                        let walk = Instant::now() >= next_walk;
                        let looked = tokio::task::spawn_blocking(move || {
                            let seen = scanner.scan(pid);
                            (scanner, seen, walk.then(|| installer::dir_tally(&folder)))
                        })
                        .await;
                        match looked {
                            Ok((back, seen, walked)) => {
                                scanner = back;
                                if let Some((_, files)) = walked {
                                    next_walk = Instant::now() + walk_every(files);
                                }
                                installs.update(run, |p| {
                                    if let Some((written, _)) = walked {
                                        p.written_bytes = written;
                                    }
                                    p.redist_running = seen.redist;
                                    p.file_check_open = seen.file_check;
                                });
                                pid.is_some() && liveness.observe(seen.installer)
                            }
                            Err(err) => {
                                tracing::warn!(error = %err, "installer watch task failed");
                                scanner = HelperScan::new();
                                false
                            }
                        }
                    }
                };
                if gone {
                    tracing::info!(run, ?pid, "installer process is gone without an exit code; ending the run");
                    break tokio::time::timeout(LATE_EXIT_GRACE, &mut closed).await.ok().and_then(joined);
                }
            };
            if !installs.is_live(run) {
                return;
            }
            let folder = target.clone();
            let ended = tokio::task::spawn_blocking(move || {
                let written = installer::dir_size(&folder);
                let phase = installer::classify(exit, installer::fresh_uninstaller(&folder, started_at), written);
                let components = matches!(phase, InstallPhase::Completed | InstallPhase::Uncertain)
                    .then(|| inno::inno_record(&folder))
                    .flatten()
                    .map(|record| ComponentAudit {
                        redist_selected: installer::redist_components(&record.selected),
                        selected: record.selected,
                        deselected: record.deselected,
                    });
                let has_manifest = phase != InstallPhase::Cancelled && !installer::installed_manifests(&folder).is_empty();
                (phase, written, components, has_manifest)
            })
            .await
            .unwrap_or((InstallPhase::Uncertain, 0, None, false));
            let (phase, written, components, has_manifest) = ended;
            installs.update(run, |p| {
                p.phase = phase;
                p.written_bytes = written;
                p.exit_code = exit;
                p.pid = None;
                p.redist_running = false;
                p.file_check_open = false;
                p.components = components;
                p.has_installed_manifest = has_manifest;
            });
            // The slot goes only after the last snapshot left.
            drop(slot);
            tracing::info!(run, ?exit, ?phase, written, "repack installer closed");
        });
    }
}

impl Installs {
    /// Follows an engine run: its events file every [`ENGINE_TICK`], its
    /// process every [`LIVENESS_EVERY`] ticks, until `done`, the exit code or
    /// the process gone; then the result, and the slot is freed.
    fn spawn_engine_monitor(&self, slot: InstallSlot, run: EngineRun) {
        let installs = self.clone();
        tauri::async_runtime::spawn(async move {
            let id = slot.run;
            let EngineRun { process, dir, fresh_target, .. } = run;
            let pid = process.pid();
            let closed = tokio::task::spawn_blocking(move || process.wait());
            tokio::pin!(closed);
            let watch = Arc::new(Mutex::new(EngineWatch::new(dir.events(), pid)));
            let mut ticks: u32 = 0;
            let mut ticker = tokio::time::interval(ENGINE_TICK);
            ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
            let mut gone = false;
            // The engine's exit code, when the waiter could read it.
            let exit = loop {
                tokio::select! {
                    code = &mut closed => break joined(code),
                    _ = ticker.tick() => {
                        ticks = ticks.wrapping_add(1);
                        let look = ticks.is_multiple_of(LIVENESS_EVERY);
                        let shared = watch.clone();
                        let looked = tokio::task::spawn_blocking(move || {
                            let mut watch = lock(&shared);
                            let changed = watch.read();
                            (changed, look && watch.process_gone(), watch.state.done.is_some())
                        })
                        .await;
                        let (changed, seen_gone, done) = looked.unwrap_or_else(|err| {
                            tracing::warn!(error = %err, run = id, "engine watch task failed");
                            (false, false, false)
                        });
                        if changed {
                            let watch = lock(&watch);
                            installs.update(id, |p| show(&watch.state, p));
                        }
                        if done {
                            break tokio::time::timeout(ENGINE_EXIT_GRACE, &mut closed).await.ok().and_then(joined);
                        }
                        if seen_gone {
                            tracing::info!(run = id, ?pid, "install engine process is gone; ending the run");
                            gone = true;
                            break tokio::time::timeout(LATE_EXIT_GRACE, &mut closed).await.ok().and_then(joined);
                        }
                    }
                }
            };
            // Whatever the engine wrote last (the `done` line after an exit).
            let shared = watch.clone();
            if let Err(err) = tokio::task::spawn_blocking(move || lock(&shared).read()).await {
                tracing::warn!(error = %err, run = id, "engine watch task failed at the end");
            }
            let watch = lock(&watch);
            let phase = engine::classify_engine(watch.state.done.as_ref(), exit);
            // Nothing writes into the folder any more: the engine exited, or its
            // process is gone (its own watchdog ends it 30 s after a cancel).
            let quiet = exit.is_some() || gone || watch.state.done.is_some();
            let cleanable = fresh_target && quiet && phase != InstallPhase::Completed;
            if let Some(info) = lock(&installs.inner.engine_run).as_mut().filter(|info| info.run == id && quiet) {
                info.kept.ended_at = Some(SystemTime::now());
            }
            installs.update(id, |p| {
                show(&watch.state, p);
                p.phase = phase;
                p.exit_code = exit;
                p.pid = None;
                p.bytes_per_sec = None;
                p.eta_secs = None;
                p.report = watch.state.report();
                p.partial_cleanable = cleanable;
            });
            dir.mark_ended();
            drop(slot);
            tracing::info!(run = id, ?exit, ?phase, written = watch.state.written, "install engine run ended");
        });
    }
}

/// The dialog's view of the engine state.
fn show(state: &EngineState, p: &mut InstallProgress) {
    p.stage = state.stage;
    p.step = state.step.clone();
    p.percent = state.percent;
    p.bytes_per_sec = state.bytes_per_sec;
    p.eta_secs = state.eta_secs;
    p.written_bytes = state.written;
}

/// Reads an engine run's events file as it grows, and looks for its process.
struct EngineWatch {
    events: PathBuf,
    offset: u64,
    buffer: LineBuffer,
    state: EngineState,
    pid: Option<u32>,
    scanner: HelperScan,
    liveness: Liveness,
}

impl EngineWatch {
    fn new(events: PathBuf, pid: Option<u32>) -> Self {
        Self {
            events,
            offset: 0,
            buffer: LineBuffer::default(),
            state: EngineState::default(),
            pid,
            scanner: HelperScan::new(),
            liveness: Liveness::default(),
        }
    }

    /// Takes in what was appended since the last read; `true` when what the
    /// dialog shows changed. A file not there yet is not an error.
    fn read(&mut self) -> bool {
        use std::io::{Read, Seek, SeekFrom};
        // `File::open` shares reading, writing and deleting: the engine's
        // handle (write + delete access, read sharing) allows nothing less.
        let Ok(mut file) = std::fs::File::open(&self.events) else { return false };
        if file.seek(SeekFrom::Start(self.offset)).is_err() {
            return false;
        }
        let mut bytes = Vec::new();
        if file.take(MAX_READ_PER_TICK).read_to_end(&mut bytes).is_err() {
            return false;
        }
        self.offset += bytes.len() as u64;
        let mut changed = false;
        for text in self.buffer.push(&bytes) {
            if let Some(line) = engine::parse_line(&text) {
                changed |= self.state.apply(line);
            }
        }
        changed
    }

    /// The engine's process (pid from the start, else from `hello`) missing
    /// for [`MISSES_TO_END`] looks in a row. Only that process is refreshed.
    fn process_gone(&mut self) -> bool {
        let Some(pid) = self.pid.or(self.state.pid) else { return false };
        self.liveness.observe(self.scanner.start_time(pid))
    }
}

/// The engine's process id, from the `hello` line of its events.
pub fn restored_pid(events: &[u8]) -> Option<u32> {
    let mut buffer = LineBuffer::default();
    buffer.push(events).iter().filter_map(|text| engine::parse_line(text)).find_map(|line| match line.body {
        engine::Body::Hello { pid, .. } => Some(pid),
        _ => None,
    })
}

/// The engine run read back from a run folder that nobody saw end.
pub fn restored_progress(meta: &RunMeta, events: &[u8], process_alive: bool) -> (InstallProgress, bool) {
    let mut buffer = LineBuffer::default();
    let mut state = EngineState::default();
    let mut bytes = events.to_vec();
    if !bytes.ends_with(b"\n") {
        bytes.push(b'\n');
    }
    for text in buffer.push(&bytes) {
        if let Some(line) = engine::parse_line(&text) {
            state.apply(line);
        }
    }
    let phase = engine::classify_engine(state.done.as_ref(), None);
    let mut progress = new_progress(meta.completed_id, meta.name.clone(), meta.target.clone(), InstallEngine::Arc, None, true, meta.started_at);
    show(&state, &mut progress);
    progress.phase = phase;
    progress.bytes_per_sec = None;
    progress.eta_secs = None;
    progress.exit_code = state.done.as_ref().map(|d| d.exit_code);
    progress.report = state.report();
    progress.partial_cleanable = meta.fresh_target && !process_alive && phase != InstallPhase::Completed;
    (progress, meta.fresh_target)
}

/// The first snapshot of a run (numbered by [`Installs::begin`]).
pub fn new_progress(
    completed_id: i64,
    name: String,
    target: String,
    engine: InstallEngine,
    pid: Option<u32>,
    elevated: bool,
    started_at: i64,
) -> InstallProgress {
    InstallProgress {
        run_id: 0,
        seq: 0,
        dismissed: false,
        completed_id,
        name,
        target,
        engine,
        phase: InstallPhase::Running,
        written_bytes: 0,
        pid,
        elevated,
        started_at,
        exit_code: None,
        redist_running: false,
        file_check_open: false,
        components: None,
        has_installed_manifest: false,
        percent: None,
        stage: None,
        step: None,
        bytes_per_sec: None,
        eta_secs: None,
        cancel_requested: false,
        report: None,
        partial_cleanable: false,
        interrupted: false,
        planned: false,
        library: None,
        game_id: None,
        setup_fate: None,
        setup_freed: None,
        shortcut: false,
    }
}

fn joined(result: Result<Option<i32>, tokio::task::JoinError>) -> Option<i32> {
    result.unwrap_or_else(|err| {
        tracing::warn!(error = %err, "installer wait task failed");
        None
    })
}

/// Whether the installer's process is still the one started: its pid seen in
/// the process table with the start time it had at the first sighting (a
/// reused pid is another process). Gone after [`MISSES_TO_END`] misses in a row.
#[derive(Debug, Default)]
struct Liveness {
    start: Option<u64>,
    missed: u8,
}

impl Liveness {
    /// `seen` = the pid's start time when it is in the table. `true` once gone.
    fn observe(&mut self, seen: Option<u64>) -> bool {
        let same = match (seen, self.start) {
            (Some(now), Some(first)) => now == first,
            (Some(now), None) => {
                self.start = Some(now);
                true
            }
            (None, _) => false,
        };
        self.missed = if same { 0 } else { self.missed.saturating_add(1) };
        self.missed >= MISSES_TO_END
    }
}

/// How long the wizard's folder rests after a walk that counted `files`:
/// 2 s, plus a second per [`FILES_PER_EXTRA_SECOND`] files, at most 10 s.
fn walk_every(files: u64) -> Duration {
    (INSTALL_TICK + Duration::from_secs(files / FILES_PER_EXTRA_SECOND)).min(WALK_SLOWEST)
}

/// A started run: the repack's wizard, or the install engine.
pub enum Started {
    Wizard(RunningSetup),
    Engine(EngineRun),
}

/// Library entries that already pointed into the run's folder while it was
/// still empty (a game that was removed with its entry kept), and when the
/// run ended. Known only for a run this app followed from start to end.
#[derive(Debug, Clone, Default)]
pub struct KeptEntries {
    pub places: Vec<String>,
    pub ended_at: Option<SystemTime>,
}

/// The install engine started through UAC, and the folder it reports into.
pub struct EngineRun {
    pub process: elevate::ElevatedProcess,
    pub dir: RunDir,
    /// The target did not exist or was empty before the run.
    pub fresh_target: bool,
    pub kept: KeptEntries,
}

/// A started installer whose end can be awaited.
pub enum RunningSetup {
    /// Started as the user: our own child.
    Direct(std::process::Child),
    /// Started through UAC: a hidden, non-elevated PowerShell waits on it.
    Elevated(elevate::ElevatedProcess),
}

impl RunningSetup {
    pub fn pid(&self) -> Option<u32> {
        match self {
            Self::Direct(child) => Some(child.id()),
            Self::Elevated(process) => process.pid(),
        }
    }

    pub fn elevated(&self) -> bool {
        matches!(self, Self::Elevated(_))
    }

    /// Blocks until the installer closed. Inno's loader waits for its
    /// `setup.tmp`, so this is the whole run; the code is `None` when it
    /// could not be read.
    fn wait(self) -> Option<i32> {
        match self {
            Self::Direct(mut child) => child.wait().ok().and_then(|status| status.code()),
            Self::Elevated(process) => process.wait(),
        }
    }
}

/// Starts `setup` with the Inno arguments `args` (a raw command-line tail we
/// built, never user text): as the user first, through the UAC prompt when
/// its manifest demands admin (FitGirl's does).
pub fn start_setup(setup: &Path, dir: &Path, args: &str, priority: StartPriority) -> AppResult<RunningSetup> {
    use std::os::windows::process::CommandExt;
    let spawned = std::process::Command::new(setup)
        .raw_arg(args)
        .creation_flags(creation_flags(priority))
        .current_dir(dir)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn();
    match spawned {
        Ok(child) => Ok(RunningSetup::Direct(child)),
        Err(err) if elevate::needs_elevation(&err) => Ok(RunningSetup::Elevated(elevate::spawn_elevated_waiting(setup, dir, args, priority)?)),
        Err(err) => Err(err.into()),
    }
}

/// CreateProcess flags for a start at `priority` (0 = Windows decides).
fn creation_flags(priority: StartPriority) -> u32 {
    match priority {
        StartPriority::Normal => 0,
        StartPriority::BelowNormal => BELOW_NORMAL_PRIORITY_CLASS,
    }
}

/// One look at the process table.
#[derive(Debug, Clone, Copy, Default)]
struct Seen {
    /// A redistributable installer is running.
    redist: bool,
    /// The file check (QuickSFV) is open.
    file_check: bool,
    /// The installer's own process: its start time, when its pid is there.
    installer: Option<u64>,
}

/// Looks for the installer and the helpers it starts, by pid and executable
/// name only (elevated processes hide their path): redistributables and
/// QuickSFV. Read-only; nothing is ever closed.
struct HelperScan(Option<sysinfo::System>);

impl HelperScan {
    fn new() -> Self {
        Self(sysinfo::System::new().ok())
    }

    fn scan(&mut self, installer_pid: Option<u32>) -> Seen {
        use sysinfo::{Pid, ProcessRefreshKind, ProcessesToUpdate};
        let Some(system) = self.0.as_mut() else {
            // Without a process table the installer counts as present: only
            // its exit code (or the user) can end the run then.
            return Seen { installer: Some(0), ..Seen::default() };
        };
        system.refresh_processes_specifics(ProcessesToUpdate::All, true, ProcessRefreshKind::nothing());
        let mut seen = Seen {
            installer: installer_pid.and_then(|pid| system.process(Pid::from_u32(pid))).map(sysinfo::Process::start_time),
            ..Seen::default()
        };
        for process in system.processes().values() {
            match installer::helper_kind(&process.name().to_string_lossy()) {
                Some(Helper::Redist) => seen.redist = true,
                Some(Helper::FileCheck) => seen.file_check = true,
                None => {}
            }
        }
        seen
    }

    /// The start time of `pid` alone, when it is in the table; only that
    /// process is refreshed.
    fn start_time(&mut self, pid: u32) -> Option<u64> {
        use sysinfo::{Pid, ProcessRefreshKind, ProcessesToUpdate};
        // Without a process table the process counts as present, as in `scan`.
        let Some(system) = self.0.as_mut() else { return Some(0) };
        let pid = Pid::from_u32(pid);
        system.refresh_processes_specifics(ProcessesToUpdate::Some(&[pid]), true, ProcessRefreshKind::nothing());
        system.process(pid).map(sysinfo::Process::start_time)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn recorder() -> (Installs, Arc<Mutex<Vec<InstallProgress>>>) {
        let sent = Arc::new(Mutex::new(Vec::new()));
        let log = sent.clone();
        (Installs::with_emitter(move |p| lock(&log).push(p.clone())), sent)
    }

    fn progress(completed_id: i64) -> InstallProgress {
        new_progress(completed_id, "Game".into(), r"D:\Games\Game".into(), InstallEngine::Wizard, Some(4242), true, 1_000)
    }

    #[test]
    fn a_full_folder_is_walked_less_often() {
        assert_eq!(walk_every(0), INSTALL_TICK, "a small folder: every tick");
        assert_eq!(walk_every(4_999), INSTALL_TICK);
        assert_eq!(walk_every(20_000), Duration::from_secs(6));
        assert_eq!(walk_every(40_000), WALK_SLOWEST);
        assert_eq!(walk_every(u64::MAX), WALK_SLOWEST, "never slower than 10 s");
    }

    #[test]
    fn one_process_is_found_without_the_whole_table() {
        // Read only: this test's own process.
        let mut scanner = HelperScan::new();
        let me = std::process::id();
        let alone = scanner.start_time(me);
        assert!(alone.is_some());
        assert_eq!(HelperScan::new().scan(Some(me)).installer, alone, "the same start time as a full look");
    }

    #[test]
    fn a_direct_setup_starts_below_normal_only_when_balanced() {
        assert_eq!(creation_flags(StartPriority::BelowNormal), 0x4000);
        assert_eq!(creation_flags(StartPriority::Normal), 0, "full power: as before");
    }

    #[test]
    fn one_run_at_a_time_and_the_slot_frees_itself() -> AppResult<()> {
        let (installs, _) = recorder();
        let first = installs.claim()?;
        assert!(matches!(installs.claim(), Err(AppError::Conflict(_))), "a second install waits");
        drop(first);
        let second = installs.claim()?;
        assert_eq!(second.run, 2, "runs are numbered");
        // A start that fails before `begin` drops its slot on the error path.
        drop(second);
        assert!(installs.claim().is_ok());
        Ok(())
    }

    #[test]
    fn dismissing_frees_the_slot_without_ending_anything() -> AppResult<()> {
        let (installs, sent) = recorder();
        let slot = installs.claim()?;
        let run = slot.run;
        installs.publish_start(&slot, progress(7));
        assert!(installs.is_running_for(7));
        assert!(matches!(installs.dismiss(8), Err(AppError::NotFound(_))), "another record");

        let dismissed = installs.dismiss(7)?;
        assert_eq!(dismissed.phase, InstallPhase::Uncertain);
        assert!(dismissed.dismissed && dismissed.pid.is_none());
        assert!(!installs.is_running_for(7));
        assert!(matches!(installs.dismiss(7), Err(AppError::NotFound(_))), "only a running run");

        // A new run may start while the old monitor still holds its slot…
        let next = installs.claim()?;
        // …and the old slot going away does not free the new run's.
        drop(slot);
        assert!(matches!(installs.claim(), Err(AppError::Conflict(_))));
        // The old run's late updates change nothing.
        assert!(!installs.update(run, |p| p.phase = InstallPhase::Completed));
        assert_eq!(installs.status().map(|p| p.phase), Some(InstallPhase::Uncertain));
        drop(next);
        assert_eq!(lock(&sent).len(), 2, "start + dismissal");
        Ok(())
    }

    #[test]
    fn snapshots_are_numbered_in_the_order_they_leave() -> AppResult<()> {
        let (installs, sent) = recorder();
        let slot = installs.claim()?;
        let first = installs.publish_start(&slot, progress(1));
        assert_eq!((first.run_id, first.seq), (1, 1));
        assert!(installs.update(slot.run, |p| p.written_bytes = 10));
        assert!(installs.update(slot.run, |p| p.phase = InstallPhase::Cancelled));
        assert!(!installs.update(slot.run, |p| p.written_bytes = 99), "an ended run stays ended");
        let seqs: Vec<(u64, u64, InstallPhase)> = lock(&sent).iter().map(|p| (p.run_id, p.seq, p.phase)).collect();
        assert_eq!(seqs, [(1, 1, InstallPhase::Running), (1, 2, InstallPhase::Running), (1, 3, InstallPhase::Cancelled)]);
        assert_eq!(installs.finished_target(1), None, "a cancelled run installed nothing");
        drop(slot);

        let slot = installs.claim()?;
        let next = installs.publish_start(&slot, progress(1));
        assert_eq!((next.run_id, next.seq), (2, 4), "seq never repeats across runs");
        assert!(installs.update(slot.run, |p| p.phase = InstallPhase::Completed));
        assert_eq!(installs.finished_target(1), Some(PathBuf::from(r"D:\Games\Game")));
        installs.forget(2);
        assert!(installs.status().is_some(), "another record's run stays");
        installs.forget(1);
        assert!(installs.status().is_some(), "the library has not answered");
        assert!(installs.answered(slot.run, InstallLibraryOutcome::Already, Some("g".into())));
        installs.forget(1);
        assert!(installs.status().is_none());
        Ok(())
    }

    #[test]
    fn a_vanished_or_replaced_process_ends_the_run_after_two_ticks() {
        let mut alive = Liveness::default();
        assert!(!alive.observe(Some(500)), "first sighting fixes the start time");
        assert!(!alive.observe(Some(500)));
        assert!(!alive.observe(None), "one miss is tolerated");
        assert!(!alive.observe(Some(500)), "seen again: the count starts over");
        assert!(!alive.observe(None));
        assert!(alive.observe(None), "two misses in a row");

        let mut reused = Liveness::default();
        assert!(!reused.observe(Some(500)));
        assert!(!reused.observe(Some(900)), "same pid, another process");
        assert!(reused.observe(Some(900)));

        let mut never = Liveness::default();
        assert!(!never.observe(None));
        assert!(never.observe(None), "never seen at all");
    }

    fn meta(fresh_target: bool) -> RunMeta {
        RunMeta { completed_id: 3, name: "Game".into(), target: r"D:\Games\Game".into(), started_at: 5, fresh_target }
    }

    const HELLO: &str = r#"{"v":1,"seq":1,"t":0,"kind":"hello","pid":77,"engine":"x"}"#;
    const HALF: &str = r#"{"v":1,"seq":2,"t":10,"kind":"progress","phaseId":"installing","stepIndex":2,"stepTotal":4,"stepKind":"extract","stepFile":"fg-02.bin","outDone":50,"outTotal":100}"#;
    const CANCELLED: &str = r#"{"v":1,"seq":3,"t":20,"kind":"done","ok":false,"cancelled":true,"exitCode":4}"#;

    #[test]
    fn a_run_that_ended_unseen_is_read_back_with_its_result() {
        let events = format!("{HELLO}\n{HALF}\n{CANCELLED}\n");
        assert_eq!(restored_pid(events.as_bytes()), Some(77));
        let (shown, fresh) = restored_progress(&meta(true), events.as_bytes(), false);
        assert!(fresh);
        assert_eq!((shown.phase, shown.percent, shown.exit_code), (InstallPhase::Cancelled, Some(53.0), Some(4)));
        assert_eq!(shown.engine, InstallEngine::Arc);
        assert!(shown.partial_cleanable && shown.report.is_some());

        // Cut off without its `done` (the last line not even whole): failed.
        let cut = format!("{HELLO}\n{HALF}\n{{\"v\":1,\"seq\":3");
        let (shown, _) = restored_progress(&meta(true), cut.as_bytes(), false);
        assert_eq!((shown.phase, shown.report.is_none()), (InstallPhase::Failed, true));
        assert!(shown.partial_cleanable);
        // Its process may still be writing, or the folder was not new: no clean-up.
        assert!(!restored_progress(&meta(true), cut.as_bytes(), true).0.partial_cleanable);
        assert!(!restored_progress(&meta(false), events.as_bytes(), false).0.partial_cleanable);
        assert_eq!(restored_pid(b""), None);
    }

    #[test]
    fn a_restored_run_is_shown_once_and_cleaned_only_from_its_record() -> AppResult<()> {
        let (installs, sent) = recorder();
        let root = crate::core::test_support::scratch("restore-runs")?;
        let events = format!("{HELLO}\n{CANCELLED}\n");
        let (shown, fresh) = restored_progress(&meta(true), events.as_bytes(), false);
        installs.restore(shown.clone(), RunDir::create(&root, 5)?, fresh);
        let restored = installs.status().ok_or_else(|| AppError::NotFound("run".into()))?;
        assert!(restored.interrupted && restored.run_id == 1 && restored.phase == InstallPhase::Cancelled);
        assert!(matches!(installs.partial_target(4), Err(AppError::NotFound(_))), "another record");
        let (run, target, fresh) = installs.partial_target(3)?;
        assert_eq!((run, target, fresh), (1, PathBuf::from(r"D:\Games\Game"), true));
        let kept = installs.kept_entries(run);
        assert!(kept.places.is_empty() && kept.ended_at.is_none(), "how it started is not known any more");
        installs.partly_removed(run);
        assert!(installs.kept_entries(run).ended_at.is_none(), "a clean-up does not make up for it");
        let ended = SystemTime::now() - Duration::from_secs(60);
        if let Some(info) = lock(&installs.inner.engine_run).as_mut() {
            info.kept.ended_at = Some(ended);
        }
        installs.partly_removed(run + 1);
        assert_eq!(installs.kept_entries(run).ended_at, Some(ended), "another run's");
        installs.partly_removed(run);
        assert!(installs.kept_entries(run).ended_at > Some(ended), "what our own clean-up changed is nothing new");
        assert!(installs.partial_removed(run).is_some_and(|p| !p.partial_cleanable));
        assert!(installs.partial_target(3).is_err(), "cleaned once");

        // A restore never replaces a run on screen.
        installs.restore(shown, RunDir::create(&root, 6)?, true);
        assert_eq!(installs.status().map(|p| p.run_id), Some(1));
        assert_eq!(lock(&sent).len(), 2, "restore + clean");
        std::fs::remove_dir_all(root)?;
        Ok(())
    }

    #[test]
    fn the_engine_is_cancelled_and_a_wizard_dismissed_never_the_other_way() -> AppResult<()> {
        let (installs, _) = recorder();
        let slot = installs.claim()?;
        let mut engine = progress(7);
        engine.engine = InstallEngine::Arc;
        installs.publish_start(&slot, engine);
        assert!(matches!(installs.dismiss(7), Err(AppError::Conflict(_))), "the engine stops through its cancel file");
        assert!(matches!(installs.cancel(7), Err(AppError::NotFound(_))), "no run folder: nothing to signal");
        drop(slot);

        let (installs, _) = recorder();
        let slot = installs.claim()?;
        installs.publish_start(&slot, progress(8));
        assert!(matches!(installs.cancel(8), Err(AppError::Conflict(_))), "a wizard is cancelled in its own window");
        assert!(matches!(installs.cancel(9), Err(AppError::NotFound(_))));
        assert!(installs.dismiss(8).is_ok());
        Ok(())
    }

    #[test]
    fn only_a_completed_run_takes_one_answer_and_no_answer_starts_it_again() -> AppResult<()> {
        let game = || Some("g1".to_owned());
        let ended = |installs: &Installs, phase: InstallPhase| {
            if let Some(run) = lock(&installs.inner.current).as_mut() {
                run.phase = phase;
            }
        };
        for phase in [InstallPhase::Running, InstallPhase::Cancelled, InstallPhase::Failed, InstallPhase::Uncertain] {
            let (installs, sent) = recorder();
            let slot = installs.claim()?;
            let shown = installs.publish_start(&slot, progress(7));
            ended(&installs, phase);
            let before = lock(&sent).len();
            assert!(!installs.answered(shown.run_id, InstallLibraryOutcome::Added, game()), "{phase:?}");
            let now = installs.status().ok_or_else(|| AppError::NotFound("run".into()))?;
            assert!(now.phase == phase && now.library.is_none() && now.game_id.is_none());
            assert_eq!(lock(&sent).len(), before, "nothing is sent");
        }

        let (installs, _) = recorder();
        let slot = installs.claim()?;
        let run = installs.publish_start(&slot, progress(7)).run_id;
        ended(&installs, InstallPhase::Completed);
        assert!(!installs.answered(run + 1, InstallLibraryOutcome::Added, game()), "another run");
        assert!(installs.answered(run, InstallLibraryOutcome::Added, game()));
        assert!(!installs.answered(run, InstallLibraryOutcome::Pick, None), "answered once");
        assert!(!installs.setup_fate(run, SetupFate::Deleted, Some(1)), "nobody wanted the files gone");
        let now = installs.status().ok_or_else(|| AppError::NotFound("run".into()))?;
        assert!(now.phase == InstallPhase::Completed && now.library == Some(InstallLibraryOutcome::Added) && now.game_id == game());
        Ok(())
    }

    #[test]
    fn the_fate_of_the_setup_files_is_told_only_for_the_run_that_asked() -> AppResult<()> {
        let (installs, sent) = recorder();
        let slot = installs.claim()?;
        let run = slot.run;
        installs.publish_start(&slot, InstallProgress { setup_fate: Some(SetupFate::Waiting), ..progress(1) });
        assert!(!installs.setup_fate(run, SetupFate::Checking, None), "it still runs");
        assert!(installs.update(run, |p| p.phase = InstallPhase::Completed));
        drop(slot);
        assert!(installs.claim().is_err() && installs.is_claimed(), "its setup files are not seen to yet");
        assert!(installs.setup_fate(run, SetupFate::Checking, None));
        installs.forget(1);
        assert!(installs.claim().is_err() && installs.status().is_some());
        assert!(installs.setup_fate(run, SetupFate::Deleted, Some(64)));
        assert!(!installs.is_claimed() && installs.claim().is_ok());
        assert!(!installs.setup_fate(run + 1, SetupFate::Failed, None), "another run");
        let last = lock(&sent).last().cloned();
        assert_eq!(last.map(|p| (p.setup_fate, p.setup_freed)), Some((Some(SetupFate::Deleted), Some(64))));
        installs.downloaded_again(2);
        assert!(installs.status().is_some(), "another download");
        installs.downloaded_again(1);
        assert!(installs.status().is_none(), "new files: its result is over");
        Ok(())
    }
}
