//! What a Steam library on disk says about an installed game.
//!
//! # Interface
//! - [`in_steam_library`] — is this folder a game under `steamapps\common`?
//! - [`place_of`] — where in which library it is (`core::store_roots`).
//! - [`app_id_for`] — the app id from the `appmanifest_*.acf` whose
//!   `installdir` is that folder (reads the disk: call off the runtime).
//! - [`libraries`], [`apps_in`] — Steam's libraries and the games installed
//!   in one of them (Steam's own folder: `core::store_roots::steam_root`).
//! - [`last_played`] — when Steam says its games were last played.
//! - [`run_url`], [`uninstall_url`] — the protocol links that ask Steam to
//!   start or to remove it (Steam asks the user itself before it removes).

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::LazyLock;

use regex::Regex;

use super::tracker::normalize_path;
pub use crate::core::store_roots::{Place, place_of};

const MAX_MANIFEST_BYTES: u64 = 1024 * 1024;

/// Is this folder a game under `steamapps\common`?
pub fn in_steam_library(install_dir: &str) -> bool {
    place_of(Path::new(install_dir)).is_some()
}

/// What an `appmanifest_*.acf` says about its game.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Manifest {
    id: u32,
    folder: String,
    name: Option<String>,
    size: Option<u64>,
    last_played: Option<i64>,
}

/// `(appid, installdir)` of an `appmanifest_*.acf`.
#[cfg(test)]
fn parse_manifest(text: &str) -> Option<(u32, String)> {
    read_manifest(text).map(|m| (m.id, m.folder))
}

fn read_manifest(text: &str) -> Option<Manifest> {
    static FIELD: LazyLock<Option<Regex>> =
        LazyLock::new(|| Regex::new(r#"(?i)"(appid|installdir|name|SizeOnDisk|LastPlayed)"\s+"((?:[^"\\]|\\.)*)""#).ok());
    let (mut app_id, mut folder, mut name, mut size, mut last_played) = (None, None, None, None, None);
    for found in FIELD.as_ref()?.captures_iter(text) {
        let value = &found[2];
        match found[1].to_ascii_lowercase().as_str() {
            "appid" => app_id = app_id.or_else(|| value.parse::<u32>().ok().filter(|id| *id > 0)),
            "installdir" => folder = folder.or_else(|| Some(value.replace("\\\\", "\\"))),
            "name" => name = name.or_else(|| Some(value.replace("\\\"", "\"")).filter(|n| !n.trim().is_empty())),
            // Valve documents this one nowhere; `0`: not played yet.
            "lastplayed" => last_played = last_played.or_else(|| value.parse::<i64>().ok().filter(|at| *at > 0)),
            _ => size = size.or_else(|| value.parse::<u64>().ok()),
        }
    }
    Some(Manifest { id: app_id?, folder: folder.filter(|f| !f.is_empty())?, name, size, last_played })
}

/// A game Steam has installed (or is installing).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct App {
    pub id: u32,
    /// Under `common`; `None` while the manifest cannot be read (Steam may be
    /// writing it right now).
    pub folder: Option<String>,
    /// The name Steam shows, when the manifest could be read.
    pub name: Option<String>,
    /// `SizeOnDisk`, bytes.
    pub size: Option<u64>,
    /// `LastPlayed`, unix seconds; `None`: not played, or the key is not there.
    pub last_played: Option<i64>,
}

/// `None` when the library cannot be read, which is not an empty one.
pub fn apps_in(steamapps: &Path) -> Option<Vec<App>> {
    let mut apps = Vec::new();
    for entry in std::fs::read_dir(steamapps).ok()? {
        let entry = entry.ok()?;
        let name = entry.file_name().to_string_lossy().to_ascii_lowercase();
        let Some(named) = name.strip_prefix("appmanifest_").and_then(|rest| rest.strip_suffix(".acf")) else { continue };
        let readable = entry.metadata().is_ok_and(|meta| meta.len() <= MAX_MANIFEST_BYTES);
        let read = readable.then(|| std::fs::read_to_string(entry.path()).ok()).flatten().and_then(|text| read_manifest(&text));
        match (read, named.parse()) {
            (Some(Manifest { id, folder, name, size, last_played }), _) => apps.push(App { id, folder: Some(folder), name, size, last_played }),
            (None, Ok(id)) => apps.push(App { id, folder: None, name: None, size: None, last_played: None }),
            (None, Err(_)) => {}
        }
    }
    Some(apps)
}

/// The `steamapps` folder of every library Steam knows, its own first. Steam
/// lists its own as well: read once, spelled as Steam does.
pub fn libraries(root: &Path) -> Vec<PathBuf> {
    static PATH: LazyLock<Option<Regex>> = LazyLock::new(|| Regex::new(r#"(?i)"path"\s+"((?:[^"\\]|\\.)*)""#).ok());
    let own = root.join("steamapps");
    let listed = std::fs::read_to_string(own.join("libraryfolders.vdf")).unwrap_or_default();
    let mut all = vec![own];
    if let Some(path) = PATH.as_ref() {
        for found in path.captures_iter(&listed) {
            let library = PathBuf::from(found[1].replace("\\\\", "\\")).join("steamapps");
            let key = normalize_path(&library.to_string_lossy());
            match all.iter_mut().find(|known| normalize_path(&known.to_string_lossy()) == key) {
                Some(known) => *known = library,
                None => all.push(library),
            }
        }
    }
    all
}

pub fn app_id_for(install_dir: &Path) -> Option<u32> {
    let Place { steamapps, folder, .. } = place_of(install_dir)?;
    let folder = folder.to_lowercase();
    apps_in(steamapps)?.into_iter().find(|app| app.folder.as_ref().is_some_and(|f| f.to_lowercase() == folder)).map(|app| app.id)
}

/// When Steam says each of `games` (id, folder) was last played, in unix
/// seconds. A game outside a Steam library or without a date is left out.
/// Every library is read once (the disk: call off the runtime).
pub fn last_played<'a>(games: impl IntoIterator<Item = (&'a str, &'a str)>) -> Vec<(String, i64)> {
    let mut read: HashMap<&Path, Vec<App>> = HashMap::new();
    let mut dates = Vec::new();
    for (id, install_dir) in games {
        let Some(Place { steamapps, folder, .. }) = place_of(Path::new(install_dir)) else { continue };
        let folder = folder.to_lowercase();
        let apps = read.entry(steamapps).or_insert_with(|| apps_in(steamapps).unwrap_or_default());
        let app = apps.iter().find(|app| app.folder.as_ref().is_some_and(|f| f.to_lowercase() == folder));
        if let Some(at) = app.and_then(|app| app.last_played) {
            dates.push((id.to_owned(), at));
        }
    }
    dates
}

/// Only a number ever reaches the protocol handler.
pub fn run_url(app_id: u32) -> String {
    format!("steam://rungameid/{app_id}")
}

pub fn uninstall_url(app_id: u32) -> String {
    format!("steam://uninstall/{app_id}")
}

#[cfg(test)]
mod tests {
    use super::*;

    const ACF: &str = "\"AppState\"\n{\n\t\"appid\"\t\t\"2868840\"\n\t\"Universe\"\t\t\"1\"\n\t\"name\"\t\t\"Slay the Spire 2\"\n\t\"installdir\"\t\t\"Slay the Spire 2\"\n}\n";

    #[test]
    fn a_manifest_gives_its_app_id_and_folder() {
        assert_eq!(parse_manifest(ACF), Some((2_868_840, "Slay the Spire 2".into())));
        let full = read_manifest(&ACF.replace("}\n", "\t\"SizeOnDisk\"\t\t\"1048576\"\n}\n"));
        assert_eq!(full.as_ref().and_then(|m| m.name.as_deref()), Some("Slay the Spire 2"));
        assert_eq!(full.and_then(|m| m.size), Some(1_048_576));
        for broken in ["", "\"appid\" \"0\" \"installdir\" \"x\"", "\"appid\" \"12\"", "\"appid\" \"a\" \"installdir\" \"x\""] {
            assert_eq!(parse_manifest(broken), None, "{broken}");
        }
    }

    #[test]
    fn a_manifest_says_when_the_game_was_last_played() {
        let with = |line: &str| read_manifest(&ACF.replace("}\n", &format!("{line}}}\n"))).and_then(|m| m.last_played);
        assert_eq!(with("\t\"LastPlayed\"\t\t\"1766400000\"\n"), Some(1_766_400_000));
        assert_eq!(with(""), None, "no such key");
        for never in ["0", "", "-5", "soon"] {
            assert_eq!(with(&format!("\t\"LastPlayed\"\t\t\"{never}\"\n")), None, "{never}");
        }
    }

    #[test]
    fn games_in_a_steam_library_get_the_date_of_their_manifest() -> std::io::Result<()> {
        let root = std::env::temp_dir().join(format!("vanta-steam-{}", uuid::Uuid::new_v4()));
        let steamapps = root.join("steamapps");
        std::fs::create_dir_all(&steamapps)?;
        for (app, folder, played) in [(1, "Hades", "1766400000"), (2, "Celeste", "0")] {
            let text = format!("\"appid\" \"{app}\" \"installdir\" \"{folder}\" \"LastPlayed\" \"{played}\"");
            std::fs::write(steamapps.join(format!("appmanifest_{app}.acf")), text)?;
        }
        let dir = |folder: &str| steamapps.join("common").join(folder).to_string_lossy().into_owned();
        let games = [("a", dir("hades")), ("b", dir("Celeste")), ("c", dir("Gone")), ("d", r"D:\Games\Hades".to_owned())];
        let dates = last_played(games.iter().map(|(id, dir)| (*id, dir.as_str())));
        assert_eq!(dates, [("a".to_owned(), 1_766_400_000)]);
        std::fs::remove_dir_all(&root)
    }

    #[test]
    fn steam_folders_are_recognised() {
        assert!(in_steam_library(r"D:\SteamLibrary\steamapps\common\Hades"));
        assert!(in_steam_library(r"C:\Program Files (x86)\Steam\SteamApps\Common\Hades\x64"));
        assert!(!in_steam_library(r"D:\SteamLibrary\steamapps\common"));
        assert!(!in_steam_library(r"D:\Games\common\Hades"));
    }

    #[test]
    fn the_app_id_comes_from_the_manifest_naming_the_folder() -> std::io::Result<()> {
        let root = std::env::temp_dir().join(format!("vanta-steam-{}", uuid::Uuid::new_v4()));
        let steamapps = root.join("steamapps");
        let game = steamapps.join("common").join("Slay the Spire 2").join("bin");
        std::fs::create_dir_all(&game)?;
        std::fs::write(steamapps.join("appmanifest_1.acf"), "\"appid\" \"1\" \"installdir\" \"Other\"")?;
        std::fs::write(steamapps.join("appmanifest_2868840.acf"), ACF)?;
        assert_eq!(app_id_for(&game), Some(2_868_840));
        assert_eq!(app_id_for(&steamapps.join("common").join("Missing")), None);
        assert_eq!(app_id_for(&root), None);

        std::fs::write(steamapps.join("appmanifest_7.acf"), "")?;
        let mut apps = apps_in(&steamapps).unwrap_or_default();
        apps.sort_by_key(|app| app.id);
        let folders: Vec<_> = apps.iter().map(|app| (app.id, app.folder.as_deref())).collect();
        assert_eq!(folders, [(1, Some("Other")), (7, None), (2_868_840, Some("Slay the Spire 2"))], "one being written still counts");
        assert_eq!(apps_in(&root.join("away")), None);

        assert_eq!(libraries(&root), std::slice::from_ref(&steamapps));
        std::fs::write(steamapps.join("libraryfolders.vdf"), "\"1\"\n{\n\t\"path\"\t\t\"D:\\\\SteamLibrary\"\n\t\"apps\"\n\t{\n\t\t\"620\"\t\t\"1\"\n\t}\n}")?;
        assert_eq!(libraries(&root), [steamapps.clone(), PathBuf::from(r"D:\SteamLibrary\steamapps")]);

        // Steam lists its own folder as well; the registry names it in lower case.
        let escaped = root.to_string_lossy().replace('\\', "\\\\");
        std::fs::write(steamapps.join("libraryfolders.vdf"), format!("\"0\"\n{{\n\"path\" \"{escaped}\"\n}}\n\"1\"\n{{\n\"path\" \"D:\\\\SteamLibrary\"\n}}"))?;
        let named = PathBuf::from(root.to_string_lossy().to_lowercase().replace('\\', "/"));
        assert_eq!(libraries(&named), [steamapps, PathBuf::from(r"D:\SteamLibrary\steamapps")], "read once, spelled as Steam does");
        std::fs::remove_dir_all(&root)
    }

    #[test]
    fn the_links_are_the_number_only() {
        assert_eq!(run_url(620), "steam://rungameid/620");
        assert_eq!(uninstall_url(620), "steam://uninstall/620");
    }
}
