//! Decides when a launched game has really exited.
//!
//! # Interface
//! - [`Tracker::try_reserve`] → launch → [`Tracker::begin`] (or
//!   [`Tracker::release`] on failure): at most one session per game, even
//!   under double clicks.
//! - [`Tracker::poll`] takes one process snapshot and the current time and
//!   returns the sessions that just ended. It is pure over its inputs; the
//!   caller owns the clock, the snapshot source and the side effects.
//! - A game counts as alive while any of these runs: the launched process,
//!   any descendant of it, or any process whose exe lives under the game's
//!   install folder (catches launcher → game handoffs). Too-broad folders
//!   (drive roots, `Program Files`…) only use the first two.
//! - Absence is tolerated for a grace period — long right after launch
//!   (launchers hand off slowly), short afterwards — and the session ends at
//!   the last moment the game was seen alive.

use std::collections::{HashMap, HashSet};
use std::sync::{Mutex, MutexGuard, PoisonError};

use super::model::GameStatus;

/// Poll interval for the process snapshot.
pub const POLL_INTERVAL: std::time::Duration = std::time::Duration::from_secs(2);
/// For this long after launch, absence is judged with [`STARTUP_GRACE_SECS`].
const STARTUP_WINDOW_SECS: i64 = 60;
/// Absence tolerated while a launcher may still be handing off.
const STARTUP_GRACE_SECS: i64 = 45;
/// Absence tolerated once the game has settled (restarts, splash → game).
const EXIT_GRACE_SECS: i64 = 8;

/// Folder names too generic to claim every process inside them.
const SHARED_FOLDERS: &[&str] = &[
    "program files",
    "program files (x86)",
    "programdata",
    "windows",
    "system32",
    "users",
    "desktop",
    "downloads",
    "documents",
    "appdata",
    "local",
    "roaming",
    "steamapps",
    "common",
    "games",
];

/// Lower-case, backslash-separated, no `\\?\` prefix, no trailing slash.
pub fn normalize_path(path: &str) -> String {
    let path = path.strip_prefix(r"\\?\").unwrap_or(path);
    let mut out: String = path.chars().map(|c| if c == '/' { '\\' } else { c }).collect::<String>().to_lowercase();
    while out.ends_with('\\') {
        out.pop();
    }
    out
}

/// `true` when normalized `path` is strictly inside normalized `dir`.
pub fn is_under(path: &str, dir: &str) -> bool {
    !dir.is_empty() && path.starts_with(dir) && path.as_bytes().get(dir.len()) == Some(&b'\\')
}

/// The install folder to match processes against, or `None` when it is a
/// drive root or a shared system folder that would match unrelated apps.
fn claimable_dir(install_dir: &str) -> Option<String> {
    let dir = normalize_path(install_dir);
    let mut parts = dir.split('\\').filter(|p| !p.is_empty());
    let _drive = parts.next()?;
    let last = parts.next_back()?;
    (!SHARED_FOLDERS.contains(&last)).then_some(dir)
}

/// One running process, as the tracker needs it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProcessInfo {
    pub pid: u32,
    pub parent: Option<u32>,
    /// Normalized exe path when readable (protected processes hide it).
    pub exe: Option<String>,
}

/// Which processes belong to one launched game.
#[derive(Debug)]
struct ProcessFamily {
    members: HashSet<u32>,
    exe_path: String,
    install_dir: Option<String>,
}

impl ProcessFamily {
    fn new(root_pid: u32, exe_path: &str, install_dir: &str) -> Self {
        Self {
            members: HashSet::from([root_pid]),
            exe_path: normalize_path(exe_path),
            install_dir: claimable_dir(install_dir),
        }
    }

    /// Refreshes membership from `procs` and reports whether anything of the
    /// game is still running.
    fn is_alive(&mut self, procs: &[ProcessInfo]) -> bool {
        let present: HashSet<u32> = procs.iter().map(|p| p.pid).collect();
        // Dead pids leave the family before Windows can reuse them.
        self.members.retain(|pid| present.contains(pid));
        // Adopt descendants until nothing new joins.
        loop {
            let joined: Vec<u32> = procs
                .iter()
                .filter(|p| !self.members.contains(&p.pid))
                .filter(|p| p.parent.is_some_and(|parent| self.members.contains(&parent)))
                .map(|p| p.pid)
                .collect();
            if joined.is_empty() {
                break;
            }
            self.members.extend(joined);
        }
        if !self.members.is_empty() {
            return true;
        }
        procs.iter().filter_map(|p| p.exe.as_deref()).any(|exe| {
            exe == self.exe_path || self.install_dir.as_deref().is_some_and(|dir| is_under(exe, dir))
        })
    }
}

/// When a session ends, from a stream of alive/not-alive observations.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SessionClock {
    started_at: i64,
    last_alive_at: i64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verdict {
    Running,
    Ended { ended_at: i64, duration_secs: u64 },
}

impl SessionClock {
    pub fn new(started_at: i64) -> Self {
        Self { started_at, last_alive_at: started_at }
    }

    pub fn observe(&mut self, alive: bool, now: i64) -> Verdict {
        if alive {
            self.last_alive_at = self.last_alive_at.max(now);
            return Verdict::Running;
        }
        let in_startup = self.last_alive_at - self.started_at < STARTUP_WINDOW_SECS;
        let grace = if in_startup { STARTUP_GRACE_SECS } else { EXIT_GRACE_SECS };
        if now - self.last_alive_at < grace {
            return Verdict::Running;
        }
        let duration = u64::try_from(self.last_alive_at - self.started_at).unwrap_or(0);
        Verdict::Ended { ended_at: self.last_alive_at, duration_secs: duration }
    }
}

/// A launched game being watched.
#[derive(Debug)]
struct Session {
    title: String,
    session_id: i64,
    clock: SessionClock,
    family: ProcessFamily,
}

/// What [`Tracker::begin`] needs about the launch.
pub struct Launch<'a> {
    pub game_id: &'a str,
    pub title: &'a str,
    pub exe_path: &'a str,
    pub install_dir: &'a str,
    pub pid: u32,
    pub session_id: i64,
    pub started_at: i64,
}

/// A session [`Tracker::poll`] found finished.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FinishedSession {
    pub game_id: String,
    pub title: String,
    pub session_id: i64,
    pub ended_at: i64,
    pub duration_secs: u64,
}

#[derive(Debug, Default)]
struct State {
    launching: HashSet<String>,
    sessions: HashMap<String, Session>,
}

#[derive(Debug, Default)]
pub struct Tracker {
    state: Mutex<State>,
}

impl Tracker {
    fn lock(&self) -> MutexGuard<'_, State> {
        // State is plain data updated in single statements; a poisoned lock
        // still holds a consistent map.
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Claims the right to launch `game_id`; `false` if it is already
    /// running or being launched.
    pub fn try_reserve(&self, game_id: &str) -> bool {
        let mut state = self.lock();
        if state.sessions.contains_key(game_id) {
            return false;
        }
        state.launching.insert(game_id.to_owned())
    }

    /// Gives a reservation back after a failed launch.
    pub fn release(&self, game_id: &str) {
        self.lock().launching.remove(game_id);
    }

    pub fn begin(&self, launch: &Launch<'_>) {
        let mut state = self.lock();
        state.launching.remove(launch.game_id);
        state.sessions.insert(
            launch.game_id.to_owned(),
            Session {
                title: launch.title.to_owned(),
                session_id: launch.session_id,
                clock: SessionClock::new(launch.started_at),
                family: ProcessFamily::new(launch.pid, launch.exe_path, launch.install_dir),
            },
        );
    }

    pub fn is_idle(&self) -> bool {
        self.lock().sessions.is_empty()
    }

    /// `true` while `game_id` is running or being launched.
    pub fn is_busy(&self, game_id: &str) -> bool {
        let state = self.lock();
        state.sessions.contains_key(game_id) || state.launching.contains(game_id)
    }

    /// `(session_id, last seen alive)` of every running session, for the
    /// heartbeat that lets a session survive an app quit or crash.
    pub fn heartbeats(&self) -> Vec<(i64, i64)> {
        self.lock().sessions.values().map(|s| (s.session_id, s.clock.last_alive_at)).collect()
    }

    pub fn running(&self) -> Vec<GameStatus> {
        self.lock()
            .sessions
            .iter()
            .map(|(id, s)| GameStatus { game_id: id.clone(), running: true, started_at: Some(s.clock.started_at) })
            .collect()
    }

    /// Feeds one snapshot to every session; removes and returns those that ended.
    pub fn poll(&self, procs: &[ProcessInfo], now: i64) -> Vec<FinishedSession> {
        let mut state = self.lock();
        let mut finished = Vec::new();
        state.sessions.retain(|game_id, session| {
            let alive = session.family.is_alive(procs);
            match session.clock.observe(alive, now) {
                Verdict::Running => true,
                Verdict::Ended { ended_at, duration_secs } => {
                    finished.push(FinishedSession {
                        game_id: game_id.clone(),
                        title: session.title.clone(),
                        session_id: session.session_id,
                        ended_at,
                        duration_secs,
                    });
                    false
                }
            }
        });
        finished
    }
}

/// Reads the current process table. Blocking: call from `spawn_blocking`.
pub fn snapshot(system: &mut sysinfo::System) -> Vec<ProcessInfo> {
    use sysinfo::{ProcessRefreshKind, ProcessesToUpdate, UpdateKind};
    system.refresh_processes_specifics(
        ProcessesToUpdate::All,
        true,
        ProcessRefreshKind::nothing().with_exe(UpdateKind::OnlyIfNotSet),
    );
    system
        .processes()
        .iter()
        .map(|(pid, p)| ProcessInfo {
            pid: pid.as_u32(),
            parent: p.parent().map(sysinfo::Pid::as_u32),
            exe: p.exe().map(|e| normalize_path(&e.to_string_lossy())),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn proc(pid: u32, parent: Option<u32>, exe: Option<&str>) -> ProcessInfo {
        ProcessInfo { pid, parent, exe: exe.map(normalize_path) }
    }

    #[test]
    fn paths_normalize_case_slashes_and_prefixes() {
        assert_eq!(normalize_path(r"\\?\C:/Games/Hades/"), r"c:\games\hades");
        assert_eq!(normalize_path(r"D:\"), "d:");
    }

    #[test]
    fn is_under_respects_folder_boundaries() {
        let dir = normalize_path(r"C:\Games\Hades");
        assert!(is_under(&normalize_path(r"C:\Games\Hades\x64\Hades.exe"), &dir));
        assert!(!is_under(&normalize_path(r"C:\Games\Hades II\Hades2.exe"), &dir));
        assert!(!is_under(&dir, &dir));
        assert!(!is_under(r"c:\anything", ""));
    }

    #[test]
    fn drive_roots_and_shared_folders_are_not_claimable() {
        assert_eq!(claimable_dir(r"C:\"), None);
        assert_eq!(claimable_dir(r"C:\Program Files"), None);
        assert_eq!(claimable_dir(r"D:\SteamLibrary\steamapps\common"), None);
        assert_eq!(claimable_dir(r"D:\Hades").as_deref(), Some(r"d:\hades"));
    }

    #[test]
    fn clock_keeps_running_while_alive() {
        let mut clock = SessionClock::new(1_000);
        assert_eq!(clock.observe(true, 1_002), Verdict::Running);
        assert_eq!(clock.observe(true, 1_500), Verdict::Running);
    }

    #[test]
    fn clock_tolerates_a_slow_launcher_handoff() {
        let mut clock = SessionClock::new(0);
        assert_eq!(clock.observe(false, 2), Verdict::Running);
        assert_eq!(clock.observe(false, 40), Verdict::Running);
        assert_eq!(clock.observe(true, 42), Verdict::Running);
        assert_eq!(clock.observe(true, 600), Verdict::Running);
        assert_eq!(clock.observe(false, 606), Verdict::Running);
        assert_eq!(clock.observe(false, 608), Verdict::Ended { ended_at: 600, duration_secs: 600 });
    }

    #[test]
    fn clock_ends_a_launch_that_never_showed_up() {
        let mut clock = SessionClock::new(100);
        assert_eq!(clock.observe(false, 144), Verdict::Running);
        assert_eq!(clock.observe(false, 145), Verdict::Ended { ended_at: 100, duration_secs: 0 });
    }

    #[test]
    fn clock_ignores_time_going_backwards() {
        let mut clock = SessionClock::new(100);
        clock.observe(true, 500);
        clock.observe(true, 300);
        assert_eq!(clock.observe(false, 520), Verdict::Ended { ended_at: 500, duration_secs: 400 });
    }

    #[test]
    fn family_follows_children_after_the_launcher_exits() {
        let mut family = ProcessFamily::new(10, r"C:\Other\launcher.exe", r"C:\Other");
        // launcher (10) spawns the game (11) which spawns a helper (12)
        let procs = [proc(10, Some(1), None), proc(11, Some(10), None), proc(12, Some(11), None)];
        assert!(family.is_alive(&procs));
        // launcher exits; the game keeps the family alive
        assert!(family.is_alive(&[proc(11, Some(10), None), proc(12, Some(11), None)]));
        assert!(!family.is_alive(&[proc(99, Some(1), Some(r"C:\Elsewhere\x.exe"))]));
    }

    #[test]
    fn family_claims_processes_started_elsewhere_from_the_install_dir() {
        let mut family = ProcessFamily::new(10, r"D:\Games\Hades\Launcher.exe", r"D:\Games\Hades");
        // the launcher hands off to a client (not ours) that starts the game
        let procs = [proc(50, Some(1), Some(r"C:\Steam\steam.exe")), proc(51, Some(50), Some(r"D:\Games\Hades\x64\Hades.exe"))];
        assert!(family.is_alive(&procs));
        assert!(!family.is_alive(&[proc(50, Some(1), Some(r"C:\Steam\steam.exe"))]));
    }

    #[test]
    fn broad_install_dir_only_matches_the_exact_exe() {
        let mut family = ProcessFamily::new(10, r"C:\Program Files\Game.exe", r"C:\Program Files");
        assert!(!family.is_alive(&[proc(20, Some(1), Some(r"C:\Program Files\Other\app.exe"))]));
        assert!(family.is_alive(&[proc(21, Some(1), Some(r"C:\Program Files\Game.exe"))]));
    }

    #[test]
    fn a_reused_dead_pid_is_not_mistaken_for_the_game() {
        let mut family = ProcessFamily::new(10, r"C:\G\Game\g.exe", r"C:\G\Game");
        assert!(!family.is_alive(&[]));
        // pid 10 comes back as an unrelated process
        assert!(!family.is_alive(&[proc(10, Some(1), Some(r"C:\Windows\notepad.exe"))]));
    }

    fn launch_of(game_id: &str) -> Launch<'_> {
        Launch {
            game_id,
            title: "Hades",
            exe_path: r"D:\Games\Hades\Hades.exe",
            install_dir: r"D:\Games\Hades",
            pid: 10,
            session_id: 7,
            started_at: 1_000,
        }
    }

    #[test]
    fn reservations_prevent_double_launches() {
        let tracker = Tracker::default();
        assert!(tracker.try_reserve("g"));
        assert!(!tracker.try_reserve("g"));
        tracker.release("g");
        assert!(tracker.try_reserve("g"));
        tracker.begin(&launch_of("g"));
        assert!(!tracker.try_reserve("g"));
        assert!(tracker.is_busy("g"));
        assert_eq!(tracker.running().len(), 1);
    }

    #[test]
    fn heartbeats_report_the_last_time_each_game_was_seen() {
        let tracker = Tracker::default();
        tracker.begin(&launch_of("g"));
        tracker.poll(&[proc(10, Some(1), None)], 1_090);
        assert_eq!(tracker.heartbeats(), [(7, 1_090)]);
    }

    #[test]
    fn poll_reports_each_finished_session_once() {
        let tracker = Tracker::default();
        tracker.begin(&launch_of("g"));
        let game = [proc(10, Some(1), Some(r"D:\Games\Hades\Hades.exe"))];
        assert!(tracker.poll(&game, 1_100).is_empty());
        assert!(tracker.poll(&[], 1_104).is_empty());
        let done = tracker.poll(&[], 1_110);
        assert_eq!(
            done,
            [FinishedSession {
                game_id: "g".into(),
                title: "Hades".into(),
                session_id: 7,
                ended_at: 1_100,
                duration_secs: 100
            }]
        );
        assert!(tracker.is_idle());
        assert!(tracker.poll(&[], 1_200).is_empty());
    }
}
