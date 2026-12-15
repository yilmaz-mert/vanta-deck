//! The repack installer run on screen: one at a time, followed until it
//! closes, and never able to stay "running" for good.
//!
//! # Interface
//! - [`Installs::claim`] takes the single install slot. The [`InstallSlot`]
//!   numbers the run and frees the slot when dropped, whichever way the start
//!   or the run ends (error, close, dismissal).
//! - [`Installs::begin`] publishes the started run and follows it on a task of
//!   its own: every [`INSTALL_TICK`] the folder size, the helper processes and
//!   whether the installer process (pid + start time) is still there. The run
//!   ends on the installer's exit code ([`RunningSetup::wait`]) **or** when
//!   its process is gone for [`MISSES_TO_END`] ticks (the code is then given
//!   [`LATE_EXIT_GRACE`] to arrive), then it is classified by
//!   `installer::classify`.
//! - [`Installs::dismiss`] ("Takibi bırak"): the user stops following a run.
//!   Nothing is ended or hidden; the run becomes `uncertain` and the slot is
//!   free again.
//! - [`Installs::status`], [`Installs::is_running_for`],
//!   [`Installs::finished_target`], [`Installs::forget`]: what the service
//!   needs to know about the run on screen.
//! - [`start_setup`]: starts `setup.exe` as the user, through UAC when its
//!   manifest demands it.
//!
//! Every snapshot (`vanta://install-progress`) carries `(run_id, seq)`; it is
//! sent while the state lock is held, so snapshots leave in order and a stale
//! one can be told apart by the webview.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use tauri::{AppHandle, Emitter};

use super::installer::{self, Helper};
use super::model::{ComponentAudit, InstallPhase, InstallProgress};
use crate::core::elevate;
use crate::core::error::{AppError, AppResult};

/// A running repack installer (`InstallProgress`), about every 2 s.
pub const INSTALL_EVENT: &str = "vanta://install-progress";
/// How often a running installer's folder and processes are looked at.
const INSTALL_TICK: Duration = Duration::from_secs(2);
/// Ticks in a row the installer's process may be missing before the run ends
/// without its exit code.
const MISSES_TO_END: u8 = 2;
/// Once the process is gone, how long the waiter still gets to report its code.
const LATE_EXIT_GRACE: Duration = Duration::from_secs(3);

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
    pub fn new(app: AppHandle) -> Self {
        Self::with_emitter(move |progress| {
            if let Err(err) = app.emit(INSTALL_EVENT, progress) {
                tracing::warn!(error = %err, "could not emit install-progress");
            }
        })
    }

    fn with_emitter(emit: impl Fn(&InstallProgress) + Send + Sync + 'static) -> Self {
        Self {
            inner: Arc::new(Shared {
                emit: Box::new(emit),
                busy: Mutex::new(None),
                next_run: AtomicU64::new(0),
                next_seq: AtomicU64::new(0),
                current: Mutex::new(None),
            }),
        }
    }

    /// Takes the install slot for a new run, or refuses while another holds it.
    pub fn claim(&self) -> AppResult<InstallSlot> {
        let mut busy = lock(&self.inner.busy);
        if busy.is_some() {
            return Err(AppError::Conflict("Başka bir kurulum sürüyor".into()));
        }
        let run = self.inner.next_run.fetch_add(1, Ordering::SeqCst) + 1;
        *busy = Some(run);
        Ok(InstallSlot { inner: self.inner.clone(), run })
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
    pub fn forget(&self, id: i64) {
        let mut current = lock(&self.inner.current);
        if current.as_ref().is_some_and(|p| p.completed_id == id && p.phase != InstallPhase::Running) {
            *current = None;
        }
    }

    /// Publishes a started run (`progress` with its run number) and follows
    /// it until it ends; returns the first snapshot.
    pub fn begin(&self, slot: InstallSlot, progress: InstallProgress, running: RunningSetup, started_at: i64) -> InstallProgress {
        let first = self.publish_start(&slot, progress);
        self.spawn_monitor(slot, running, PathBuf::from(&first.target), started_at);
        first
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
            let exit = loop {
                let gone = tokio::select! {
                    exit = &mut closed => break joined(exit),
                    () = tokio::time::sleep(INSTALL_TICK) => {
                        if !installs.is_live(run) {
                            // Dismissed: the slot is free already; nothing more to report.
                            return;
                        }
                        let folder = target.clone();
                        let looked = tokio::task::spawn_blocking(move || {
                            let seen = scanner.scan(pid);
                            (scanner, seen, installer::dir_size(&folder))
                        })
                        .await;
                        match looked {
                            Ok((back, seen, written)) => {
                                scanner = back;
                                installs.update(run, |p| {
                                    p.written_bytes = written;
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
                    .then(|| installer::inno_record(&folder))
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
pub fn start_setup(setup: &Path, dir: &Path, args: &str) -> AppResult<RunningSetup> {
    use std::os::windows::process::CommandExt;
    let spawned = std::process::Command::new(setup)
        .raw_arg(args)
        .current_dir(dir)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn();
    match spawned {
        Ok(child) => Ok(RunningSetup::Direct(child)),
        Err(err) if elevate::needs_elevation(&err) => Ok(RunningSetup::Elevated(elevate::spawn_elevated_waiting(setup, dir, args)?)),
        Err(err) => Err(err.into()),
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
        InstallProgress {
            run_id: 0,
            seq: 0,
            dismissed: false,
            completed_id,
            name: "Game".into(),
            target: r"D:\Games\Game".into(),
            phase: InstallPhase::Running,
            written_bytes: 0,
            pid: Some(4242),
            elevated: true,
            started_at: 1_000,
            exit_code: None,
            redist_running: false,
            file_check_open: false,
            components: None,
            has_installed_manifest: false,
        }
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
}
