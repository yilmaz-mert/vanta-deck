//! Room on the drive a folder is on.
//!
//! # Interface
//! - [`drives`] reads the drives once (blocking).
//! - [`free_space`]: free bytes where a path is (blocking).
//! - [`for_download`]: what the confirmation dialog shows before a download
//!   starts: the free space of its drive, and how much of it the unfinished
//!   downloads there will still take. Pure.

use std::path::{Path, PathBuf};

use super::model::DestinationSpace;

/// A mounted drive: its mount point in lower case and its free bytes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DriveRoom {
    pub mount: String,
    pub free: u64,
}

pub fn drives() -> Vec<DriveRoom> {
    let refresh = sysinfo::DiskRefreshKind::nothing().with_storage();
    let Ok(disks) = sysinfo::Disks::new_with_refreshed_list_specifics(refresh) else { return Vec::new() };
    disks
        .iter()
        .map(|d| DriveRoom { mount: d.mount_point().to_string_lossy().to_lowercase(), free: d.available_space() })
        .filter(|d| !d.mount.is_empty())
        .collect()
}

/// The drive `path` is on: the longest mount point it starts with (a drive
/// mounted into a folder is more specific than the one around it).
fn drive_of<'a>(drives: &'a [DriveRoom], path: &Path) -> Option<&'a DriveRoom> {
    let text = path.to_string_lossy().to_lowercase();
    drives.iter().filter(|d| text.starts_with(&d.mount)).max_by_key(|d| d.mount.len())
}

pub fn free_space(path: &Path) -> Option<u64> {
    drive_of(&drives(), path).map(|d| d.free)
}

/// `unfinished`: the folder of every unfinished download and the bytes it
/// still has to write. The engine only reserves names, not space, so what is
/// free now is partly spoken for.
pub fn for_download(drives: &[DriveRoom], destination: &Path, unfinished: &[(PathBuf, u64)]) -> DestinationSpace {
    let Some(drive) = drive_of(drives, destination) else {
        return DestinationSpace { free_bytes: None, pending_bytes: 0 };
    };
    let pending_bytes = unfinished.iter().filter(|(folder, _)| drive_of(drives, folder) == Some(drive)).map(|(_, left)| left).sum();
    DestinationSpace { free_bytes: Some(drive.free), pending_bytes }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn room(mount: &str, free: u64) -> DriveRoom {
        DriveRoom { mount: mount.into(), free }
    }

    #[test]
    fn the_room_is_that_of_the_chosen_drive_less_what_is_spoken_for() {
        let drives = [room(r"c:\", 10), room(r"d:\", 200), room(r"d:\games\", 50)];
        let unfinished = [(PathBuf::from(r"D:\Torrents\A"), 60), (PathBuf::from(r"C:\x"), 7), (PathBuf::from(r"D:\Games\B"), 5)];
        let on = |path: &str| for_download(&drives, Path::new(path), &unfinished);
        assert_eq!(on(r"D:\Torrents"), DestinationSpace { free_bytes: Some(200), pending_bytes: 60 }, "only the downloads on the same drive");
        assert_eq!(on(r"d:\GAMES\New"), DestinationSpace { free_bytes: Some(50), pending_bytes: 5 }, "a drive mounted into a folder");
        assert_eq!(on(r"D:\"), DestinationSpace { free_bytes: Some(200), pending_bytes: 60 }, "a drive's root can be picked");
        assert_eq!(on(r"\\server\share"), DestinationSpace { free_bytes: None, pending_bytes: 0 }, "a network folder is unknown");
    }

    #[test]
    fn the_free_space_of_this_computer_is_read() {
        assert!(free_space(&std::env::temp_dir()).is_some_and(|free| free > 0));
        assert_eq!(free_space(Path::new(r"\\nowhere\share")), None);
    }
}
