//! Whether the games of the library are still on this PC (Step 15.9.1).
//!
//! # Interface
//! - [`look`] — what differs from the records. Reads only; a store's records
//!   only when one of its games needs them (an `.exe` missing, or back).
//!
//! A game that went is not forgotten: its record is set aside (`gone_at`) with
//! its playtime and notes, and taken out again when the game is back. So a
//! wrong answer costs nothing, and still two looks have to agree (`service`).
//!
//! Who can tell that a game went:
//! - Steam: the `.exe` is missing **and** Steam has no `appmanifest` for it in
//!   that library. A library that cannot be read (its drive is unplugged) says
//!   nothing. A game Steam moved to another of its libraries is followed there.
//! - Epic, GOG, Ubisoft Connect, Xbox (Step 16 F1): the `.exe` is missing,
//!   its drive is there **and** the store's records were read and do not
//!   list it any more. A store whose records cannot be read says nothing.
//! - Anybody else: only after the user was sent to Windows' own uninstaller
//!   page for it (`handed_over`), and only while its drive is there. A missing
//!   folder alone may have been moved or renamed by hand.

use std::cell::{OnceCell, RefCell};
use std::collections::{HashMap, HashSet};
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use super::model::{Game, Store};
use super::mover::relocated;
use super::steam::{self, Place};
use super::tracker::normalize_path;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Finding {
    Gone,
    Back,
    /// Steam keeps it in another of its libraries now.
    Moved { install_dir: PathBuf, exe_path: PathBuf },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Found {
    pub game: Game,
    pub finding: Finding,
}

/// What Steam's libraries hold; each is read once, and only when asked about.
struct Shelves<'a> {
    root: Option<&'a Path>,
    libraries: OnceCell<Vec<PathBuf>>,
    read: RefCell<HashMap<PathBuf, Option<Rc<Vec<steam::App>>>>>,
}

impl Shelves<'_> {
    fn apps(&self, steamapps: &Path) -> Option<Rc<Vec<steam::App>>> {
        self.read.borrow_mut().entry(steamapps.to_path_buf()).or_insert_with(|| steam::apps_in(steamapps).map(Rc::new)).clone()
    }

    /// `None`: nobody knows.
    fn holds(&self, place: &Place, app_id: Option<u32>) -> Option<bool> {
        let folder = place.folder.to_lowercase();
        Some(self.apps(place.steamapps)?.iter().any(|app| Some(app.id) == app_id || app.folder.as_ref().is_some_and(|f| f.to_lowercase() == folder)))
    }

    /// The game's folder in another library.
    fn elsewhere(&self, place: &Place, app_id: u32) -> Option<PathBuf> {
        let here = normalize_path(&place.steamapps.to_string_lossy());
        let libraries = self.libraries.get_or_init(|| self.root.map(steam::libraries).unwrap_or_default());
        libraries.iter().filter(|dir| normalize_path(&dir.to_string_lossy()) != here).find_map(|dir| {
            let folder = self.apps(dir)?.iter().find(|app| app.id == app_id)?.folder.clone()?;
            Some(dir.join("common").join(folder))
        })
    }
}

/// Looked for and not there; a path that cannot be looked at is not missing.
fn is_missing(path: &Path) -> bool {
    std::fs::symlink_metadata(path).is_err_and(|err| err.kind() == ErrorKind::NotFound)
}

fn drive_is_there(path: &Path) -> bool {
    path.ancestors().last().is_some_and(Path::is_dir)
}

/// The ids a store (other than Steam) lists; `None` when its records cannot
/// be read.
pub type Listing = Option<HashSet<String>>;

/// What the other stores list; each is read once, and only when asked about.
struct Listings<'a> {
    read: &'a dyn Fn(Store) -> Listing,
    cache: RefCell<HashMap<Store, Option<Rc<HashSet<String>>>>>,
}

impl Listings<'_> {
    fn ids(&self, store: Store) -> Option<Rc<HashSet<String>>> {
        self.cache.borrow_mut().entry(store).or_insert_with(|| (self.read)(store).map(Rc::new)).clone()
    }
}

/// A store game other than Steam's: its store and id.
fn store_game(game: &Game) -> Option<(Store, &str)> {
    game.store.filter(|s| *s != Store::Steam).zip(game.store_id.as_deref())
}

/// `listed`: the library as it is shown; `aside`: the records set aside;
/// `read_store`: a store's records, asked for only when a game needs them.
/// Blocking.
pub fn look(listed: &[Game], aside: &[Game], handed_over: &HashSet<String>, steam_root: Option<&Path>, read_store: &dyn Fn(Store) -> Listing) -> Vec<Found> {
    let shelves = Shelves { root: steam_root, libraries: OnceCell::new(), read: RefCell::default() };
    let stores = Listings { read: read_store, cache: RefCell::default() };
    let stores = &stores;
    let gone = listed.iter().filter_map(|game| went(game, listed, handed_over, &shelves, stores).map(|finding| Found { game: game.clone(), finding }));
    let back = aside.iter().filter_map(|game| came_back(game, listed, &shelves, stores).map(|finding| Found { game: game.clone(), finding }));
    gone.chain(back).collect()
}

fn went(game: &Game, listed: &[Game], handed_over: &HashSet<String>, shelves: &Shelves<'_>, stores: &Listings<'_>) -> Option<Finding> {
    let exe = Path::new(&game.exe_path);
    if !is_missing(exe) {
        return None;
    }
    if let Some((store, id)) = store_game(game) {
        let unlisted = || stores.ids(store).is_some_and(|ids| !ids.contains(id));
        return (drive_is_there(exe) && (handed_over.contains(&game.id) || unlisted())).then_some(Finding::Gone);
    }
    let Some(place) = steam::place_of(Path::new(&game.install_dir)) else {
        return (handed_over.contains(&game.id) && drive_is_there(exe)).then_some(Finding::Gone);
    };
    if shelves.holds(&place, game.steam_app_id)? {
        return None;
    }
    match game.steam_app_id.and_then(|id| shelves.elsewhere(&place, id)) {
        // Still on its way there: told when it has arrived.
        Some(folder) if !is_listed(&folder, listed) => moved(game, &place, &folder),
        _ => Some(Finding::Gone),
    }
}

fn came_back(game: &Game, listed: &[Game], shelves: &Shelves<'_>, stores: &Listings<'_>) -> Option<Finding> {
    let there = Path::new(&game.exe_path).is_file();
    if let Some((store, id)) = store_game(game) {
        // Its files are back; a store that does not list it yet is still installing it.
        return (there && stores.ids(store).is_none_or(|ids| ids.contains(id))).then_some(Finding::Back);
    }
    let Some(place) = steam::place_of(Path::new(&game.install_dir)) else {
        return there.then_some(Finding::Back);
    };
    if there && shelves.holds(&place, game.steam_app_id) == Some(true) {
        return Some(Finding::Back);
    }
    let folder = shelves.elsewhere(&place, game.steam_app_id?)?;
    if is_listed(&folder, listed) { None } else { moved(game, &place, &folder) }
}

/// The user added it there already: that record is the game now.
fn is_listed(folder: &Path, listed: &[Game]) -> bool {
    let folder = normalize_path(&folder.to_string_lossy());
    listed.iter().any(|other| normalize_path(&other.install_dir) == folder)
}

fn moved(game: &Game, place: &Place, folder: &Path) -> Option<Finding> {
    let exe_path = relocated(&game.exe_path, place.dir, folder)?;
    let install_dir = relocated(&game.install_dir, place.dir, folder).unwrap_or_else(|| folder.to_path_buf());
    exe_path.is_file().then_some(Finding::Moved { install_dir, exe_path })
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::fs;

    use super::*;
    use crate::core::db::Db;
    use crate::core::error::AppResult;
    use crate::core::test_support::scratch;
    use crate::modules::library::model::NewGame;
    use crate::modules::library::repo;

    const APP: u32 = 1_145_360;

    /// Two Steam libraries under one folder; Hades is installed in the first.
    struct Bench {
        base: PathBuf,
        steam: PathBuf,
        other: PathBuf,
        game: Game,
    }

    impl Bench {
        fn new(name: &str) -> AppResult<Self> {
            let base = scratch(name)?;
            let (steam, other) = (base.join("Steam"), base.join("Depo"));
            fs::create_dir_all(steam.join("steamapps"))?;
            fs::create_dir_all(other.join("steamapps"))?;
            let escaped = |dir: &Path| dir.to_string_lossy().replace('\\', "\\\\");
            fs::write(
                steam.join("steamapps").join("libraryfolders.vdf"),
                format!(
                    "\"libraryfolders\"\n{{\n\"0\"\n{{\n\"path\"\t\t\"{}\"\n}}\n\"1\"\n{{\n\"path\"\t\t\"{}\"\n}}\n}}\n",
                    escaped(&steam),
                    escaped(&other)
                ),
            )?;
            let dir = install(&steam)?;
            let game = record(&dir, Some(APP))?;
            Ok(Self { base, steam, other, game })
        }

        fn listed(&self, handed_over: &[&str]) -> Vec<Finding> {
            let handed_over = handed_over.iter().map(|id| (*id).to_owned()).collect();
            findings(look(std::slice::from_ref(&self.game), &[], &handed_over, Some(&self.steam), &no_store))
        }

        fn aside(&self) -> Vec<Finding> {
            findings(look(&[], std::slice::from_ref(&self.game), &HashSet::new(), Some(&self.steam), &no_store))
        }

        fn clean(self) -> AppResult<()> {
            fs::remove_dir_all(self.base)?;
            Ok(())
        }
    }

    #[test]
    fn a_store_game_goes_only_when_its_store_stops_listing_it() -> AppResult<()> {
        let base = scratch("presence-store")?;
        let dir = base.join("Epic Games").join("Control");
        fs::create_dir_all(&dir)?;
        fs::write(dir.join("Hades.exe"), b"MZ")?;
        let mut game = record(&dir, None)?;
        game.store = Some(Store::Epic);
        game.store_id = Some("n:i:Control".into());
        let reads = Cell::new(0);
        let look_with = |ids: Option<&[&str]>| findings(look(std::slice::from_ref(&game), &[], &HashSet::new(), None, &epic(&reads, ids)));
        let back = |ids: Option<&[&str]>| findings(look(&[], std::slice::from_ref(&game), &HashSet::new(), None, &epic(&reads, ids)));

        assert!(look_with(Some(&[])).is_empty(), "its files are there");
        assert_eq!(reads.get(), 0, "Epic is not read while the game's files are there");

        fs::remove_file(&game.exe_path)?;
        assert!(look_with(None).is_empty(), "Epic could not be read: nothing is said");
        assert!(look_with(Some(&["n:i:Control"])).is_empty(), "still listed: an update replaces files");
        assert_eq!(look_with(Some(&[])), [Finding::Gone]);
        reads.set(0);
        assert!(back(Some(&["n:i:Control"])).is_empty());
        assert_eq!(reads.get(), 0, "Epic is not read for a set-aside game whose files are still away");

        fs::write(&game.exe_path, b"MZ")?;
        assert!(back(Some(&[])).is_empty(), "files back, Epic not done yet");
        assert_eq!(back(Some(&["n:i:Control"])), [Finding::Back]);
        fs::remove_dir_all(base)?;
        Ok(())
    }

    fn no_store(_: Store) -> Listing {
        None
    }

    /// Epic lists `ids`, or cannot be read (`None`); every read is counted.
    fn epic<'a>(reads: &'a Cell<u32>, ids: Option<&'a [&'a str]>) -> impl Fn(Store) -> Listing + 'a {
        move |store| {
            reads.set(reads.get() + 1);
            (store == Store::Epic).then_some(ids).flatten().map(|ids| ids.iter().map(|id| (*id).to_owned()).collect())
        }
    }

    fn findings(found: Vec<Found>) -> Vec<Finding> {
        found.into_iter().map(|f| f.finding).collect()
    }

    fn manifest(library: &Path) -> PathBuf {
        library.join("steamapps").join(format!("appmanifest_{APP}.acf"))
    }

    fn install(library: &Path) -> AppResult<PathBuf> {
        let dir = library.join("steamapps").join("common").join("Hades");
        fs::create_dir_all(dir.join("x64"))?;
        fs::write(dir.join("x64").join("Hades.exe"), b"game")?;
        fs::write(manifest(library), format!("\"appid\" \"{APP}\" \"installdir\" \"Hades\""))?;
        Ok(dir)
    }

    fn uninstall(library: &Path) -> AppResult<()> {
        fs::remove_file(manifest(library))?;
        fs::remove_dir_all(library.join("steamapps").join("common").join("Hades"))?;
        Ok(())
    }

    fn record(dir: &Path, app_id: Option<u32>) -> AppResult<Game> {
        let exe = if dir.join("x64").is_dir() { dir.join("x64").join("Hades.exe") } else { dir.join("Hades.exe") };
        let new = NewGame {
            title: "Hades".into(),
            exe_path: exe.to_string_lossy().into_owned(),
            install_dir: dir.to_string_lossy().into_owned(),
        };
        Db::open_in_memory()?.run_blocking(|c| {
            let (_, ids) = repo::insert_games(c, &[new], 1)?;
            if let Some(app_id) = app_id {
                repo::set_steam_app_id(c, &ids[0], app_id)?;
            }
            repo::get_game(c, &ids[0])
        })
    }

    #[test]
    fn a_game_steam_removed_is_gone_and_comes_back_with_it() -> AppResult<()> {
        let bench = Bench::new("presence-steam")?;
        assert_eq!(bench.listed(&[]), []);
        assert_eq!(bench.aside(), [Finding::Back], "installed all along");

        fs::remove_file(manifest(&bench.steam))?;
        assert_eq!(bench.listed(&[]), [], "its files are still there");
        assert_eq!(bench.aside(), [], "and nobody installed them");
        fs::remove_dir_all(&bench.game.install_dir)?;
        assert_eq!(bench.listed(&[]), [Finding::Gone]);

        // Steam leaves saves and mods behind.
        fs::create_dir_all(Path::new(&bench.game.install_dir).join("mods"))?;
        assert_eq!(bench.listed(&[]), [Finding::Gone]);
        install(&bench.steam)?;
        assert_eq!((bench.listed(&[]), bench.aside()), (vec![], vec![Finding::Back]));
        bench.clean()
    }

    #[test]
    fn a_game_steam_is_updating_or_whose_drive_is_away_stays() -> AppResult<()> {
        let bench = Bench::new("presence-away")?;
        fs::remove_file(&bench.game.exe_path)?;
        assert_eq!(bench.listed(&[]), [], "the manifest says it is installed");
        // Being written: only its name can be read.
        fs::write(manifest(&bench.steam), b"")?;
        assert_eq!(bench.listed(&[]), []);

        fs::rename(bench.steam.join("steamapps"), bench.steam.join("unplugged"))?;
        assert_eq!(bench.listed(&[]), []);
        assert_eq!(bench.aside(), []);
        bench.clean()
    }

    #[test]
    fn a_game_steam_moved_to_another_library_is_followed() -> AppResult<()> {
        let bench = Bench::new("presence-moved")?;
        uninstall(&bench.steam)?;
        fs::create_dir_all(bench.other.join("steamapps").join("common").join("Hades"))?;
        fs::write(manifest(&bench.other), format!("\"appid\" \"{APP}\" \"installdir\" \"Hades\""))?;
        assert_eq!(bench.listed(&[]), [], "still being copied");

        let dir = install(&bench.other)?;
        let moved = Finding::Moved { install_dir: dir.clone(), exe_path: dir.join("x64").join("Hades.exe") };
        assert_eq!(bench.listed(&[]), std::slice::from_ref(&moved));
        assert_eq!(bench.aside(), [moved]);

        let there = record(&dir, Some(APP))?;
        let both = look(&[bench.game.clone(), there], &[], &HashSet::new(), Some(&bench.steam), &no_store);
        assert_eq!(findings(both), [Finding::Gone], "the user had added it at its new place");
        bench.clean()
    }

    #[test]
    fn other_games_are_gone_only_after_windows_was_asked_to_remove_them() -> AppResult<()> {
        let bench = Bench::new("presence-other")?;
        let dir = bench.base.join("Oyunlar").join("Hades");
        fs::create_dir_all(&dir)?;
        fs::write(dir.join("Hades.exe"), b"game")?;
        let bench = Bench { game: record(&dir, None)?, ..bench };
        let id = bench.game.id.clone();
        assert_eq!(bench.listed(&[&id]), [], "not removed yet");
        fs::remove_dir_all(&dir)?;
        assert_eq!(bench.listed(&[]), [], "renamed by hand, perhaps");
        assert_eq!(bench.listed(&[&id]), [Finding::Gone]);

        let away = Bench { game: Game { exe_path: r"\\?\Volume{0}\Hades.exe".into(), ..bench.game.clone() }, ..bench };
        assert_eq!(away.listed(&[&id]), [], "no such drive now");
        away.clean()
    }
}
