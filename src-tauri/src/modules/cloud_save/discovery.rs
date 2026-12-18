//! Save folders left on disk by games that are not in the library.
//!
//! # Interface
//! - [`scan`] — every manifest entry whose save files exist under the Windows
//!   save roots (`Saved Games`, `AppData\Roaming` / `Local` / `LocalLow`,
//!   `Documents`), except the games and folders the caller excludes. Pure over
//!   [`KnownFolders`]: tests point it at a temporary tree. Blocking.
//! - [`standalone_id`] — the id such a game's saves live under. Derived from
//!   the manifest name, so it is the same after a Windows reinstall.
//! - [`is_standalone`] — whether an id is one of these.
//!
//! An entry is only walked if the first folder below a save root exists, so
//! the ~20 000 manifest entries cost a handful of directory listings. Below a
//! store's own folder (`<root:steam>`, `<root:ubisoft>`; Step 16 F9) that is
//! not enough — `userdata` holds every Steam game's saves — so the first
//! fixed folder after the account wildcard must be there too
//! (`userdata/*/525480`), from one listing of the accounts' folders.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use sha2::{Digest, Sha256};

use super::archive::{self, Collected};
use super::manifest::{IndexedGame, normalize_title};
use super::paths::KnownFolders;

const PREFIX: &str = "sa-";

/// Folders that hold many programs' data: a template that names only one of
/// these is far too broad to be a game's save folder.
const SHARED_FOLDERS: &[&str] =
    &["google", "microsoft", "my games", "nvidia", "packages", "programs", "temp", "unity", "unrealengine", "windows"];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Found {
    pub id: String,
    pub name: String,
    /// The entry's templates that matched files here.
    pub templates: Vec<String>,
}

pub fn standalone_id(name: &str) -> String {
    let digest = Sha256::digest(normalize_title(name).as_bytes());
    let hex: String = digest.iter().take(16).map(|b| format!("{b:02x}")).collect();
    format!("{PREFIX}{hex}")
}

pub fn is_standalone(id: &str) -> bool {
    id.strip_prefix(PREFIX).is_some_and(|hex| hex.len() == 32 && hex.chars().all(|c| c.is_ascii_hexdigit()))
}

/// Lower-cased names of the folders and files directly under each root.
struct Roots {
    roots: Vec<PathBuf>,
    listings: HashMap<PathBuf, HashSet<String>>,
    /// The stores' own folders.
    store_roots: Vec<PathBuf>,
    /// Below a store folder (`…\userdata`): the names in each of its folders, together.
    accounts: HashMap<PathBuf, HashSet<String>>,
}

fn has_glob(part: &str) -> bool {
    part.contains(['*', '?', '['])
}

fn names_in(dir: &Path) -> HashSet<String> {
    std::fs::read_dir(dir).map(|rd| rd.filter_map(Result::ok).map(|e| e.file_name().to_string_lossy().to_lowercase()).collect()).unwrap_or_default()
}

impl Roots {
    fn new(folders: &KnownFolders) -> Self {
        let roots = [
            &folders.saved_games,
            &folders.app_data,
            &folders.local_app_data,
            &folders.local_app_data_low,
            &folders.documents,
        ]
        .into_iter()
        .flatten()
        .cloned()
        .collect();
        let store_roots = [&folders.steam, &folders.ubisoft].into_iter().flatten().cloned().collect();
        Self { roots, listings: HashMap::new(), store_roots, accounts: HashMap::new() }
    }

    /// `base` lies in a store's folder; `rest` is the template after it.
    /// `userdata/*/620/remote`: some account's folder must hold `620`.
    fn in_store_folder(&mut self, root: &Path, base: &Path, rest: &[&str]) -> bool {
        let depth = relative_parts(base, root).map_or(0, |parts| parts.len());
        match rest {
            [wild, next, ..] if depth >= 1 && has_glob(wild) && !has_glob(next) => {
                let names = self.accounts.entry(base.to_path_buf()).or_insert_with(|| {
                    std::fs::read_dir(base)
                        .map(|rd| rd.filter_map(Result::ok).filter(|e| e.file_type().is_ok_and(|t| t.is_dir())).flat_map(|e| names_in(&e.path())).collect())
                        .unwrap_or_default()
                });
                names.contains(&next.to_lowercase())
            }
            // A fixed path two folders deep at least: one game's folder, not `userdata`.
            [] => depth >= 2 && base.is_dir(),
            _ => false,
        }
    }

    /// `true` if `template` points at something specific below a save root
    /// whose first folder exists.
    fn plausible(&mut self, folders: &KnownFolders, template: &str) -> Option<PathBuf> {
        if template.contains(super::paths::INSTALL_DIR) {
            return None;
        }
        let parts: Vec<&str> = template.split('/').collect();
        let fixed = parts.iter().position(|p| has_glob(p)).unwrap_or(parts.len());
        let base = folders.resolve(&parts[..fixed].join("/")).ok()?;
        if let Some(root) = self.store_roots.iter().find(|r| relative_parts(&base, r).is_some()).cloned() {
            return self.in_store_folder(&root, &base, &parts[fixed..]).then_some(base);
        }
        let (root, rest) = self
            .roots
            .iter()
            .filter_map(|r| relative_parts(&base, r).map(|rest| (r.clone(), rest)))
            // The deepest root: LocalLow is not "Local".
            .max_by_key(|(r, _)| r.components().count())?;
        let first = rest.first()?;
        if rest.len() == 1 && SHARED_FOLDERS.contains(&first.as_str()) {
            return None;
        }
        let listing = self.listings.entry(root.clone()).or_insert_with(|| names_in(&root));
        listing.contains(first).then_some(base)
    }
}

/// Lower-cased components of `path` below `base`; `None` if it is not below.
fn relative_parts(path: &Path, base: &Path) -> Option<Vec<String>> {
    let lower = |p: &Path| -> Vec<String> {
        p.components().map(|c| c.as_os_str().to_string_lossy().to_lowercase()).collect()
    };
    let (path, base) = (lower(path), lower(base));
    path.strip_prefix(base.as_slice()).map(<[String]>::to_vec)
}

fn file_key(collected: &Collected) -> Vec<String> {
    let mut files: Vec<String> = collected.files.iter().map(|f| f.abs.to_string_lossy().to_lowercase()).collect();
    files.sort();
    files
}

/// `known_names` are normalized titles to leave out; `known_dirs` are save
/// folders already covered by a library game.
pub fn scan(
    games: &[IndexedGame],
    folders: &KnownFolders,
    known_names: &HashSet<String>,
    known_dirs: &[PathBuf],
) -> Vec<Found> {
    let mut roots = Roots::new(folders);
    // Shortest name first: of several entries with the same files, keep the base game.
    let mut ordered: Vec<&IndexedGame> = games.iter().collect();
    ordered.sort_by(|a, b| a.name.len().cmp(&b.name.len()).then(a.name.cmp(&b.name)));
    let mut seen = HashSet::new();
    let mut found = Vec::new();
    for game in ordered {
        if known_names.contains(&normalize_title(&game.name)) {
            continue;
        }
        let templates: Vec<String> = game
            .paths
            .iter()
            .filter(|t| {
                roots
                    .plausible(folders, t)
                    .is_some_and(|base| !known_dirs.iter().any(|dir| relative_parts(&base, dir).is_some()))
            })
            .cloned()
            .collect();
        if templates.is_empty() {
            continue;
        }
        // A folder that is too big to back up is not offered.
        let Ok(collected) = archive::collect(folders, &templates) else { continue };
        if collected.files.is_empty() || !seen.insert(file_key(&collected)) {
            continue;
        }
        found.push(Found { id: standalone_id(&game.name), name: game.name.clone(), templates });
    }
    found.sort_by_key(|f| f.name.to_lowercase());
    found
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::error::AppResult;

    struct Tree {
        root: PathBuf,
        folders: KnownFolders,
    }

    impl Tree {
        fn new() -> AppResult<Self> {
            let root = std::env::temp_dir().join(format!("vanta-disc-{}", uuid::Uuid::new_v4()));
            let folders = KnownFolders {
                app_data: Some(root.join("AppData/Roaming")),
                local_app_data: Some(root.join("AppData/Local")),
                local_app_data_low: Some(root.join("AppData/LocalLow")),
                documents: Some(root.join("Documents")),
                saved_games: Some(root.join("Saved Games")),
                user_profile: Some(root.clone()),
                steam: Some(root.join("Steam")),
                ubisoft: Some(root.join("Ubisoft Game Launcher")),
                ..KnownFolders::default()
            };
            std::fs::create_dir_all(&root)?;
            Ok(Self { root, folders })
        }

        fn file(&self, rel: &str) -> AppResult<()> {
            let path = self.root.join(rel);
            if let Some(dir) = path.parent() {
                std::fs::create_dir_all(dir)?;
            }
            Ok(std::fs::write(path, b"save")?)
        }

        fn names(&self, games: &[IndexedGame], known: &[&str], dirs: &[&str]) -> Vec<String> {
            let known = known.iter().map(|n| normalize_title(n)).collect();
            let dirs: Vec<PathBuf> = dirs.iter().map(|d| self.root.join(d)).collect();
            scan(games, &self.folders, &known, &dirs).into_iter().map(|f| f.name).collect()
        }
    }

    impl Drop for Tree {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.root);
        }
    }

    fn entry(name: &str, path: &str) -> IndexedGame {
        IndexedGame { steam_id: None, name: name.into(), paths: vec![path.into()] }
    }

    fn manifest() -> Vec<IndexedGame> {
        vec![
            entry("Kingdom Come: Deliverance II", "%USERPROFILE%/Saved Games/kingdomcome2/saves"),
            entry("Roaming Game", "%APPDATA%/RoamingGame/*.sav"),
            entry("Low Game", "%LOCALAPPDATALOW%/Studio/LowGame"),
            entry("Not Installed Ever", "%APPDATA%/Nothing"),
            entry("Portable Game", "<install_dir>/save"),
            entry("Too Broad", "%DOCUMENTS%/My Games"),
        ]
    }

    #[test]
    fn finds_saves_under_the_windows_save_roots() -> AppResult<()> {
        let tree = Tree::new()?;
        tree.file("Saved Games/kingdomcome2/saves/playline0/a.whs")?;
        tree.file("AppData/Roaming/RoamingGame/slot1.sav")?;
        tree.file("AppData/LocalLow/Studio/LowGame/profile.dat")?;
        tree.file("Documents/My Games/Something/x.dat")?;
        assert_eq!(tree.names(&manifest(), &[], &[]), ["Kingdom Come: Deliverance II", "Low Game", "Roaming Game"]);
        Ok(())
    }

    #[test]
    fn saves_in_a_stores_own_folder_are_found_only_for_their_game() -> AppResult<()> {
        let tree = Tree::new()?;
        tree.file("Steam/userdata/123/525480/remote/x.sav")?;
        tree.file("Steam/userdata/456/7/remote/other.sav")?;
        tree.file("Ubisoft Game Launcher/savegames/u-1/2052/1.save")?;
        let games = [
            entry("Hades Steam", "<root:steam>/userdata/*/525480/remote"),
            entry("Not Played", "<root:steam>/userdata/*/999/remote"),
            entry("Whole Userdata", "<root:steam>/userdata"),
            entry("Ubi Game", "<root:ubisoft>/savegames/*/2052"),
            entry("Ubi Other", "<root:ubisoft>/savegames/*/13504"),
        ];
        assert_eq!(tree.names(&games, &[], &[]), ["Hades Steam", "Ubi Game"]);
        Ok(())
    }

    #[test]
    fn an_empty_folder_is_not_a_save() -> AppResult<()> {
        let tree = Tree::new()?;
        std::fs::create_dir_all(tree.root.join("Saved Games/kingdomcome2/saves"))?;
        tree.file("AppData/Roaming/RoamingGame/readme.txt")?;
        assert!(tree.names(&manifest(), &[], &[]).is_empty());
        Ok(())
    }

    #[test]
    fn library_games_and_their_folders_are_left_out() -> AppResult<()> {
        let tree = Tree::new()?;
        tree.file("Saved Games/kingdomcome2/saves/a.whs")?;
        tree.file("AppData/Roaming/RoamingGame/slot1.sav")?;
        let names = tree.names(&manifest(), &["kingdom come deliverance 2"], &["AppData/Roaming/RoamingGame"]);
        assert!(names.is_empty(), "{names:?}");
        Ok(())
    }

    #[test]
    fn entries_sharing_the_same_files_are_listed_once() -> AppResult<()> {
        let tree = Tree::new()?;
        tree.file("AppData/Roaming/Shared/a.sav")?;
        let games = [entry("Game Demo", "%APPDATA%/Shared"), entry("Game", "%APPDATA%/Shared")];
        assert_eq!(tree.names(&games, &[], &[]), ["Game"]);
        Ok(())
    }

    #[test]
    fn the_id_survives_a_reinstall_and_only_it_is_standalone() {
        let id = standalone_id("Kingdom Come: Deliverance II");
        assert_eq!(id, standalone_id("Kingdom Come Deliverance 2"));
        assert!(is_standalone(&id));
        assert!(!is_standalone("0f8fad5b-d9cb-469f-a165-70867728950e"));
        assert!(!is_standalone("sa-../../x"));
    }
}
