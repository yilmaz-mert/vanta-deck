//! Finds library games started outside Vanta Deck (Steam, Epic, a desktop
//! shortcut) in a process snapshot.
//!
//! # Interface
//! - [`Watcher::new`] takes the library once; the caller rebuilds it when
//!   the library changes.
//! - [`Watcher::sightings`] maps one snapshot to the games seen running. It
//!   is pure: the caller owns the snapshot, the clock and the sessions.
//! - A process is a game's when it is the configured exe, lives in the
//!   game's own folder, or — its path hidden (elevated) — carries the game's
//!   distinctive exe name ([`GameFingerprint`], shared with the tracker).
//!   Two games never share a name match: a name both use matches neither.
//! - Store clients, shells, crash reporters and browsers
//!   (`tracker::NEVER_THE_GAME`) are never a game, not even when configured
//!   as its exe; installers, updaters and other helpers inside a game folder
//!   (`scanner::is_noise`) do not start a session either.
//! - Whether a game already has a session is not decided here: the caller
//!   reserves it with `Tracker::try_reserve`, which is what makes a second
//!   session for the same game impossible.

use std::collections::HashMap;

use super::model::Game;
use super::scanner::is_noise;
use super::tracker::{Claim, GameFingerprint, ProcessInfo, is_never_the_game};

/// A library game seen running.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Sighting {
    pub game_id: String,
    pub title: String,
    pub exe_path: String,
    pub install_dir: String,
    /// Earliest known start (unix seconds) among its processes; `0` = unknown.
    pub started: u64,
}

#[derive(Debug)]
struct Watched {
    game_id: String,
    title: String,
    exe_path: String,
    install_dir: String,
    fingerprint: GameFingerprint,
}

#[derive(Debug, Default)]
pub struct Watcher {
    games: Vec<Watched>,
}

impl Watcher {
    pub fn new(games: &[Game]) -> Self {
        let fingerprints: Vec<GameFingerprint> =
            games.iter().map(|g| GameFingerprint::new(&g.exe_path, &g.install_dir)).collect();
        let mut names: HashMap<&str, usize> = HashMap::new();
        for name in fingerprints.iter().filter_map(GameFingerprint::exe_name) {
            *names.entry(name).or_default() += 1;
        }
        let shared: Vec<String> = names.into_iter().filter(|(_, n)| *n > 1).map(|(name, _)| name.to_owned()).collect();
        let games = games
            .iter()
            .zip(fingerprints)
            .map(|(game, fingerprint)| {
                let fingerprint = match fingerprint.exe_name() {
                    Some(name) if shared.iter().any(|s| s == name) => fingerprint.without_name(),
                    _ => fingerprint,
                };
                Watched {
                    game_id: game.id.clone(),
                    title: game.title.clone(),
                    exe_path: game.exe_path.clone(),
                    install_dir: game.install_dir.clone(),
                    fingerprint,
                }
            })
            .collect();
        Self { games }
    }

    pub fn is_empty(&self) -> bool {
        self.games.is_empty()
    }

    /// The game `p` belongs to, if any: the strongest claim wins, then the
    /// more specific (longer) install folder.
    fn owner(&self, p: &ProcessInfo) -> Option<usize> {
        if is_never_the_game(&p.name) {
            return None;
        }
        let stem = p.name.strip_suffix(".exe").unwrap_or(&p.name);
        self.games
            .iter()
            .enumerate()
            .filter_map(|(index, game)| {
                let claim = game.fingerprint.claim(p)?;
                // A helper in the folder does not mean the game was started.
                (claim != Claim::Folder || !is_noise(stem)).then_some((claim, game.fingerprint.folder_len(), index))
            })
            .max()
            .map(|(_, _, index)| index)
    }

    /// Every library game with at least one process in `procs`, in library
    /// order.
    pub fn sightings(&self, procs: &[ProcessInfo]) -> Vec<Sighting> {
        // game index → earliest known start
        let mut seen: HashMap<usize, u64> = HashMap::new();
        for p in procs {
            let Some(index) = self.owner(p) else { continue };
            let earliest = seen.entry(index).or_insert(p.started);
            if *earliest == 0 || (p.started != 0 && p.started < *earliest) {
                *earliest = p.started;
            }
        }
        let mut found: Vec<(usize, u64)> = seen.into_iter().collect();
        found.sort_unstable();
        found
            .into_iter()
            .filter_map(|(index, started)| {
                let game = self.games.get(index)?;
                Some(Sighting {
                    game_id: game.game_id.clone(),
                    title: game.title.clone(),
                    exe_path: game.exe_path.clone(),
                    install_dir: game.install_dir.clone(),
                    started,
                })
            })
            .collect()
    }
}

/// When a game found running started, for its session: its own start time,
/// but never before `watch_since` (time we could not watch is not ours to
/// count — e.g. a session already recovered after a crash) and never in the
/// future; `now` when the start time is unknown.
pub fn found_started_at(process_started: u64, watch_since: i64, now: i64) -> i64 {
    match i64::try_from(process_started) {
        Ok(started) if started > 0 && started <= now => started.max(watch_since.min(now)),
        _ => now,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::modules::library::tracker::normalize_path;

    fn game(id: &str, exe: &str, dir: &str) -> Game {
        Game {
            id: id.into(),
            title: id.to_uppercase(),
            exe_path: exe.into(),
            install_dir: dir.into(),
            launch_args: String::new(),
            cover_path: None,
            hero_path: None,
            logo_path: None,
            accent_color: None,
            steamgriddb_id: None,
            art_looked: false,
            total_playtime_secs: 0,
            last_played_at: None,
            is_favorite: false,
            play_state: None,
            play_state_at: None,
            added_at: 0,
            updated_at: 0,
            steam_app_id: None,
            launch_via_steam: false,
            store: None,
            store_id: None,
            launch_via_store: false,
            origin: None,
            copies: None,
            run_as_admin: false,
            notes: String::new(),
        }
    }

    fn proc(pid: u32, exe: &str, started: u64) -> ProcessInfo {
        let exe = normalize_path(exe);
        let name = exe.rsplit('\\').next().unwrap_or_default().to_owned();
        ProcessInfo { pid, parent: Some(1), name, started, exe: Some(exe) }
    }

    fn hidden(pid: u32, name: &str) -> ProcessInfo {
        ProcessInfo { pid, parent: Some(1), name: name.into(), started: 0, exe: None }
    }

    fn ids(sightings: &[Sighting]) -> Vec<&str> {
        sightings.iter().map(|s| s.game_id.as_str()).collect()
    }

    fn library() -> Watcher {
        Watcher::new(&[
            game("hades", r"D:\SteamLibrary\steamapps\common\Hades\x64\Hades.exe", r"D:\SteamLibrary\steamapps\common\Hades"),
            game("elden", r"D:\Repacks\ELDEN RING\Game\eldenring.exe", r"D:\Repacks\ELDEN RING"),
            game("broad", r"C:\Program Files\Solo.exe", r"C:\Program Files"),
        ])
    }

    #[test]
    fn a_library_game_started_through_steam_is_seen() {
        let procs = [
            proc(5, r"C:\Program Files (x86)\Steam\steam.exe", 10),
            proc(40, r"D:\SteamLibrary\steamapps\common\Hades\x64\Hades.exe", 500),
        ];
        let found = library().sightings(&procs);
        assert_eq!(ids(&found), ["hades"]);
        assert_eq!(found[0].started, 500);
        assert_eq!(found[0].title, "HADES");
    }

    #[test]
    fn steam_and_crash_handlers_are_never_a_game() {
        let watcher = Watcher::new(&[game("s", r"C:\Steam\steam.exe", r"C:\Steam")]);
        assert!(watcher.sightings(&[proc(5, r"C:\Steam\steam.exe", 1)]).is_empty(), "not even as its exe");
        let procs = [
            proc(6, r"D:\Repacks\ELDEN RING\Game\UnityCrashHandler64.exe", 1),
            proc(7, r"D:\Repacks\ELDEN RING\crashpad_handler.exe", 1),
            proc(8, r"D:\Repacks\ELDEN RING\Redist\vc_redist.x64.exe", 1),
            proc(9, r"D:\Repacks\ELDEN RING\updater.exe", 1),
            proc(10, r"D:\Repacks\ELDEN RING\EasyAntiCheat\EasyAntiCheat_EOS_Setup.exe", 1),
            hidden(11, "steamwebhelper.exe"),
        ];
        assert!(library().sightings(&procs).is_empty());
    }

    #[test]
    fn a_launcher_hand_off_inside_the_folder_counts() {
        let procs = [proc(41, r"D:\Repacks\ELDEN RING\Game\start_protected_game.exe", 300)];
        assert_eq!(ids(&library().sightings(&procs)), ["elden"]);
    }

    #[test]
    fn shared_folders_only_match_the_exact_exe() {
        assert!(library().sightings(&[proc(42, r"C:\Program Files\Other\app.exe", 1)]).is_empty());
        assert_eq!(ids(&library().sightings(&[proc(43, r"C:\Program Files\Solo.exe", 1)])), ["broad"]);
    }

    #[test]
    fn an_elevated_game_with_a_hidden_path_is_seen_by_its_unique_name() {
        assert_eq!(ids(&library().sightings(&[hidden(50, "eldenring.exe")])), ["elden"]);
        // Two games ship the same exe name: a hidden path proves neither.
        let twins = Watcher::new(&[game("a", r"D:\A\Hades.exe", r"D:\A"), game("b", r"D:\B\Hades.exe", r"D:\B")]);
        assert!(twins.sightings(&[hidden(51, "hades.exe")]).is_empty());
        assert_eq!(ids(&twins.sightings(&[proc(52, r"D:\B\Hades.exe", 1)])), ["b"], "a readable path still decides");
    }

    #[test]
    fn nested_folders_go_to_the_more_specific_game() {
        let watcher = Watcher::new(&[
            game("outer", r"D:\Games\Collection\menu.exe", r"D:\Games\Collection"),
            game("inner", r"D:\Games\Collection\Part2\part2.exe", r"D:\Games\Collection\Part2"),
        ]);
        let found = watcher.sightings(&[proc(60, r"D:\Games\Collection\Part2\bin\part2_dx12.exe", 1)]);
        assert_eq!(ids(&found), ["inner"]);
    }

    #[test]
    fn each_game_is_seen_once_from_its_earliest_known_start() {
        let procs = [
            proc(70, r"D:\Repacks\ELDEN RING\Game\eldenring.exe", 900),
            hidden(71, "eldenring.exe"),
            proc(72, r"D:\Repacks\ELDEN RING\Game\start_protected_game.exe", 880),
        ];
        let found = library().sightings(&procs);
        assert_eq!(ids(&found), ["elden"]);
        assert_eq!(found[0].started, 880, "unknown (0) starts are ignored");
    }

    #[test]
    fn a_found_session_starts_no_earlier_than_we_could_watch() {
        assert_eq!(found_started_at(950, 900, 1_000), 950);
        assert_eq!(found_started_at(100, 900, 1_000), 900, "running before the app started");
        assert_eq!(found_started_at(0, 900, 1_000), 1_000, "unknown start");
        assert_eq!(found_started_at(2_000, 900, 1_000), 1_000, "start in the future");
        assert_eq!(found_started_at(500, 2_000, 1_000), 1_000, "clock went backwards");
    }
}
