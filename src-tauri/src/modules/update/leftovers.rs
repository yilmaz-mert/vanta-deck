//! The installers of earlier updates. The updater plugin writes each into a
//! folder of its own in the temp folder and leaves it there on purpose: the
//! installer still runs when the app has ended. Nothing removed them later,
//! so every update left about 16 MB behind.
//!
//! What goes is only `<app>-<x.y.z>-updater-<6 characters>`, a real folder
//! directly in the temp folder, of the running version or an older one (a
//! newer one may still be about to run), that holds nothing but that version's
//! own installer. The file goes, then the folder if it is empty: nothing here
//! deletes a folder with its contents, and no link is followed.

use std::fs::DirEntry;
use std::io::{ErrorKind, Result};
use std::path::Path;

use crate::core::links::is_link;

/// Major, minor, patch.
pub type Release = (u64, u64, u64);

/// What `tempfile` puts at the end of the folder's name.
const RANDOM: usize = 6;

/// Removes them from `temp`. One that cannot go (an installer that has not
/// ended yet) is only logged; the next start tries again.
pub fn remove(temp: &Path, app: &str, running: Release) {
    let entries = match std::fs::read_dir(temp) {
        Ok(entries) => entries,
        Err(err) => return tracing::warn!(error = %err, "could not look for old update installers"),
    };
    let (mut gone, mut left) = (0, 0);
    for entry in entries.flatten() {
        let name = entry.file_name();
        let Some(version) = name.to_str().and_then(|name| version_of(name, app)) else { continue };
        if version > running {
            continue;
        }
        match remove_one(&entry, &installer_name(app, version)) {
            Ok(true) => gone += 1,
            Ok(false) => {}
            Err(err) => {
                left += 1;
                tracing::debug!(error = %err, "an old update installer could not be removed");
            }
        }
    }
    if gone + left > 0 {
        tracing::info!(gone, left, "removed old update installers");
    }
}

/// `true` when the folder is gone now, `false` when it is not one of ours after all.
fn remove_one(folder: &DirEntry, installer: &str) -> Result<bool> {
    // Of the entry itself, not of what a link points to.
    let meta = folder.metadata()?;
    if !meta.is_dir() || is_link(&meta) {
        return Ok(false);
    }
    let path = folder.path();
    let mut found = None;
    for entry in std::fs::read_dir(&path)? {
        let entry = entry?;
        let meta = entry.metadata()?;
        if entry.file_name() != installer || !meta.is_file() || is_link(&meta) {
            return Ok(false);
        }
        found = Some(entry.path());
    }
    if let Some(file) = found {
        match std::fs::remove_file(file) {
            Err(err) if err.kind() != ErrorKind::NotFound => return Err(err),
            _ => {}
        }
    }
    std::fs::remove_dir(&path)?;
    Ok(true)
}

fn installer_name(app: &str, (major, minor, patch): Release) -> String {
    format!("{app}-{major}.{minor}.{patch}-installer.exe")
}

/// The version in the name of a folder the plugin made for `app`.
fn version_of(folder: &str, app: &str) -> Option<Release> {
    let (version, random) = folder.strip_prefix(app)?.strip_prefix('-')?.split_once("-updater-")?;
    if random.len() != RANDOM || !random.bytes().all(|b| b.is_ascii_alphanumeric()) {
        return None;
    }
    let mut parts = version.split('.').map(number);
    let release = (parts.next()??, parts.next()??, parts.next()??);
    parts.next().is_none().then_some(release)
}

/// Digits only, and written as a version writes them (no `+1`, no `01`).
fn number(text: &str) -> Option<u64> {
    text.parse::<u64>().ok().filter(|n| n.to_string() == text)
}

#[cfg(test)]
mod tests {
    use std::fs::OpenOptions;
    use std::os::windows::fs::OpenOptionsExt;
    use std::path::PathBuf;

    use super::*;
    use crate::core::error::AppResult;
    use crate::core::test_support::{junction, scratch};

    const APP: &str = "Vanta Deck";
    const RUNNING: Release = (0, 2, 9);

    /// As the plugin leaves it.
    fn update(temp: &Path, version: &str, random: &str) -> AppResult<PathBuf> {
        let folder = temp.join(format!("{APP}-{version}-updater-{random}"));
        std::fs::create_dir(&folder)?;
        std::fs::write(folder.join(format!("{APP}-{version}-installer.exe")), b"MZ")?;
        Ok(folder)
    }

    #[test]
    fn installers_up_to_the_running_version_go_and_a_second_run_is_a_no_op() -> AppResult<()> {
        let temp = scratch("leftovers")?;
        let old = [update(&temp, "0.1.1", "YjZViv")?, update(&temp, "0.2.9", "a1B2c3")?, update(&temp, "0.2.9", "d4E5f6")?];
        // Its installer was deleted by hand or by Windows.
        let empty = temp.join(format!("{APP}-0.2.0-updater-zzzzzz"));
        std::fs::create_dir(&empty)?;
        let newer = [update(&temp, "0.2.10", "YjZViv")?, update(&temp, "1.0.0", "YjZViv")?];
        remove(&temp, APP, RUNNING);
        assert!(old.iter().chain([&empty]).all(|folder| !folder.exists()));
        assert!(newer.iter().all(|folder| folder.read_dir().is_ok_and(|mut held| held.next().is_some())), "a newer one may be about to run");
        remove(&temp, APP, RUNNING);
        remove(&temp.join("nowhere"), APP, RUNNING);
        std::fs::remove_dir_all(&temp)?;
        Ok(())
    }

    #[test]
    fn a_folder_that_holds_anything_else_stays_whole() -> AppResult<()> {
        let temp = scratch("leftovers-else")?;
        let beside = update(&temp, "0.2.8", "YjZViv")?;
        std::fs::write(beside.join("notes.txt"), b"mine")?;
        let deeper = update(&temp, "0.2.7", "YjZViv")?;
        std::fs::create_dir(deeper.join("more"))?;
        // Another version's installer, and a folder with the installer's name.
        let other = update(&temp, "0.2.6", "YjZViv")?;
        std::fs::rename(other.join("Vanta Deck-0.2.6-installer.exe"), other.join("Vanta Deck-0.2.5-installer.exe"))?;
        let folder = temp.join("Vanta Deck-0.2.4-updater-YjZViv");
        std::fs::create_dir_all(folder.join("Vanta Deck-0.2.4-installer.exe"))?;
        remove(&temp, APP, RUNNING);
        assert!(beside.join("notes.txt").is_file() && beside.join("Vanta Deck-0.2.8-installer.exe").is_file());
        assert!(deeper.join("more").is_dir() && deeper.join("Vanta Deck-0.2.7-installer.exe").is_file());
        assert!(other.join("Vanta Deck-0.2.5-installer.exe").is_file());
        assert!(folder.join("Vanta Deck-0.2.4-installer.exe").is_dir());
        std::fs::remove_dir_all(&temp)?;
        Ok(())
    }

    #[test]
    fn links_are_neither_followed_nor_removed() -> AppResult<()> {
        let temp = scratch("leftovers-links")?;
        let outside = scratch("leftovers-outside")?;
        let installer = outside.join("Vanta Deck-0.2.8-installer.exe");
        std::fs::write(&installer, b"MZ")?;
        let in_place = temp.join("Vanta Deck-0.2.8-updater-YjZViv");
        junction(&in_place, &outside)?;
        let inside = temp.join("Vanta Deck-0.2.7-updater-YjZViv");
        std::fs::create_dir(&inside)?;
        junction(&inside.join("Vanta Deck-0.2.7-installer.exe"), &outside)?;
        remove(&temp, APP, RUNNING);
        assert!(installer.is_file(), "what a link points to is untouched");
        assert!(in_place.symlink_metadata().is_ok() && inside.join("Vanta Deck-0.2.7-installer.exe").symlink_metadata().is_ok());
        std::fs::remove_dir(&in_place)?;
        std::fs::remove_dir(inside.join("Vanta Deck-0.2.7-installer.exe"))?;
        std::fs::remove_dir_all(&temp)?;
        std::fs::remove_dir_all(&outside)?;
        Ok(())
    }

    #[test]
    fn an_installer_still_in_use_waits_for_the_next_start() -> AppResult<()> {
        let temp = scratch("leftovers-busy")?;
        let busy = update(&temp, "0.2.9", "YjZViv")?;
        let idle = update(&temp, "0.2.8", "YjZViv")?;
        // Read-only sharing, as Windows holds a program that runs.
        let held = OpenOptions::new().read(true).share_mode(1).open(busy.join("Vanta Deck-0.2.9-installer.exe"))?;
        remove(&temp, APP, RUNNING);
        assert!(busy.join("Vanta Deck-0.2.9-installer.exe").is_file() && !idle.exists());
        drop(held);
        remove(&temp, APP, RUNNING);
        assert!(!busy.exists());
        std::fs::remove_dir_all(&temp)?;
        Ok(())
    }

    #[test]
    fn only_the_plugins_own_names_count() {
        assert_eq!(version_of("Vanta Deck-0.2.9-updater-YjZViv", APP), Some((0, 2, 9)));
        for name in [
            "Vanta Deck-0.2.9-updater-YjZVi", "Vanta Deck-0.2.9-updater-YjZVivv", "Vanta Deck-0.2.9-updater-YjZ.iv", "Vanta Deck-0.2.9-updater-",
            "Vanta Deck-0.2-updater-YjZViv", "Vanta Deck-0.2.9.1-updater-YjZViv", "Vanta Deck-0.2.9-beta-updater-YjZViv", "Vanta Deck-0.2.09-updater-YjZViv",
            "Vanta Deck-0.2.+9-updater-YjZViv", "Vanta Deck-..-updater-YjZViv", "Vanta Deck 2-0.2.9-updater-YjZViv", "vanta deck-0.2.9-updater-YjZViv",
            "My Vanta Deck-0.2.9-updater-YjZViv", "Vanta Deck-0.2.9-installer.exe", "Vanta Deck", "Vanta Deck-0.2.9-updater-YjZViv-updater-YjZViv",
        ] {
            assert_eq!(version_of(name, APP), None, "{name}");
        }
    }

    /// The names come from the plugin: a new version of it may write others, and this then finds nothing.
    #[test]
    fn the_plugin_is_the_version_whose_names_were_read() {
        let lock = include_str!("../../../Cargo.lock").replace("\r\n", "\n");
        assert!(
            lock.contains("name = \"tauri-plugin-updater\"\nversion = \"2.14.1\"\n"),
            "look at make_temp_dir and write_to_temp in the plugin's src/updater.rs, then change the version here"
        );
    }
}
