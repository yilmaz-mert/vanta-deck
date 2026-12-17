//! What a Steam library on disk says about an installed game.
//!
//! # Interface
//! - [`in_steam_library`] — is this folder a game under `steamapps\common`?
//! - [`app_id_for`] — the app id from the `appmanifest_*.acf` whose
//!   `installdir` is that folder (reads the disk: call off the runtime).
//! - [`run_url`], [`uninstall_url`] — the protocol links that ask Steam to
//!   start or to remove it (Steam asks the user itself before it removes).

use std::path::Path;
use std::sync::LazyLock;

use regex::Regex;

const MAX_MANIFEST_BYTES: u64 = 1024 * 1024;

/// The `steamapps` folder and the game's folder name under `common`.
fn locate(install_dir: &Path) -> Option<(&Path, String)> {
    let named = |p: &Path, name: &str| p.file_name().is_some_and(|f| f.eq_ignore_ascii_case(name));
    install_dir.ancestors().find_map(|dir| {
        let common = dir.parent().filter(|p| named(p, "common"))?;
        let steamapps = common.parent().filter(|p| named(p, "steamapps"))?;
        Some((steamapps, dir.file_name()?.to_string_lossy().into_owned()))
    })
}

pub fn in_steam_library(install_dir: &str) -> bool {
    locate(Path::new(install_dir)).is_some()
}

/// `(appid, installdir)` of an `appmanifest_*.acf`.
fn parse_manifest(text: &str) -> Option<(u32, String)> {
    static FIELD: LazyLock<Option<Regex>> =
        LazyLock::new(|| Regex::new(r#"(?i)"(appid|installdir)"\s+"((?:[^"\\]|\\.)*)""#).ok());
    let (mut app_id, mut folder) = (None, None);
    for found in FIELD.as_ref()?.captures_iter(text) {
        let value = &found[2];
        if found[1].eq_ignore_ascii_case("appid") {
            app_id = app_id.or_else(|| value.parse::<u32>().ok().filter(|id| *id > 0));
        } else {
            folder = folder.or_else(|| Some(value.replace("\\\\", "\\")));
        }
    }
    Some((app_id?, folder.filter(|f| !f.is_empty())?))
}

pub fn app_id_for(install_dir: &Path) -> Option<u32> {
    let (steamapps, folder) = locate(install_dir)?;
    let folder = folder.to_lowercase();
    std::fs::read_dir(steamapps).ok()?.flatten().find_map(|entry| {
        let name = entry.file_name().to_string_lossy().to_ascii_lowercase();
        if !name.starts_with("appmanifest_") || !name.ends_with(".acf") {
            return None;
        }
        if entry.metadata().ok()?.len() > MAX_MANIFEST_BYTES {
            return None;
        }
        let (app_id, installdir) = parse_manifest(&std::fs::read_to_string(entry.path()).ok()?)?;
        (installdir.to_lowercase() == folder).then_some(app_id)
    })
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
        for broken in ["", "\"appid\" \"0\" \"installdir\" \"x\"", "\"appid\" \"12\"", "\"appid\" \"a\" \"installdir\" \"x\""] {
            assert_eq!(parse_manifest(broken), None, "{broken}");
        }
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
        std::fs::remove_dir_all(&root)
    }

    #[test]
    fn the_links_are_the_number_only() {
        assert_eq!(run_url(620), "steam://rungameid/620");
        assert_eq!(uninstall_url(620), "steam://uninstall/620");
    }
}
