//! The stores' own records on this PC: registry keys and a few folders.
//! Read-only — there is no method that writes, starts or asks a store.
//!
//! A trait because the tests are a real second reader: they describe a PC
//! with a store that this one does not have (Epic, GOG, Xbox games), with a
//! registry in memory and files in a temporary folder.

use std::path::{Path, PathBuf};

use winreg::RegKey;
use winreg::enums::{HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, KEY_READ};

use crate::core::store_roots;

/// The two registry hives the stores write to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Hive {
    Machine,
    User,
}

pub trait Records {
    /// The names under a key; `None` when there is no such key.
    fn subkeys(&self, hive: Hive, path: &str) -> Option<Vec<String>>;
    /// A string value; `None` when the key or the value is missing.
    fn value(&self, hive: Hive, path: &str, name: &str) -> Option<String>;
    /// `%ProgramData%`.
    fn program_data(&self) -> Option<PathBuf>;
    /// The fixed drives' roots (`C:\`, `D:\`…), where Xbox keeps `.GamingRoot`.
    fn drive_roots(&self) -> Vec<PathBuf>;
    /// Steam's own folder (`core::store_roots`).
    fn steam_root(&self) -> Option<PathBuf>;
}

/// This PC's registry and folders.
pub struct ThisPc;

impl ThisPc {
    fn key(hive: Hive, path: &str) -> Option<RegKey> {
        let root = RegKey::predef(match hive {
            Hive::Machine => HKEY_LOCAL_MACHINE,
            Hive::User => HKEY_CURRENT_USER,
        });
        root.open_subkey_with_flags(path, KEY_READ).ok()
    }
}

impl Records for ThisPc {
    fn subkeys(&self, hive: Hive, path: &str) -> Option<Vec<String>> {
        Some(Self::key(hive, path)?.enum_keys().filter_map(Result::ok).collect())
    }

    fn value(&self, hive: Hive, path: &str, name: &str) -> Option<String> {
        Self::key(hive, path)?.get_value::<String, _>(name).ok()
    }

    fn program_data(&self) -> Option<PathBuf> {
        std::env::var_os("PROGRAMDATA").map(PathBuf::from).filter(|p| p.is_absolute())
    }

    fn drive_roots(&self) -> Vec<PathBuf> {
        // Only the local disks Windows lists, external USB disks included (Xbox
        // installs there too): a network share, a disc drive or an unplugged
        // letter is never touched.
        let Ok(disks) = sysinfo::Disks::new_with_refreshed_list_specifics(sysinfo::DiskRefreshKind::nothing()) else { return Vec::new() };
        let mut roots: Vec<PathBuf> = disks
            .iter()
            .map(|disk| disk.mount_point().to_path_buf())
            // A letter, not a folder another drive is mounted in.
            .filter(|mount| mount.parent().is_none())
            .collect();
        roots.sort();
        roots.dedup();
        roots
    }

    fn steam_root(&self) -> Option<PathBuf> {
        store_roots::steam_root()
    }
}

/// At most `max` bytes of a file; `None` when it is missing, unreadable or larger.
pub fn read_capped(path: &Path, max: u64) -> Option<Vec<u8>> {
    let meta = std::fs::metadata(path).ok()?;
    if !meta.is_file() || meta.len() > max {
        return None;
    }
    std::fs::read(path).ok()
}

/// UTF-8 (with or without a byte-order mark) or UTF-16 LE with its mark.
pub fn decode_text(bytes: &[u8]) -> Option<String> {
    if let Some(rest) = bytes.strip_prefix(&[0xFF, 0xFE]) {
        let units: Vec<u16> = rest.chunks_exact(2).map(|pair| u16::from_le_bytes([pair[0], pair[1]])).collect();
        return String::from_utf16(&units).ok();
    }
    let bytes = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(bytes);
    String::from_utf8(bytes.to_vec()).ok()
}

/// The folders directly in `dir`, sorted; `None` when it cannot be listed.
pub fn folders_in(dir: &Path) -> Option<Vec<PathBuf>> {
    let mut found: Vec<PathBuf> = std::fs::read_dir(dir)
        .ok()?
        .filter_map(Result::ok)
        .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_dir()))
        .map(|entry| entry.path())
        .collect();
    found.sort();
    Some(found)
}

#[cfg(test)]
pub mod fake {
    use std::collections::HashMap;

    use super::*;

    /// A PC described by hand: keys as `HKLM\path`, values per key.
    #[derive(Default)]
    pub struct FakePc {
        pub keys: HashMap<(Hive, String), HashMap<String, String>>,
        pub program_data: Option<PathBuf>,
        pub drives: Vec<PathBuf>,
        pub steam: Option<PathBuf>,
    }

    impl FakePc {
        /// Adds a key (and every key above it) with these values.
        pub fn key(&mut self, hive: Hive, path: &str, values: &[(&str, &str)]) -> &mut Self {
            let mut at = String::new();
            for part in path.split('\\') {
                at = if at.is_empty() { part.to_owned() } else { format!("{at}\\{part}") };
                self.keys.entry((hive, at.to_lowercase())).or_default();
            }
            let entry = self.keys.entry((hive, path.to_lowercase())).or_default();
            for (name, value) in values {
                entry.insert(name.to_lowercase(), (*value).to_owned());
            }
            self
        }
    }

    impl Records for FakePc {
        fn subkeys(&self, hive: Hive, path: &str) -> Option<Vec<String>> {
            let prefix = format!("{}\\", path.to_lowercase());
            self.keys.get(&(hive, path.to_lowercase()))?;
            let mut names: Vec<String> = self
                .keys
                .keys()
                .filter(|(h, key)| *h == hive && key.starts_with(&prefix) && !key[prefix.len()..].contains('\\'))
                .map(|(_, key)| key[prefix.len()..].to_owned())
                .collect();
            names.sort();
            Some(names)
        }

        fn value(&self, hive: Hive, path: &str, name: &str) -> Option<String> {
            self.keys.get(&(hive, path.to_lowercase()))?.get(&name.to_lowercase()).cloned()
        }

        fn program_data(&self) -> Option<PathBuf> {
            self.program_data.clone()
        }

        fn drive_roots(&self) -> Vec<PathBuf> {
            self.drives.clone()
        }

        fn steam_root(&self) -> Option<PathBuf> {
            self.steam.clone()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_comes_in_utf8_or_utf16() {
        assert_eq!(decode_text(b"\xEF\xBB\xBF<a/>").as_deref(), Some("<a/>"));
        assert_eq!(decode_text(&[0xFF, 0xFE, b'<', 0, b'a', 0, b'/', 0, b'>', 0]).as_deref(), Some("<a/>"));
        assert_eq!(decode_text(&[0xC3]), None);
    }
}
