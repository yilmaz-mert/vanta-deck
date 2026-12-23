//! Games installed by other stores, read from the stores' own records (Step 16 F1).
//!
//! # Interface
//! - [`Store`]: where a game came from. Steam keeps its own columns
//!   (`steam_app_id`, `launch_via_steam`); the others live in `games.store`.
//! - [`read`] / [`read_all`]: what one store (or every one) lists, as a
//!   [`Shelf`]: not installed, unreadable, or its games. Blocking, read-only:
//!   nothing is written to a store's records and no store is started.
//! - [`launch_target`]: the link (or the `shell:AppsFolder` name) that asks a
//!   store to start a game, built only from an id checked here.
//! - [`StoreFind`], [`StoreState`], [`StoreGame`]: the preview of "Mağazalardan
//!   bul"; [`StoreKey`] is all the webview sends back.
//!
//! EA app is not read: its local records are encrypted.

pub mod epic;
pub mod gog;
pub mod records;
pub mod ubisoft;
pub mod xbox;

use std::path::{Component, Path, PathBuf};

use serde::{Deserialize, Serialize};

use super::model::Game;
use super::scanner;
use super::steam;
use super::tracker::{claimable_dir, is_under, normalize_path};
use records::Records;

/// Where Windows lists programs with an uninstaller (both views).
pub const UNINSTALL_KEYS: [&str; 2] =
    [r"SOFTWARE\WOW6432Node\Microsoft\Windows\CurrentVersion\Uninstall", r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall"];

/// Mirrored by `Store` in `src/lib/tauri.ts`; the stored names are identities.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Store {
    Steam,
    Epic,
    Gog,
    Ubisoft,
    Xbox,
}

impl Store {
    pub const ALL: [Store; 5] = [Store::Steam, Store::Epic, Store::Gog, Store::Ubisoft, Store::Xbox];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Steam => "steam",
            Self::Epic => "epic",
            Self::Gog => "gog",
            Self::Ubisoft => "ubisoft",
            Self::Xbox => "xbox",
        }
    }

    pub fn parse(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|s| s.as_str() == name)
    }

    /// Whether this store's id is checked as its own kind of id.
    pub fn is_id(self, id: &str) -> bool {
        match self {
            Self::Steam => id.parse::<u32>().is_ok_and(|n| n > 0),
            Self::Epic => epic::launch_url(id).is_some(),
            Self::Gog => gog::is_id(id),
            Self::Ubisoft => ubisoft::is_id(id),
            Self::Xbox => xbox::is_id(id),
        }
    }

    /// Whether the user may choose between the store and the `.exe`. GOG games
    /// start from their `.exe` (no Galaxy needed); Xbox games only through Windows.
    pub fn has_switch(self) -> bool {
        matches!(self, Self::Steam | Self::Epic | Self::Ubisoft)
    }

    /// Whether a new game of this store starts through it at first.
    pub fn starts_through_store(self) -> bool {
        !matches!(self, Self::Gog)
    }
}

/// What a store's own record says about one installed game.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoreRecord {
    pub store: Store,
    pub store_id: String,
    pub title: String,
    pub install_dir: PathBuf,
    /// The `.exe` the store names; `None`: the folder's best one is picked.
    pub exe: Option<PathBuf>,
    pub size: Option<u64>,
}

/// What reading one store gave.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Shelf {
    NotInstalled,
    /// It is there but its records could not be read.
    Unreadable,
    Read(Vec<StoreRecord>),
}

/// `rel` (as a store writes it, `/` or `\`) inside `dir`; never above it.
pub fn inside(dir: &Path, rel: &str) -> Option<PathBuf> {
    let rel = rel.trim().replace('/', "\\");
    let path = Path::new(&rel);
    if rel.is_empty() || path.is_absolute() || !path.components().all(|c| matches!(c, Component::Normal(_))) {
        return None;
    }
    Some(dir.join(path))
}

fn read_steam(records: &dyn Records) -> Shelf {
    let Some(root) = records.steam_root() else { return Shelf::NotInstalled };
    let mut games = Vec::new();
    let mut read_any = false;
    for steamapps in steam::libraries(&root) {
        // A library on a drive that is not there says nothing.
        let Some(apps) = steam::apps_in(&steamapps) else { continue };
        read_any = true;
        for app in apps {
            let Some(folder) = app.folder else { continue };
            let install_dir = steamapps.join("common").join(&folder);
            let title = app.name.unwrap_or_else(|| folder.clone());
            games.push(StoreRecord { store: Store::Steam, store_id: app.id.to_string(), title, install_dir, exe: None, size: app.size });
        }
    }
    if read_any { Shelf::Read(games) } else { Shelf::Unreadable }
}

pub fn read(store: Store, records: &dyn Records) -> Shelf {
    match store {
        Store::Steam => read_steam(records),
        Store::Epic => epic::read(records),
        Store::Gog => gog::read(records),
        Store::Ubisoft => ubisoft::read(records),
        Store::Xbox => xbox::read(records),
    }
}

pub fn read_all(records: &dyn Records) -> Vec<(Store, Shelf)> {
    Store::ALL.into_iter().map(|store| (store, read(store, records))).collect()
}

/// How a store is asked to start a game.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LaunchTarget {
    /// A protocol link for the store's own handler.
    Link(String),
    /// A `shell:AppsFolder\…` name for `explorer.exe`.
    AppsFolder(String),
}

/// `None`: the id is not one this store could have given.
pub fn launch_target(store: Store, id: &str) -> Option<LaunchTarget> {
    match store {
        Store::Steam => id.parse::<u32>().ok().filter(|n| *n > 0).map(|n| LaunchTarget::Link(steam::run_url(n))),
        Store::Epic => epic::launch_url(id).map(LaunchTarget::Link),
        Store::Ubisoft => ubisoft::launch_url(id).map(LaunchTarget::Link),
        Store::Xbox => xbox::apps_folder_target(id).map(LaunchTarget::AppsFolder),
        Store::Gog => None,
    }
}

// ── The preview ───────────────────────────────────────────────────────────

/// One store's line. Mirrored by `StoreState` in `src/lib/tauri.ts`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum StoreStatus {
    Found,
    NoGames,
    NotInstalled,
    Unreadable,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StoreState {
    pub store: Store,
    pub state: StoreStatus,
    pub found: u32,
    pub in_library: u32,
}

/// A game a store lists. Mirrored by `StoreGame`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StoreGame {
    pub store: Store,
    pub store_id: String,
    pub title: String,
    pub install_dir: String,
    /// The `.exe` that would be added (the store's own, else the folder's
    /// best); `None`: none was found, the game cannot be added.
    pub exe_name: Option<String>,
    /// From the store's record (Epic, Steam); `None`: not counted.
    pub size_bytes: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StoreFind {
    pub stores: Vec<StoreState>,
    /// Games not in the library yet, by store then title.
    pub games: Vec<StoreGame>,
}

/// What the webview sends back: the pick, never a path.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StoreKey {
    pub store: Store,
    pub store_id: String,
}

/// Whether `game` of the library is this store game: by its store id, by
/// the same folder, or by an `.exe` inside the store's folder for it (a
/// folder scan may have stopped one level deeper, at `Content`).
pub fn is_same_game(record: &StoreRecord, game: &Game) -> bool {
    if game.store == Some(record.store) && game.store_id.as_deref() == Some(record.store_id.as_str()) {
        return true;
    }
    let dir = record.install_dir.to_string_lossy();
    // A store that names a drive's root would claim every game on it.
    claimable_dir(&dir).is_some() && lies_in(&game.install_dir, &game.exe_path, &dir)
}

/// Whether a game recorded with these paths is the one in `dir`, a store's
/// folder for it.
pub fn lies_in(install_dir: &str, exe_path: &str, dir: &str) -> bool {
    let dir = normalize_path(dir);
    normalize_path(install_dir) == dir || is_under(&normalize_path(exe_path), &dir)
}

/// The `.exe` a picked store game is added with: the store's own (Xbox's
/// even when Windows does not let us look into its package), else the
/// folder's best. Blocking.
pub fn exe_for(record: &StoreRecord) -> Option<PathBuf> {
    match &record.exe {
        Some(exe) if record.store == Store::Xbox || exe.is_file() => Some(exe.clone()),
        _ => scanner::best_exe(&record.install_dir),
    }
}

/// The preview: a line per store and the games the library does not have.
/// `exe_of` picks the `.exe` (blocking in the app: [`exe_for`]).
pub fn preview(shelves: Vec<(Store, Shelf)>, library: &[Game], exe_of: &dyn Fn(&StoreRecord) -> Option<PathBuf>) -> StoreFind {
    let mut stores = Vec::with_capacity(shelves.len());
    let mut games = Vec::new();
    for (store, shelf) in shelves {
        let (state, found) = state_of(&shelf);
        let mut in_library = 0u32;
        if let Shelf::Read(records) = shelf {
            for record in records {
                if library.iter().any(|game| is_same_game(&record, game)) {
                    in_library += 1;
                    continue;
                }
                let exe = exe_of(&record);
                games.push(StoreGame {
                    store,
                    store_id: record.store_id,
                    title: record.title,
                    install_dir: record.install_dir.to_string_lossy().into_owned(),
                    exe_name: exe.as_deref().and_then(Path::file_name).map(|n| n.to_string_lossy().into_owned()),
                    size_bytes: record.size,
                });
            }
        }
        stores.push(StoreState { store, state, found, in_library });
    }
    games.sort_by(|a, b| a.store.cmp(&b.store).then_with(|| a.title.to_lowercase().cmp(&b.title.to_lowercase())));
    StoreFind { stores, games }
}

/// The line of one store and how many games it listed.
pub fn state_of(shelf: &Shelf) -> (StoreStatus, u32) {
    match shelf {
        Shelf::NotInstalled => (StoreStatus::NotInstalled, 0),
        Shelf::Unreadable => (StoreStatus::Unreadable, 0),
        Shelf::Read(games) if games.is_empty() => (StoreStatus::NoGames, 0),
        Shelf::Read(games) => (StoreStatus::Found, u32::try_from(games.len()).unwrap_or(u32::MAX)),
    }
}

#[cfg(test)]
mod tests {
    use super::records::fake::FakePc;
    use super::*;
    use crate::core::error::{AppError, AppResult};
    use crate::core::test_support::scratch;

    #[test]
    fn store_names_are_identities() {
        for store in Store::ALL {
            assert_eq!(Store::parse(store.as_str()), Some(store));
            assert_eq!(serde_json::to_value(store).ok(), Some(serde_json::Value::String(store.as_str().into())));
        }
        assert_eq!(Store::parse("ea"), None);
    }

    #[test]
    fn paths_a_store_names_stay_in_the_game() {
        let dir = Path::new(r"D:\Games\X");
        assert_eq!(inside(dir, "Binaries/Win64/X.exe"), Some(PathBuf::from(r"D:\Games\X\Binaries\Win64\X.exe")));
        for bad in ["", "..\\x.exe", "a/../../x.exe", r"C:\Windows\x.exe", r"\x.exe"] {
            assert_eq!(inside(dir, bad), None, "{bad}");
        }
    }

    #[test]
    fn each_store_has_its_own_way_to_start() {
        assert_eq!(launch_target(Store::Steam, "620"), Some(LaunchTarget::Link("steam://rungameid/620".into())));
        assert_eq!(launch_target(Store::Ubisoft, "4553"), Some(LaunchTarget::Link("uplay://launch/4553/0".into())));
        assert!(matches!(launch_target(Store::Epic, "a:b:c"), Some(LaunchTarget::Link(_))));
        assert!(matches!(launch_target(Store::Xbox, "Microsoft.Ara_8wekyb3d8bbwe!Game"), Some(LaunchTarget::AppsFolder(_))));
        assert_eq!(launch_target(Store::Gog, "1423049311"), None, "GOG games start from their exe");
        assert_eq!(launch_target(Store::Steam, "0"), None);
        assert_eq!(launch_target(Store::Ubisoft, "x"), None);
        assert!(Store::Epic.has_switch() && !Store::Gog.has_switch() && !Store::Xbox.has_switch());
    }

    #[test]
    fn steam_lists_what_its_libraries_hold() -> AppResult<()> {
        let root = scratch("stores-steam")?;
        let mut pc = FakePc::default();
        assert_eq!(read(Store::Steam, &pc), Shelf::NotInstalled);
        pc.steam = Some(root.clone());
        assert_eq!(read(Store::Steam, &pc), Shelf::Unreadable, "Steam's own library cannot be read");
        let steamapps = root.join("steamapps");
        std::fs::create_dir_all(steamapps.join(r"common\Portal 2"))?;
        std::fs::write(steamapps.join("appmanifest_620.acf"), "\"appid\" \"620\" \"name\" \"Portal 2\" \"installdir\" \"Portal 2\" \"SizeOnDisk\" \"12\"")?;
        let Shelf::Read(games) = read(Store::Steam, &pc) else { return Err(AppError::NotFound("shelf".into())) };
        assert_eq!(
            games,
            [StoreRecord {
                store: Store::Steam,
                store_id: "620".into(),
                title: "Portal 2".into(),
                install_dir: steamapps.join(r"common\Portal 2"),
                exe: None,
                size: Some(12),
            }]
        );
        std::fs::remove_dir_all(root)?;
        Ok(())
    }

    fn library_game(store: Option<Store>, store_id: Option<&str>, install_dir: &str, exe: &str) -> Game {
        Game {
            id: install_dir.into(),
            title: "T".into(),
            exe_path: exe.into(),
            install_dir: install_dir.into(),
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
            store,
            store_id: store_id.map(str::to_owned),
            launch_via_store: false,
            origin: None,
            copies: None,
            run_as_admin: false,
            notes: String::new(),
        }
    }

    fn record(store: Store, id: &str, dir: &str) -> StoreRecord {
        StoreRecord { store, store_id: id.into(), title: id.into(), install_dir: PathBuf::from(dir), exe: None, size: None }
    }

    #[test]
    fn a_game_is_known_by_its_id_its_folder_or_an_exe_in_it() {
        let xbox = record(Store::Xbox, "Microsoft.Ara_8wekyb3d8bbwe!Game", r"D:\XboxGames\Ara");
        assert!(is_same_game(&xbox, &library_game(Some(Store::Xbox), Some("Microsoft.Ara_8wekyb3d8bbwe!Game"), r"X:\moved", r"X:\moved\a.exe")));
        assert!(is_same_game(&xbox, &library_game(None, None, r"d:\xboxgames\ara\", r"D:\XboxGames\Ara\x.exe")));
        assert!(is_same_game(&xbox, &library_game(None, None, r"D:\XboxGames\Ara\Content", r"D:\XboxGames\Ara\Content\Ara.exe")), "scanned one level deeper");
        assert!(!is_same_game(&xbox, &library_game(None, None, r"D:\XboxGames\Ara 2", r"D:\XboxGames\Ara 2\a.exe")));
        let root = record(Store::Gog, "1", r"D:\");
        assert!(!is_same_game(&root, &library_game(None, None, r"D:\Games\X", r"D:\Games\X\x.exe")), "a drive root claims nothing");
    }

    #[test]
    fn the_preview_lists_only_new_games_and_counts_the_rest() {
        let shelves = vec![
            (Store::Steam, Shelf::Read(vec![record(Store::Steam, "620", r"D:\S\steamapps\common\Portal 2")])),
            (Store::Epic, Shelf::Read(vec![record(Store::Epic, "n:i:Zeta", r"D:\Epic\Zeta"), record(Store::Epic, "n:i:Alpha", r"D:\Epic\Alpha")])),
            (Store::Gog, Shelf::NotInstalled),
            (Store::Ubisoft, Shelf::Read(Vec::new())),
            (Store::Xbox, Shelf::Unreadable),
        ];
        let library = [library_game(None, None, r"D:\S\steamapps\common\Portal 2", r"D:\S\steamapps\common\Portal 2\portal2.exe")];
        let find = preview(shelves, &library, &|r| (r.store_id != "n:i:Zeta").then(|| r.install_dir.join("Game.exe")));
        let lines: Vec<_> = find.stores.iter().map(|s| (s.store, s.state, s.found, s.in_library)).collect();
        assert_eq!(
            lines,
            [
                (Store::Steam, StoreStatus::Found, 1, 1),
                (Store::Epic, StoreStatus::Found, 2, 0),
                (Store::Gog, StoreStatus::NotInstalled, 0, 0),
                (Store::Ubisoft, StoreStatus::NoGames, 0, 0),
                (Store::Xbox, StoreStatus::Unreadable, 0, 0),
            ]
        );
        let games: Vec<_> = find.games.iter().map(|g| (g.store_id.as_str(), g.exe_name.as_deref())).collect();
        assert_eq!(games, [("n:i:Alpha", Some("Game.exe")), ("n:i:Zeta", None)]);
    }

    /// Run by hand to see what this PC's stores say (read-only):
    /// `cargo test this_pcs_stores -- --ignored --nocapture`
    #[test]
    #[ignore = "reads this PC's registry and store folders"]
    fn this_pcs_stores() {
        for (store, shelf) in read_all(&records::ThisPc) {
            let (state, found) = state_of(&shelf);
            println!("{}: {state:?} {found}", store.as_str());
        }
    }

    #[test]
    fn a_store_line_says_found_none_or_missing() {
        assert_eq!(state_of(&Shelf::NotInstalled), (StoreStatus::NotInstalled, 0));
        assert_eq!(state_of(&Shelf::Unreadable), (StoreStatus::Unreadable, 0));
        assert_eq!(state_of(&Shelf::Read(Vec::new())), (StoreStatus::NoGames, 0));
    }
}
