//! Where the game stores keep their own folders on this PC (Step 16 F1 + F9).
//!
//! # Interface
//! - [`steam_root`] — `HKCU\Software\Valve\Steam\SteamPath`: Steam's own
//!   folder (its first library, `userdata`).
//! - [`ubisoft_root`] — `HKLM\SOFTWARE\Ubisoft\Launcher\InstallDir` (the
//!   32-bit view first): Ubisoft Connect's folder (`games`, `savegames`).
//!
//! Read-only, no admin rights. `library` (store games) and `cloud_save`
//! (`<root:steam>`, `<root:ubisoft>` save templates) both read them here, so
//! neither imports the other. A value that is missing or not absolute is
//! `None`: a template that needs it is then not resolved, never guessed.

use std::path::PathBuf;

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
    fn registry_paths_become_plain_absolute_folders() {
        assert_eq!(absolute("c:/program files (x86)/steam"), Some(PathBuf::from(r"c:\program files (x86)\steam")));
        assert_eq!(absolute(r"C:\Program Files (x86)\Ubisoft\Ubisoft Game Launcher\"), Some(PathBuf::from(r"C:\Program Files (x86)\Ubisoft\Ubisoft Game Launcher")));
        assert_eq!(absolute("D:/"), Some(PathBuf::from(r"D:\")));
        for bad in ["", "Steam", r"..\Steam", "   "] {
            assert_eq!(absolute(bad), None, "{bad}");
        }
    }
}
