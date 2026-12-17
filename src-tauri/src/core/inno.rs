//! What an installer left behind for removing a program again: its Windows
//! uninstall entry and, for Inno Setup, the uninstaller in the folder.
//!
//! # Interface
//! - [`inno_record`]: the components an Inno installer wrote down for the
//!   folder it installed into.
//! - [`uninstaller_in`]: the Inno uninstaller (`unins000.exe`) of a folder.
//! - [`is_listed`]: some installer registered this folder with Windows
//!   (Settings → Installed apps), Inno or not.
//! - [`same_folder`]: two spellings of one folder.
//!
//! Read-only: the registry is only opened for reading, nothing is started.
//! All blocking.

use std::fs;
use std::path::{Path, PathBuf};

use winreg::RegKey;
use winreg::enums::{HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, KEY_READ};

use super::links::is_link;

/// Where DODI's installers keep their uninstaller, inside the game's folder.
pub const UNINSTALL_DIR: &str = "Uninstall";
const APP_PATH: &str = "Inno Setup: App Path";

/// Components an Inno installer recorded in its uninstall entry.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct InnoRecord {
    pub selected: Vec<String>,
    pub deselected: Vec<String>,
}

/// Inno's comma-separated list value, empty parts dropped.
fn split_list(value: &str) -> Vec<String> {
    value.split(',').map(str::trim).filter(|part| !part.is_empty()).map(str::to_owned).collect()
}

/// The same folder, written either way (case, quotes, trailing `\`).
pub fn same_folder(a: &str, b: &str) -> bool {
    let clean = |p: &str| p.trim().trim_matches('"').trim_end_matches(['\\', '/']).to_lowercase();
    clean(a) == clean(b)
}

/// The first uninstall entry `pick` answers for: the 32- and 64-bit views and
/// the per-user one.
fn find_entry<T>(pick: impl Fn(&str, &RegKey) -> Option<T>) -> Option<T> {
    const UNINSTALL: &str = r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall";
    const UNINSTALL_32: &str = r"SOFTWARE\WOW6432Node\Microsoft\Windows\CurrentVersion\Uninstall";
    let roots = [(HKEY_LOCAL_MACHINE, UNINSTALL_32), (HKEY_LOCAL_MACHINE, UNINSTALL), (HKEY_CURRENT_USER, UNINSTALL)];
    roots.into_iter().find_map(|(root, path)| {
        let list = RegKey::predef(root).open_subkey_with_flags(path, KEY_READ).ok()?;
        list.enum_keys().filter_map(Result::ok).find_map(|name| pick(&name, &list.open_subkey_with_flags(&name, KEY_READ).ok()?))
    })
}

/// The uninstall entry (`…\Uninstall\*_is1`) an Inno installer wrote for `target`.
pub fn inno_record(target: &Path) -> Option<InnoRecord> {
    let target = target.to_string_lossy();
    find_entry(|name, key| {
        if !name.to_ascii_lowercase().ends_with("_is1") || !same_folder(&key.get_value::<String, _>(APP_PATH).ok()?, &target) {
            return None;
        }
        let read = |value: &str| key.get_value::<String, _>(value).map(|v| split_list(&v)).unwrap_or_default();
        Some(InnoRecord { selected: read("Inno Setup: Selected Components"), deselected: read("Inno Setup: Deselected Components") })
    })
}

/// Whether some installer told Windows it installed into exactly this folder.
pub fn is_listed(folder: &Path) -> bool {
    let folder = folder.to_string_lossy();
    find_entry(|_, key| {
        let names = |value: &str| key.get_value::<String, _>(value).is_ok_and(|dir| same_folder(&dir, &folder));
        // Without a command there is nothing Windows could run.
        (key.get_value::<String, _>("UninstallString").is_ok() && (names("InstallLocation") || names(APP_PATH))).then_some(())
    })
    .is_some()
}

/// The Inno uninstaller of `folder`: `unins*.exe` in it or in its `Uninstall`
/// folder, with the log next to it that it cannot work without. Never a link.
pub fn uninstaller_in(folder: &Path) -> Option<PathBuf> {
    let files = |dir: &Path| -> Vec<PathBuf> {
        let Ok(read) = fs::read_dir(dir) else { return Vec::new() };
        let mut found: Vec<PathBuf> =
            read.filter_map(Result::ok).filter(|e| e.metadata().is_ok_and(|m| m.is_file() && !is_link(&m))).map(|e| e.path()).collect();
        found.sort();
        found
    };
    let own = |path: &Path| {
        let name = path.file_name().map(|n| n.to_string_lossy().to_ascii_lowercase()).unwrap_or_default();
        name.starts_with("unins") && name.ends_with(".exe") && path.with_extension("dat").is_file()
    };
    let below = folder.join(UNINSTALL_DIR);
    let below = if fs::symlink_metadata(&below).is_ok_and(|m| m.is_dir() && !is_link(&m)) { files(&below) } else { Vec::new() };
    files(folder).into_iter().chain(below).find(|path| own(path))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::error::AppResult;
    use crate::core::test_support::{junction, scratch};

    #[test]
    fn a_folder_is_the_same_however_it_is_written() {
        assert!(same_folder(r"D:\Games\Phonopolis\", r"d:\games\phonopolis"));
        assert!(same_folder("\"D:\\Games\\Phonopolis\"", r"D:\Games\Phonopolis"));
        assert!(!same_folder(r"D:\Games\Phonopolis 2", r"D:\Games\Phonopolis"));
    }

    #[test]
    fn component_lists_are_split_without_empty_parts() {
        assert_eq!(split_list("main, lang\\en,,"), ["main", "lang\\en"]);
        assert!(split_list("").is_empty());
    }

    #[test]
    fn an_uninstaller_counts_only_with_its_log() -> AppResult<()> {
        let dir = scratch("inno-unins")?;
        assert_eq!(uninstaller_in(&dir), None);
        fs::write(dir.join("unins000.exe"), b"x")?;
        assert_eq!(uninstaller_in(&dir), None, "without its log it can remove nothing");
        fs::write(dir.join("unins000.dat"), b"x")?;
        assert_eq!(uninstaller_in(&dir), Some(dir.join("unins000.exe")));
        fs::remove_file(dir.join("unins000.exe"))?;

        // DODI keeps it one folder down.
        let below = dir.join("uninstall");
        fs::create_dir(&below)?;
        fs::write(below.join("Unins001.EXE"), b"x")?;
        fs::write(below.join("Unins001.dat"), b"x")?;
        assert_eq!(uninstaller_in(&dir), Some(dir.join(UNINSTALL_DIR).join("Unins001.EXE")));

        // Never through a link: it would be another folder's uninstaller.
        let linked = scratch("inno-linked")?;
        junction(&linked.join("Uninstall"), &below)?;
        assert_eq!(uninstaller_in(&linked), None);
        fs::remove_dir(linked.join("Uninstall"))?;
        fs::remove_dir_all(linked)?;
        fs::remove_dir_all(dir)?;
        Ok(())
    }

    #[test]
    fn a_folder_nobody_installed_into_has_no_entry() -> AppResult<()> {
        let dir = scratch("inno-none")?;
        assert!(inno_record(&dir).is_none() && !is_listed(&dir));
        fs::remove_dir_all(dir)?;
        Ok(())
    }
}
