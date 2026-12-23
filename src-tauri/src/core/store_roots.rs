//! Where the game stores keep their own folders on this PC (Step 16 F1 + F9).
//!
//! # Interface
//! - [`steam_root`] — `HKCU\Software\Valve\Steam\SteamPath`: Steam's own
//!   folder (its first library, `userdata`).
//! - [`ubisoft_root`] — `HKLM\SOFTWARE\Ubisoft\Launcher\InstallDir` (the
//!   32-bit view first): Ubisoft Connect's folder (`games`, `savegames`).
//! - [`place_of`] — where in a Steam library a folder is (its path alone):
//!   what Steam did not install must not go there (`library`, `torrent`).
//! - [`steam_mark`] — which Steam app counts the time played in a copy.
//!
//! Read-only, no admin rights. `library` (store games) and `cloud_save`
//! (`<root:steam>`, `<root:ubisoft>` save templates) both read them here, so
//! neither imports the other. A value that is missing or not absolute is
//! `None`: a template that needs it is then not resolved, never guessed.

use std::path::{Path, PathBuf};

use winreg::RegKey;
use winreg::enums::{HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, KEY_READ};

/// Steam's own folder.
pub fn steam_root() -> Option<PathBuf> {
    let key = RegKey::predef(HKEY_CURRENT_USER).open_subkey_with_flags(r"Software\Valve\Steam", KEY_READ).ok()?;
    let path: String = key.get_value("SteamPath").ok()?;
    absolute(&path)
}

/// Ubisoft Connect's own folder.
pub fn ubisoft_root() -> Option<PathBuf> {
    let machine = RegKey::predef(HKEY_LOCAL_MACHINE);
    [r"SOFTWARE\WOW6432Node\Ubisoft\Launcher", r"SOFTWARE\Ubisoft\Launcher"].into_iter().find_map(|path| {
        let key = machine.open_subkey_with_flags(path, KEY_READ).ok()?;
        let dir: String = key.get_value("InstallDir").ok()?;
        absolute(&dir)
    })
}

/// A game's folder in a Steam library.
pub struct Place<'a> {
    pub steamapps: &'a Path,
    /// `steamapps\common\<folder>`; the game's record may point deeper.
    pub dir: &'a Path,
    pub folder: String,
}

pub fn place_of(install_dir: &Path) -> Option<Place<'_>> {
    let named = |p: &Path, name: &str| p.file_name().is_some_and(|f| f.eq_ignore_ascii_case(name));
    install_dir.ancestors().find_map(|dir| {
        let common = dir.parent().filter(|p| named(p, "common"))?;
        let steamapps = common.parent().filter(|p| named(p, "steamapps"))?;
        Some(Place { steamapps, dir, folder: dir.file_name()?.to_string_lossy().into_owned() })
    })
}

/// Which Steam app counts what is played in this copy: 0 = none, `None` = its
/// app id is not known yet. `store` and `app` are the columns of `games`
/// (Steam's own games have no `store` there).
pub fn steam_mark(store: Option<&str>, app: Option<u32>, install_dir: &str) -> Option<u32> {
    match (store, app) {
        (Some(store), _) if store != "steam" => Some(0),
        (_, Some(app)) => Some(app),
        _ if place_of(Path::new(install_dir)).is_some() => None,
        _ => Some(0),
    }
}

/// `C:/Program Files (x86)/Steam/` → `C:\Program Files (x86)\Steam`.
pub fn absolute(raw: &str) -> Option<PathBuf> {
    let cleaned = raw.trim().replace('/', "\\");
    let cleaned = cleaned.trim_end_matches('\\');
    // `C:` alone would be the drive's current folder.
    let cleaned = if cleaned.len() == 2 && cleaned.ends_with(':') { format!("{cleaned}\\") } else { cleaned.to_owned() };
    Some(PathBuf::from(cleaned)).filter(|p| p.is_absolute())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_copy_says_which_steam_app_counts_it() {
        let steam = r"D:\S\steamapps\common\Hades";
        assert_eq!(steam_mark(None, Some(1_145_360), steam), Some(1_145_360));
        assert_eq!(steam_mark(None, Some(1_145_360), r"D:\Hades"), Some(1_145_360), "the id says it, wherever the folder is");
        assert_eq!(steam_mark(None, None, steam), None, "Steam's, but which one is not known yet");
        assert_eq!(steam_mark(None, None, r"D:\Games\Hades"), Some(0));
        assert_eq!(steam_mark(Some("epic"), Some(1_145_360), steam), Some(0), "another store's");
    }

    #[test]
    fn registry_paths_become_plain_absolute_folders() {
        assert_eq!(absolute("c:/program files (x86)/steam"), Some(PathBuf::from(r"c:\program files (x86)\steam")));
        assert_eq!(absolute(r"C:\Program Files (x86)\Ubisoft\Ubisoft Game Launcher\"), Some(PathBuf::from(r"C:\Program Files (x86)\Ubisoft\Ubisoft Game Launcher")));
        assert_eq!(absolute("D:/"), Some(PathBuf::from(r"D:\")));
        for bad in ["", "Steam", r"..\Steam", "   "] {
            assert_eq!(absolute(bad), None, "{bad}");
        }
    }
}
