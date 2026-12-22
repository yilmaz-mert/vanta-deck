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
//! - Such a game is kept alive only by its own exe and the processes inside
//!   its folder: a helper it leaves running elsewhere cannot hold the
//!   session open.
//! - Store clients, shells, crash reporters, redistributable installers and
//!   browsers are never the game, whoever started them.
//! - A process is identified by pid *and* start time: Windows may hand a dead
//!   game's pid to an unrelated program.
//! - A process whose path cannot be read (an elevated game seen from our
//!   standard-user process) is the game when its file name is the game's
//!   exe name — only if that name is distinctive (not `game.exe`,
//!   `launcher.exe`, a helper…); see [`GameFingerprint`].
//! - A game found running without us ([`Start::Found`], the passive watcher)
//!   counts from its own start and is kept alive only by its own processes.
//! - A game started through Steam has no process of ours: it has
//!   [`STEAM_WAIT_SECS`] to appear, its time counts from then, and a session
//!   it never appeared in is discarded.
//! - Absence is tolerated for a grace period — long right after launch
//!   (launchers hand off slowly), short afterwards — and the session ends at
//!   the last moment the game was seen alive.
//! - Time in which nobody looked ([`LONGEST_GAP_SECS`]: the PC slept) and a
//!   changed clock are not played time.

use std::collections::{HashMap, HashSet};
use std::sync::{Mutex, MutexGuard, PoisonError};

use super::model::GameStatus;

/// Poll interval for the process snapshot.
pub const POLL_INTERVAL: std::time::Duration = std::time::Duration::from_secs(2);
/// Until the game has been *seen alive* for this long, absence is judged with
/// [`STARTUP_GRACE_SECS`]. Short on purpose: once a game has really run for a
/// few polls, closing it must end the session in [`EXIT_GRACE_SECS`], not in
/// the launcher-handoff time.
const STARTUP_WINDOW_SECS: u64 = 10;
/// Absence tolerated while a launcher may still be handing off.
const STARTUP_GRACE_SECS: u64 = 45;
/// Absence tolerated once the game has settled (restarts, splash → game).
const EXIT_GRACE_SECS: u64 = 8;

/// Two looks that saw the game further apart than this: the PC slept (or its
/// clock was set forward) in between. Well above [`POLL_INTERVAL`].
const LONGEST_GAP_SECS: i64 = 60;

/// How long Steam gets to start a game before the launch is given up.
const STEAM_WAIT_SECS: u64 = 45;

/// Processes that outlive or merely surround a game. One of them counting as
/// the game keeps its session open forever. Not a launcher that hands the game
/// over (Paradox): its session would end while the user is still in it.
const NEVER_THE_GAME: &[&str] = &[
    "steam.exe",
    "steamwebhelper.exe",
    "steamservice.exe",
    "gameoverlayui.exe",
    "epicgameslauncher.exe",
    "epicwebhelper.exe",
    "riotclientservices.exe",
    "riotclientux.exe",
    "riotclientcrashhandler.exe",
    "upc.exe",
    "ubisoftconnect.exe",
    "ubisoftgamelauncher.exe",
    "uplaywebcore.exe",
    "eadesktop.exe",
    "ealauncher.exe",
    "eabackgroundservice.exe",
    "origin.exe",
    "galaxyclient.exe",
    "battle.net.exe",
    "rockstarservice.exe",
    "socialclubhelper.exe",
    "discord.exe",
    "werfault.exe",
    "conhost.exe",
    "cmd.exe",
    "explorer.exe",
    "crashpad_handler.exe",
    "unitycrashhandler32.exe",
    "unitycrashhandler64.exe",
    "unrealcefsubprocess.exe",
    "crashreportclient.exe",
    "steamerrorreporter.exe",
    "steamerrorreporter64.exe",
    "bssndrpt.exe",
    "bssndrpt64.exe",
    "dxsetup.exe",
    "chrome.exe",
    "msedge.exe",
    "firefox.exe",
    "brave.exe",
    "opera.exe",
    "vivaldi.exe",
    "arc.exe",
    "zen.exe",
    "librewolf.exe",
];

/// Name prefixes of installers and prerequisites that ship in game folders.
const NEVER_THE_GAME_PREFIXES: &[&str] = &["vcredist", "vc_redist", "ueprereq", "dotnetfx"];

/// Exe names too common to identify one game by name alone.
const GENERIC_EXE_NAMES: &[&str] = &[
    "game.exe",
    "games.exe",
    "launcher.exe",
    "launch.exe",
    "start.exe",
    "play.exe",
    "run.exe",
    "app.exe",
    "main.exe",
    "client.exe",
    "player.exe",
    "bin.exe",
    "win32.exe",
    "win64.exe",
    "x64.exe",
    "x86.exe",
    "default.exe",
    "shipping.exe",
    "setup.exe",
    "rungame.exe",
    "gamelauncher.exe",
    "playgame.exe",
];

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
    "my games",
    "oyunlar",
    "oyunlarım",
    "oyunlarim",
    "emulators",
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
pub fn claimable_dir(install_dir: &str) -> Option<String> {
    let dir = normalize_path(install_dir);
    let mut parts = dir.split('\\').filter(|p| !p.is_empty());
    let _drive = parts.next()?;
    let last = parts.next_back()?;
    (!SHARED_FOLDERS.contains(&last)).then_some(dir)
}

/// The file name of `exe_path` when it can stand for the game on its own:
/// not a helper, store client or generic name.
fn distinctive_exe_name(exe_path: &str) -> Option<String> {
    let name = exe_path.rsplit('\\').next()?;
    let stem = name.strip_suffix(".exe")?;
    let usable = !stem.is_empty()
        && !GENERIC_EXE_NAMES.contains(&name)
        && !is_never_the_game(name)
        && !super::scanner::is_noise(stem);
    usable.then(|| name.to_owned())
}

/// How to recognise one game's processes in a snapshot.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GameFingerprint {
    /// Normalized configured exe.
    exe_path: String,
    /// Claimable install folder (see [`claimable_dir`]).
    install_dir: Option<String>,
    /// Lower-case exe file name, when distinctive enough to match a
    /// process whose path is hidden from us.
    exe_name: Option<String>,
}

/// How strongly a process belongs to a game, weakest first.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Claim {
    /// Path hidden; same distinctive file name.
    Name,
    /// Inside the game's own folder.
    Folder,
    /// The configured exe itself.
    Exe,
}

impl GameFingerprint {
    pub fn new(exe_path: &str, install_dir: &str) -> Self {
        let exe_path = normalize_path(exe_path);
        let exe_name = distinctive_exe_name(&exe_path);
        Self { exe_path, install_dir: claimable_dir(install_dir), exe_name }
    }

    /// Stops matching by name (when another library game shares it).
    pub fn without_name(mut self) -> Self {
        self.exe_name = None;
        self
    }

    pub fn exe_name(&self) -> Option<&str> {
        self.exe_name.as_deref()
    }

    /// Length of the install folder this fingerprint claims (0 = none):
    /// the more specific folder wins when two games' folders nest.
    pub fn folder_len(&self) -> usize {
        self.install_dir.as_deref().map_or(0, str::len)
    }

    /// Why `p` is the game's own process, if it is: the configured exe,
    /// anything game-like inside its folder, or — path hidden — its
    /// distinctive exe name.
    pub fn claim(&self, p: &ProcessInfo) -> Option<Claim> {
        match p.exe.as_deref() {
            Some(exe) if exe == self.exe_path => Some(Claim::Exe),
            Some(exe) => (!is_never_the_game(&p.name)
                && self.install_dir.as_deref().is_some_and(|dir| is_under(exe, dir)))
            .then_some(Claim::Folder),
            None => (self.exe_name.as_deref() == Some(p.name.as_str())).then_some(Claim::Name),
        }
    }
}

/// One running process, as the tracker needs it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProcessInfo {
    pub pid: u32,
    pub parent: Option<u32>,
    /// Lower-case file name.
    pub name: String,
    /// Start time (seconds since the epoch): with the pid it names one process.
    pub started: u64,
    /// Normalized exe path when readable (protected processes hide it).
    pub exe: Option<String>,
}

/// Which processes belong to one launched game.
#[derive(Debug)]
struct ProcessFamily {
    /// pid → start time; `None` for the process we spawned until first seen.
    members: HashMap<u32, Option<u64>>,
    root_pid: Option<u32>,
    fingerprint: GameFingerprint,
    /// Names of what kept the game alive at the last poll (diagnostics).
    holders: Vec<String>,
}

impl ProcessFamily {
    /// `root_pid`: the process we spawned, if we spawned one.
    fn new(root_pid: Option<u32>, exe_path: &str, install_dir: &str) -> Self {
        Self {
            members: root_pid.map(|pid| (pid, None)).into_iter().collect(),
            root_pid,
            fingerprint: GameFingerprint::new(exe_path, install_dir),
            holders: Vec::new(),
        }
    }

    fn is_from_the_game(&self, p: &ProcessInfo) -> bool {
        self.fingerprint.claim(p).is_some()
    }

    /// Not started by a process we know, in a folder of its own (Steam,
    /// found running): only the game's own processes count, not whatever
    /// they spawned.
    fn is_strict(&self) -> bool {
        self.root_pid.is_none() && self.fingerprint.install_dir.is_some()
    }

    /// Refreshes membership from `procs` and reports whether anything of the
    /// game is still running.
    fn is_alive(&mut self, procs: &[ProcessInfo]) -> bool {
        // A member is the same process only if pid and start time agree; a
        // dead game's pid may already belong to a stranger.
        self.members.retain(|pid, started| {
            procs.iter().any(|p| p.pid == *pid && started.is_none_or(|s| s == p.started))
        });
        for p in procs {
            if let Some(started @ None) = self.members.get_mut(&p.pid) {
                *started = Some(p.started);
            }
        }
        let own: Vec<&ProcessInfo> = procs.iter().filter(|p| self.is_from_the_game(p)).collect();
        for p in &own {
            self.members.insert(p.pid, Some(p.started));
        }
        let strict = self.is_strict();
        if !strict {
            // Adopt descendants until nothing new joins.
            loop {
                let joined: Vec<&ProcessInfo> = procs
                    .iter()
                    .filter(|p| !self.members.contains_key(&p.pid) && !is_never_the_game(&p.name))
                    .filter(|p| p.parent.is_some_and(|parent| self.members.contains_key(&parent)))
                    .collect();
                if joined.is_empty() {
                    break;
                }
                for p in joined {
                    self.members.insert(p.pid, Some(p.started));
                }
            }
        }
        let counts = |p: &&ProcessInfo| {
            self.members.contains_key(&p.pid) && (!strict || own.iter().any(|o| o.pid == p.pid))
        };
        self.holders = procs.iter().filter(counts).map(|p| p.name.clone()).collect();
        !self.holders.is_empty() || (!strict && !self.members.is_empty())
    }
}

/// Store clients, shells, crash reporters, installers, browsers.
pub fn is_never_the_game(name: &str) -> bool {
    NEVER_THE_GAME.contains(&name) || NEVER_THE_GAME_PREFIXES.iter().any(|prefix| name.starts_with(prefix))
}

/// When a session ends, from a stream of alive/not-alive observations.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SessionClock {
    started_at: i64,
    /// `None` until a Steam-started game has appeared.
    first_alive_at: Option<i64>,
    last_alive_at: i64,
    /// `false` until a look has seen the game: a found one may have run for
    /// long before the first look, and that counts.
    looked: bool,
    /// Between the first and the last look but not played: the PC slept.
    /// Below zero when the clock was set back.
    away_secs: i64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verdict {
    Running,
    Ended { ended_at: i64, duration_secs: u64 },
}

impl SessionClock {
    /// The game is running from `started_at`.
    pub fn new(started_at: i64) -> Self {
        Self { started_at, first_alive_at: Some(started_at), last_alive_at: started_at, looked: false, away_secs: 0 }
    }

    /// Someone else was asked at `started_at` to start the game.
    pub fn awaiting(started_at: i64) -> Self {
        Self { started_at, first_alive_at: None, last_alive_at: started_at, looked: false, away_secs: 0 }
    }

    /// `false` while the game has not appeared at all.
    pub fn seen(&self) -> bool {
        self.first_alive_at.is_some()
    }

    /// Time the game has been seen running.
    fn played_secs(&self) -> u64 {
        self.first_alive_at.map_or(0, |first| u64::try_from(self.last_alive_at - first - self.away_secs).unwrap_or(0))
    }

    /// Where a timer that shows the time played starts.
    fn counts_from(&self) -> i64 {
        self.started_at + self.away_secs
    }

    pub fn observe(&mut self, alive: bool, now: i64) -> Verdict {
        if alive {
            if self.first_alive_at.is_none() {
                // The wait for Steam is not part of the session.
                self.first_alive_at = Some(now);
                self.started_at = now;
                self.last_alive_at = now;
            }
            let gap = now - self.last_alive_at;
            if gap < 0 || (self.looked && gap > LONGEST_GAP_SECS) {
                self.away_secs += gap;
            }
            self.looked = true;
            self.last_alive_at = now;
            return Verdict::Running;
        }
        let (since, grace) = match self.first_alive_at {
            None => (self.started_at, STEAM_WAIT_SECS),
            Some(_) if self.played_secs() < STARTUP_WINDOW_SECS => (self.last_alive_at, STARTUP_GRACE_SECS),
            Some(_) => (self.last_alive_at, EXIT_GRACE_SECS),
        };
        // A clock set back would keep a closed game running until it caught up.
        if (now - since).unsigned_abs() < grace {
            return Verdict::Running;
        }
        Verdict::Ended { ended_at: self.last_alive_at.max(self.started_at), duration_secs: self.played_secs() }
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

impl Session {
    /// What the windows show while it runs.
    fn status(&self, game_id: &str) -> GameStatus {
        GameStatus { game_id: game_id.to_owned(), running: true, started_at: Some(self.clock.counts_from()), awaiting: !self.clock.seen() }
    }

    fn finished(&self, game_id: &str, ended_at: i64, duration_secs: u64) -> FinishedSession {
        FinishedSession {
            game_id: game_id.to_owned(),
            title: self.title.clone(),
            session_id: self.session_id,
            ended_at,
            duration_secs,
            discard: !self.clock.seen(),
        }
    }
}

/// How a session's game came to run.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Start {
    /// Started by us (directly, or elevated with a reported pid).
    Pid(u32),
    /// Someone else was asked to start it (Steam, an elevated launch with
    /// no pid): it has [`STEAM_WAIT_SECS`] to appear.
    Awaited,
    /// Found already running, started outside Vanta Deck.
    Found,
}

/// What [`Tracker::begin`] needs about the launch.
pub struct Launch<'a> {
    pub game_id: &'a str,
    pub title: &'a str,
    pub exe_path: &'a str,
    pub install_dir: &'a str,
    pub start: Start,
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
    /// The game never appeared: nothing was played.
    pub discard: bool,
}

/// How far a running session is, as it is stored for the case that nobody
/// gets to finish it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Heartbeat {
    pub session_id: i64,
    pub last_seen_at: i64,
    pub played_secs: u64,
}

/// A Steam-started game seen running for the first time.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Appeared {
    pub game_id: String,
    pub session_id: i64,
    pub at: i64,
}

#[derive(Debug, Default)]
struct State {
    launching: HashSet<String>,
    appeared: Vec<Appeared>,
    /// Running games whose timer starts elsewhere now (the PC slept).
    shifted: Vec<GameStatus>,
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
                clock: match launch.start {
                    Start::Pid(_) | Start::Found => SessionClock::new(launch.started_at),
                    Start::Awaited => SessionClock::awaiting(launch.started_at),
                },
                family: ProcessFamily::new(
                    match launch.start {
                        Start::Pid(pid) => Some(pid),
                        Start::Awaited | Start::Found => None,
                    },
                    launch.exe_path,
                    launch.install_dir,
                ),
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

    /// Every session whose game has been seen, for the heartbeat that lets it
    /// survive an app quit or crash.
    pub fn heartbeats(&self) -> Vec<Heartbeat> {
        self.lock()
            .sessions
            .values()
            .filter(|s| s.clock.seen())
            .map(|s| Heartbeat { session_id: s.session_id, last_seen_at: s.clock.last_alive_at, played_secs: s.clock.played_secs() })
            .collect()
    }

    /// Games [`Tracker::poll`] saw appear since the last call.
    pub fn take_appeared(&self) -> Vec<Appeared> {
        std::mem::take(&mut self.lock().appeared)
    }

    /// Running games whose timer [`Tracker::poll`] moved since the last call.
    pub fn take_shifted(&self) -> Vec<GameStatus> {
        std::mem::take(&mut self.lock().shifted)
    }

    pub fn running(&self) -> Vec<GameStatus> {
        self.lock().sessions.iter().map(|(id, s)| s.status(id)).collect()
    }

    /// The titles of the running games.
    pub fn titles(&self) -> Vec<String> {
        self.lock().sessions.values().map(|s| s.title.clone()).collect()
    }

    /// What keeps each running game alive right now, by process name.
    pub fn holders(&self) -> Vec<(String, Vec<String>)> {
        self.lock().sessions.iter().map(|(id, s)| (id.clone(), s.family.holders.clone())).collect()
    }

    /// Feeds one snapshot to every session; removes and returns those that ended.
    pub fn poll(&self, procs: &[ProcessInfo], now: i64) -> Vec<FinishedSession> {
        let mut state = self.lock();
        let mut finished = Vec::new();
        let State { sessions, appeared, shifted, .. } = &mut *state;
        sessions.retain(|game_id, session| {
            let alive = session.family.is_alive(procs);
            if alive && !session.clock.seen() {
                appeared.push(Appeared { game_id: game_id.clone(), session_id: session.session_id, at: now });
            }
            let away = session.clock.away_secs;
            let verdict = session.clock.observe(alive, now);
            if session.clock.away_secs != away {
                shifted.push(session.status(game_id));
            }
            match verdict {
                Verdict::Running => true,
                Verdict::Ended { ended_at, duration_secs } => {
                    tracing::debug!(%game_id, last_holders = ?session.family.holders, "session ended");
                    finished.push(session.finished(game_id, ended_at, duration_secs));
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
            name: p.name().to_string_lossy().to_lowercase(),
            started: p.start_time(),
            exe: p.exe().map(|e| normalize_path(&e.to_string_lossy())),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn proc(pid: u32, parent: Option<u32>, exe: Option<&str>) -> ProcessInfo {
        let exe = exe.map(normalize_path);
        let name = exe.as_deref().and_then(|e| e.rsplit('\\').next()).unwrap_or_default().to_owned();
        ProcessInfo { pid, parent, name, started: 0, exe }
    }

    /// A look every two seconds that sees the game, from `from` to `to`.
    fn look_alive(clock: &mut SessionClock, from: i64, to: i64) {
        for now in (from..=to).step_by(2) {
            assert_eq!(clock.observe(true, now), Verdict::Running);
        }
    }

    fn proc_at(started: u64, mut p: ProcessInfo) -> ProcessInfo {
        p.started = started;
        p
    }

    #[test]
    fn store_clients_and_system_processes_are_never_the_game() {
        let mut family = ProcessFamily::new(Some(10), r"D:\S\steamapps\common\StS2\sts2.exe", r"D:\S\steamapps\common\StS2");
        // The DRM stub starts Steam, which stays running after the stub is gone.
        let steam = proc(11, Some(10), Some(r"C:\Steam\steam.exe"));
        let helper = proc(12, Some(11), Some(r"C:\Steam\steamwebhelper.exe"));
        assert!(family.is_alive(&[proc(10, Some(1), None), steam.clone(), helper.clone()]));
        assert!(!family.is_alive(&[steam, helper]));
        for name in ["werfault.exe", "conhost.exe", "cmd.exe", "explorer.exe", "crashpad_handler.exe", "chrome.exe"] {
            let mut family = ProcessFamily::new(Some(10), r"D:\G\Game\g.exe", r"D:\G\Game");
            let child = proc(11, Some(10), Some(&format!(r"D:\G\Game\{name}")));
            assert!(!family.is_alive(&[child]), "{name}");
        }
    }

    #[test]
    fn a_store_client_or_browser_the_game_opened_does_not_keep_it_running() {
        let left_running = [
            "upc.exe",
            "ubisoftconnect.exe",
            "ubisoftgamelauncher.exe",
            "uplaywebcore.exe",
            "eadesktop.exe",
            "ealauncher.exe",
            "eabackgroundservice.exe",
            "origin.exe",
            "galaxyclient.exe",
            "battle.net.exe",
            "rockstarservice.exe",
            "socialclubhelper.exe",
            "epicwebhelper.exe",
            "discord.exe",
            "vivaldi.exe",
            "arc.exe",
            "zen.exe",
            "librewolf.exe",
        ];
        let held_open: Vec<&str> = left_running
            .into_iter()
            .filter(|name| {
                let mut family = ProcessFamily::new(Some(10), r"D:\Games\AC\ac.exe", r"D:\Games\AC");
                let game = proc(10, Some(1), Some(r"D:\Games\AC\ac.exe"));
                let client = proc(20, Some(10), Some(&format!(r"C:\Stores\{name}")));
                assert!(family.is_alive(&[game, client.clone()]));
                family.is_alive(&[client])
            })
            .collect();
        assert!(held_open.is_empty(), "{held_open:?}");
    }

    /// The game's stub starts it and exits; the user sits in it for a while.
    #[test]
    fn a_launcher_that_hands_the_game_over_still_counts() {
        let mut family = ProcessFamily::new(Some(10), r"D:\Games\CK3\ck3.exe", r"D:\Games\CK3");
        let launcher = proc(20, Some(10), Some(r"C:\Users\M\AppData\Local\Paradox\Paradox Launcher.exe"));
        assert!(family.is_alive(&[proc(10, Some(1), Some(r"D:\Games\CK3\ck3.exe")), launcher.clone()]));
        assert!(family.is_alive(&[launcher]));
    }

    #[test]
    fn a_steam_launch_waits_for_the_game_then_counts_from_its_appearance() {
        let mut clock = SessionClock::awaiting(1_000);
        assert_eq!(clock.observe(false, 1_044), Verdict::Running);
        assert!(!clock.seen());
        look_alive(&mut clock, 1_044, 1_644);
        assert_eq!(clock.observe(false, 1_652), Verdict::Ended { ended_at: 1_644, duration_secs: 600 });
    }

    #[test]
    fn a_steam_session_begins_when_the_game_appears() {
        let tracker = Tracker::default();
        tracker.begin(&Launch { start: Start::Awaited, ..launch_of("g") });
        assert!(tracker.heartbeats().is_empty() && tracker.take_appeared().is_empty());
        tracker.poll(&[], 1_002);
        assert!(tracker.running()[0].awaiting, "not playing yet");
        let game = [proc(20, Some(5), Some(r"D:\Games\Hades\Hades.exe"))];
        tracker.poll(&game, 1_040);
        tracker.poll(&game, 1_042);
        assert_eq!(tracker.take_appeared(), [Appeared { game_id: "g".into(), session_id: 7, at: 1_040 }]);
        assert_eq!(tracker.running(), [GameStatus { game_id: "g".into(), running: true, started_at: Some(1_040), awaiting: false }]);
        assert_eq!(tracker.heartbeats(), [Heartbeat { session_id: 7, last_seen_at: 1_042, played_secs: 2 }]);
    }

    #[test]
    fn a_steam_launch_that_never_starts_is_discarded() {
        let tracker = Tracker::default();
        tracker.begin(&Launch { start: Start::Awaited, ..launch_of("g") });
        let steam = [proc(5, Some(1), Some(r"C:\Steam\steam.exe"))];
        assert!(tracker.poll(&steam, 1_044).is_empty());
        let done = tracker.poll(&steam, 1_045);
        assert_eq!((done.len(), done[0].discard, done[0].duration_secs), (1, true, 0));
        assert!(tracker.is_idle());
    }

    #[test]
    fn a_direct_launch_that_dies_at_once_still_ends() {
        let tracker = Tracker::default();
        tracker.begin(&launch_of("g"));
        assert!(!tracker.running()[0].awaiting, "started by us: nobody to wait for");
        assert!(tracker.poll(&[], 1_010).is_empty());
        let done = tracker.poll(&[], 1_045);
        assert_eq!((done[0].discard, done[0].duration_secs), (false, 0));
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
        for collection in ["Oyunlar", "OYUNLARIM", "Oyunlarım", "My Games", "Emulators"] {
            assert_eq!(claimable_dir(&format!(r"D:\{collection}")), None, "{collection}");
        }
        assert!(claimable_dir(r"D:\Oyunlar\Hades").is_some());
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
        look_alive(&mut clock, 42, 600);
        assert_eq!(clock.observe(false, 606), Verdict::Running);
        assert_eq!(clock.observe(false, 608), Verdict::Ended { ended_at: 600, duration_secs: 600 });
    }

    #[test]
    fn a_game_seen_running_ends_quickly_when_closed_even_within_its_first_minute() {
        // Steam-started: appears at 100, played 30 s, closed at 130.
        let mut clock = SessionClock::awaiting(60);
        assert_eq!(clock.observe(true, 100), Verdict::Running);
        assert_eq!(clock.observe(true, 130), Verdict::Running);
        assert_eq!(clock.observe(false, 132), Verdict::Running);
        assert_eq!(clock.observe(false, 136), Verdict::Running);
        assert_eq!(clock.observe(false, 138), Verdict::Ended { ended_at: 130, duration_secs: 30 });
    }

    #[test]
    fn a_game_seen_for_only_a_moment_still_gets_the_handoff_grace() {
        let mut clock = SessionClock::awaiting(60);
        assert_eq!(clock.observe(true, 100), Verdict::Running);
        assert_eq!(clock.observe(true, 104), Verdict::Running);
        // splash → real process takes a while: no false early end
        assert_eq!(clock.observe(false, 120), Verdict::Running);
        assert_eq!(clock.observe(true, 140), Verdict::Running);
    }

    #[test]
    fn clock_ends_a_launch_that_never_showed_up() {
        let mut clock = SessionClock::new(100);
        assert_eq!(clock.observe(false, 144), Verdict::Running);
        assert_eq!(clock.observe(false, 145), Verdict::Ended { ended_at: 100, duration_secs: 0 });
    }

    #[test]
    fn hours_asleep_with_the_game_open_are_not_played() {
        let mut clock = SessionClock::new(0);
        look_alive(&mut clock, 0, 600);
        // The PC sleeps for eight hours; the next look comes right after waking.
        look_alive(&mut clock, 29_400, 30_000);
        assert_eq!(clock.observe(false, 30_060), Verdict::Ended { ended_at: 30_000, duration_secs: 1_200 });
    }

    #[test]
    fn a_game_closed_after_the_clock_was_set_back_ends() {
        let mut clock = SessionClock::new(9_000);
        look_alive(&mut clock, 9_000, 10_000);
        clock.observe(false, 2_800);
        assert!(matches!(clock.observe(false, 2_900), Verdict::Ended { duration_secs: 1_000, .. }));
    }

    #[test]
    fn clock_ignores_time_going_backwards() {
        let mut clock = SessionClock::new(100);
        look_alive(&mut clock, 100, 500);
        look_alive(&mut clock, 300, 320);
        assert_eq!(clock.observe(false, 330), Verdict::Ended { ended_at: 320, duration_secs: 420 });
        // Set back to before the session began: it ends no earlier than that.
        let mut clock = SessionClock::new(100);
        look_alive(&mut clock, 100, 200);
        look_alive(&mut clock, 20, 40);
        assert_eq!(clock.observe(false, 50), Verdict::Ended { ended_at: 100, duration_secs: 120 });
    }

    #[test]
    fn a_running_games_timer_leaves_out_the_hours_asleep() {
        let tracker = Tracker::default();
        tracker.begin(&launch_of("g"));
        let game = [proc(10, Some(1), Some(r"D:\Games\Hades\Hades.exe"))];
        for now in (1_000..=1_600).step_by(2) {
            tracker.poll(&game, now);
        }
        assert!(tracker.take_shifted().is_empty());
        tracker.poll(&game, 30_400);
        let shifted = tracker.take_shifted();
        assert_eq!(shifted.iter().map(|s| (s.running, s.started_at)).collect::<Vec<_>>(), [(true, Some(29_800))], "600 s in");
        assert_eq!((tracker.running(), tracker.take_shifted().len()), (shifted, 0));
        assert_eq!(tracker.heartbeats(), [Heartbeat { session_id: 7, last_seen_at: 30_400, played_secs: 600 }]);
    }

    #[test]
    fn family_follows_children_after_the_launcher_exits() {
        let mut family = ProcessFamily::new(Some(10), r"C:\Other\launcher.exe", r"C:\Other");
        // launcher (10) spawns the game (11) which spawns a helper (12)
        let procs = [proc(10, Some(1), None), proc(11, Some(10), None), proc(12, Some(11), None)];
        assert!(family.is_alive(&procs));
        // launcher exits; the game keeps the family alive
        assert!(family.is_alive(&[proc(11, Some(10), None), proc(12, Some(11), None)]));
        assert!(!family.is_alive(&[proc(99, Some(1), Some(r"C:\Elsewhere\x.exe"))]));
    }

    #[test]
    fn family_claims_processes_started_elsewhere_from_the_install_dir() {
        let mut family = ProcessFamily::new(Some(10), r"D:\Games\Hades\Launcher.exe", r"D:\Games\Hades");
        // the launcher hands off to a client (not ours) that starts the game
        let procs = [proc(50, Some(1), Some(r"C:\Steam\steam.exe")), proc(51, Some(50), Some(r"D:\Games\Hades\x64\Hades.exe"))];
        assert!(family.is_alive(&procs));
        assert!(!family.is_alive(&[proc(50, Some(1), Some(r"C:\Steam\steam.exe"))]));
    }

    #[test]
    fn broad_install_dir_only_matches_the_exact_exe() {
        let mut family = ProcessFamily::new(Some(10), r"C:\Program Files\Game.exe", r"C:\Program Files");
        assert!(!family.is_alive(&[proc(20, Some(1), Some(r"C:\Program Files\Other\app.exe"))]));
        assert!(family.is_alive(&[proc(21, Some(1), Some(r"C:\Program Files\Game.exe"))]));
    }

    #[test]
    fn a_reused_dead_pid_is_not_mistaken_for_the_game() {
        let mut family = ProcessFamily::new(Some(10), r"C:\G\Game\g.exe", r"C:\G\Game");
        assert!(!family.is_alive(&[]));
        // pid 10 comes back as an unrelated process
        assert!(!family.is_alive(&[proc(10, Some(1), Some(r"C:\Windows\notepad.exe"))]));
    }

    #[test]
    fn a_pid_reused_after_the_game_died_does_not_keep_it_alive() {
        let mut family = ProcessFamily::new(Some(10), r"D:\G\Game\g.exe", r"D:\G\Game");
        let game = proc_at(100, proc(10, Some(1), Some(r"D:\G\Game\g.exe")));
        assert!(family.is_alive(&[game]));
        // Same pid, another program, started later — even one that looks game-like by parent.
        let stranger = proc_at(500, proc(10, Some(1), Some(r"C:\Tools\other.exe")));
        assert!(!family.is_alive(&[stranger]));
    }

    #[test]
    fn a_steam_game_is_not_held_open_by_what_it_left_running_elsewhere() {
        let mut family = ProcessFamily::new(None, r"D:\S\steamapps\common\StS2\sts2.exe", r"D:\S\steamapps\common\StS2");
        let game = proc(20, Some(5), Some(r"D:\S\steamapps\common\StS2\sts2.exe"));
        let child = proc(21, Some(20), Some(r"C:\Elsewhere\reporter.exe"));
        assert!(family.is_alive(&[game, child.clone()]));
        assert!(!family.is_alive(&[child]));
        assert!(family.holders.is_empty());
    }

    #[test]
    fn installers_and_crash_tools_in_the_game_folder_are_not_the_game() {
        for name in ["vc_redist.x64.exe", "vcredist_x86.exe", "ueprereqsetup_x64.exe", "dotnetfx35.exe", "unitycrashhandler64.exe", "unrealcefsubprocess.exe", "bssndrpt64.exe", "steamerrorreporter.exe"] {
            let mut family = ProcessFamily::new(None, r"D:\G\Game\g.exe", r"D:\G\Game");
            assert!(!family.is_alive(&[proc(30, Some(1), Some(&format!(r"D:\G\Game\{name}")))]), "{name}");
        }
    }

    /// A real process that exits by itself ends the session with nobody stopping it.
    #[test]
    fn a_real_process_that_exits_ends_its_session_on_its_own() -> Result<(), Box<dyn std::error::Error>> {
        let ping = std::path::PathBuf::from(r"C:\Windows\System32\PING.EXE");
        let mut child = std::process::Command::new(&ping).args(["-n", "2", "127.0.0.1"]).stdout(std::process::Stdio::null()).spawn()?;
        let tracker = Tracker::default();
        let exe = ping.to_string_lossy().into_owned();
        tracker.begin(&Launch {
            game_id: "g",
            title: "Ping",
            exe_path: &exe,
            install_dir: r"C:\Windows\System32",
            start: Start::Pid(child.id()),
            session_id: 1,
            started_at: 1_000,
        });
        let mut system = sysinfo::System::new()?;
        assert!(tracker.poll(&snapshot(&mut system), 1_001).is_empty());
        child.wait()?;
        drop(child); // the exited process is no longer held open by our handle
        let mut done = Vec::new();
        for now in [1_002, 1_020, 1_100] {
            done = tracker.poll(&snapshot(&mut system), now);
            if !done.is_empty() {
                break;
            }
        }
        assert_eq!(done.len(), 1);
        assert!(tracker.is_idle());
        Ok(())
    }

    fn launch_of(game_id: &str) -> Launch<'_> {
        Launch {
            game_id,
            title: "Hades",
            exe_path: r"D:\Games\Hades\Hades.exe",
            install_dir: r"D:\Games\Hades",
            start: Start::Pid(10),
            session_id: 7,
            started_at: 1_000,
        }
    }

    fn hidden(pid: u32, parent: Option<u32>, name: &str, started: u64) -> ProcessInfo {
        ProcessInfo { pid, parent, name: name.to_owned(), started, exe: None }
    }

    #[test]
    fn only_distinctive_exe_names_identify_a_game_by_name() {
        assert_eq!(distinctive_exe_name(&normalize_path(r"D:\G\Elden\eldenring.exe")).as_deref(), Some("eldenring.exe"));
        for generic in [r"D:\G\X\Game.exe", r"D:\G\X\Launcher.exe", r"D:\G\X\steam.exe", r"D:\G\X\UnityCrashHandler64.exe", r"D:\G\X\setup_x64.exe"] {
            assert_eq!(distinctive_exe_name(&normalize_path(generic)), None, "{generic}");
        }
    }

    #[test]
    fn an_elevated_game_with_a_hidden_path_is_tracked_by_name_and_identity() {
        // Elevated: the pid came back from the UAC launch, the path is hidden.
        let tracker = Tracker::default();
        tracker.begin(&Launch { exe_path: r"D:\Repack\Hades\Hades.exe", ..launch_of("g") });
        let game = hidden(10, Some(1), "hades.exe", 900);
        assert!(tracker.poll(std::slice::from_ref(&game), 1_010).is_empty());
        assert!(tracker.poll(&[game], 1_060).is_empty());
        // The pid now belongs to a stranger with another start time.
        let stranger = hidden(10, Some(1), "notepad.exe", 1_063);
        assert!(tracker.poll(std::slice::from_ref(&stranger), 1_064).is_empty());
        let done = tracker.poll(&[stranger], 1_070);
        assert_eq!((done.len(), done[0].duration_secs), (1, 60));
    }

    #[test]
    fn a_hidden_path_with_a_generic_name_is_not_the_game() {
        let mut family = ProcessFamily::new(None, r"D:\Repack\X\Game.exe", r"D:\Repack\X");
        assert!(!family.is_alive(&[hidden(30, Some(1), "game.exe", 5)]));
        let mut family = ProcessFamily::new(None, r"D:\Repack\Hades\Hades.exe", r"D:\Repack\Hades");
        assert!(family.is_alive(&[hidden(30, Some(1), "hades.exe", 5)]));
        assert!(!family.is_alive(&[hidden(31, Some(1), "steam.exe", 5)]));
    }

    #[test]
    fn a_found_game_counts_from_its_start_and_ends_when_it_closes() {
        let tracker = Tracker::default();
        tracker.begin(&Launch { start: Start::Found, started_at: 900, ..launch_of("g") });
        assert_eq!(tracker.running()[0].started_at, Some(900));
        let game = proc(40, Some(3), Some(r"D:\Games\Hades\Hades.exe"));
        // Steam stays: it never holds the session open.
        let steam = proc(3, Some(1), Some(r"C:\Steam\steam.exe"));
        assert!(tracker.poll(&[steam.clone(), game], 1_000).is_empty());
        assert_eq!(tracker.heartbeats(), [Heartbeat { session_id: 7, last_seen_at: 1_000, played_secs: 100 }], "it ran before the first look");
        assert!(tracker.poll(std::slice::from_ref(&steam), 1_004).is_empty());
        let done = tracker.poll(&[steam], 1_010);
        assert_eq!((done[0].duration_secs, done[0].discard), (100, false));
    }

    /// Passive capture takes the same reservation as a launch (`try_reserve`
    /// before `begin`): whichever comes first owns the game's one session.
    #[test]
    fn a_launch_and_a_passive_capture_never_make_two_sessions() {
        let tracker = Tracker::default();
        // Vanta Deck is launching (maybe waiting on the UAC prompt)…
        assert!(tracker.try_reserve("g"));
        assert!(!tracker.try_reserve("g"), "the watcher sees the game but may not capture it");
        tracker.begin(&launch_of("g"));
        assert!(!tracker.try_reserve("g"), "nor while it runs");
        let game = [proc(10, Some(1), Some(r"D:\Games\Hades\Hades.exe"))];
        tracker.poll(&game, 1_100);
        tracker.poll(&[], 1_104);
        assert_eq!(tracker.poll(&[], 1_110).len(), 1);
        // Closed: a later outside start is a new session, and only one.
        assert!(tracker.try_reserve("g"));
        tracker.begin(&Launch { start: Start::Found, session_id: 8, ..launch_of("g") });
        assert!(!tracker.try_reserve("g"), "the user's Play click is refused while it runs");
        assert_eq!(tracker.running().len(), 1);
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
        assert_eq!(tracker.heartbeats(), [Heartbeat { session_id: 7, last_seen_at: 1_090, played_secs: 90 }]);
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
                duration_secs: 100,
                discard: false
            }]
        );
        assert!(tracker.is_idle());
        assert!(tracker.poll(&[], 1_200).is_empty());
    }
}
