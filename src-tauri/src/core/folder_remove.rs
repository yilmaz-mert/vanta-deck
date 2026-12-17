//! Deletes a folder with everything in it, for good. Shared by the library
//! (removing a game, Step 15.9) and the torrent module (an unfinished
//! install); both decide first that the folder may go.
//!
//! # Interface
//! - [`tree_size`]: what [`remove_tree`] would delete. Reads only.
//! - [`remove_tree`]: deletes it, as far as Windows lets the user.
//! - [`remove_file`]: one file, also a read-only one (`folder_move` deletes
//!   the files of its own list with it).
//!
//! Links and junctions are never entered and never deleted: the folder that
//! holds one stays. A file that is locked or that the user may not delete
//! stays too, and is counted; nothing is elevated, nothing goes to the
//! Recycle Bin (it would not make room). All blocking.

use std::fs::{self, Metadata};
use std::io;
use std::path::{Path, PathBuf};
use std::time::Duration;

use super::links::is_link;

/// How long Windows (a virus scan, a closing program) gets to let go of what
/// could not be deleted at first.
const RETRY_AFTER: Duration = Duration::from_millis(700);

/// What is in a folder now.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct TreeSize {
    pub files: u64,
    pub bytes: u64,
    /// Links and junctions: they stay, and so does the folder.
    pub links: u64,
}

/// What [`remove_tree`] did.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Removal {
    pub files: u64,
    pub freed_bytes: u64,
    /// Entries left in place (links, locked files, folders not empty).
    pub left: u64,
}

pub fn tree_size(root: &Path) -> TreeSize {
    let mut size = TreeSize::default();
    let mut open = vec![root.to_path_buf()];
    while let Some(dir) = open.pop() {
        let Ok(read) = fs::read_dir(&dir) else { continue };
        for entry in read.filter_map(Result::ok) {
            let Ok(meta) = fs::symlink_metadata(entry.path()) else { continue };
            if is_link(&meta) {
                size.links += 1;
            } else if meta.is_dir() {
                open.push(entry.path());
            } else {
                size.files += 1;
                size.bytes = size.bytes.saturating_add(meta.len());
            }
        }
    }
    size
}

/// Deletes the files under `root`, then the folders that became empty, `root`
/// last; a second time after a moment when something stayed. `root` must be a
/// real folder (a link deletes nothing); one that is already gone is done.
pub fn remove_tree(root: &Path) -> Removal {
    let mut removal = remove_once(root);
    if removal.left > 0 {
        std::thread::sleep(RETRY_AFTER);
        let again = remove_once(root);
        removal.files += again.files;
        removal.freed_bytes = removal.freed_bytes.saturating_add(again.freed_bytes);
        removal.left = again.left;
    }
    removal
}

fn remove_once(root: &Path) -> Removal {
    let mut removal = Removal::default();
    // Depth first: a folder comes up again after everything inside it.
    let mut stack: Vec<(PathBuf, bool)> = vec![(root.to_path_buf(), false)];
    while let Some((dir, emptied)) = stack.pop() {
        if emptied {
            removal.left += u64::from(fs::remove_dir(&dir).is_err());
            continue;
        }
        // Asked again right before it is entered: it may have been swapped for a link.
        match fs::symlink_metadata(&dir) {
            Err(err) if err.kind() == io::ErrorKind::NotFound => continue,
            Ok(meta) if meta.is_dir() && !is_link(&meta) => {}
            _ => {
                removal.left += 1;
                continue;
            }
        }
        let Ok(read) = fs::read_dir(&dir) else {
            removal.left += 1;
            continue;
        };
        stack.push((dir, true));
        for entry in read.filter_map(Result::ok) {
            let path = entry.path();
            let Ok(meta) = fs::symlink_metadata(&path) else { continue };
            if is_link(&meta) {
                removal.left += 1;
            } else if meta.is_dir() {
                stack.push((path, false));
            } else if remove_file(&path, &meta).is_ok() {
                removal.files += 1;
                removal.freed_bytes = removal.freed_bytes.saturating_add(meta.len());
            } else {
                removal.left += 1;
            }
        }
    }
    removal
}

/// Deletes one file, also a read-only one.
pub fn remove_file(path: &Path, meta: &Metadata) -> io::Result<()> {
    if meta.permissions().readonly() {
        let mut writable = meta.permissions();
        #[allow(clippy::permissions_set_readonly_false)] // Windows: only clears the read-only attribute.
        writable.set_readonly(false);
        fs::set_permissions(path, writable)?;
    }
    fs::remove_file(path)
}

#[cfg(test)]
mod tests {
    use std::fs::OpenOptions;
    use std::os::windows::fs::OpenOptionsExt;

    use super::*;
    use crate::core::error::AppResult;
    use crate::core::test_support::{junction, scratch};

    fn game(base: &Path) -> AppResult<PathBuf> {
        let dir = base.join("Hades");
        fs::create_dir_all(dir.join("x64").join("data"))?;
        fs::create_dir_all(dir.join("empty"))?;
        fs::write(dir.join("readme.txt"), b"hello")?;
        fs::write(dir.join("x64").join("data").join("big.pak"), vec![1_u8; 1_000])?;
        let mut read_only = fs::metadata(dir.join("readme.txt"))?.permissions();
        read_only.set_readonly(true);
        fs::set_permissions(dir.join("readme.txt"), read_only)?;
        Ok(dir)
    }

    #[test]
    fn everything_goes_also_read_only_files_and_empty_folders() -> AppResult<()> {
        let base = scratch("remove-all")?;
        let dir = game(&base)?;
        fs::create_dir(base.join("Hades II"))?;
        assert_eq!(tree_size(&dir), TreeSize { files: 2, bytes: 1_005, links: 0 });
        assert_eq!(remove_tree(&dir), Removal { files: 2, freed_bytes: 1_005, left: 0 });
        assert!(!dir.exists() && base.join("Hades II").is_dir(), "only that folder");
        assert_eq!(remove_tree(&dir), Removal::default(), "already gone");
        fs::remove_dir_all(base)?;
        Ok(())
    }

    #[test]
    fn links_are_neither_entered_nor_deleted() -> AppResult<()> {
        let base = scratch("remove-links")?;
        let dir = game(&base)?;
        let outside = base.join("outside");
        fs::create_dir(&outside)?;
        fs::write(outside.join("precious.txt"), b"keep me")?;
        let link = dir.join("x64").join("mods");
        junction(&link, &outside)?;
        assert_eq!(tree_size(&dir).links, 1);
        let removal = remove_tree(&dir);
        assert_eq!((removal.files, removal.left), (2, 3), "the link and the two folders around it");
        assert!(fs::symlink_metadata(&link).is_ok_and(|m| is_link(&m)));
        assert_eq!(fs::read(outside.join("precious.txt"))?, b"keep me");
        fs::remove_dir(&link)?;

        let alias = base.join("alias");
        junction(&alias, &outside)?;
        assert_eq!(remove_tree(&alias).files, 0, "a root that is a link deletes nothing");
        assert!(outside.join("precious.txt").exists());
        fs::remove_dir(&alias)?;
        fs::remove_dir_all(base)?;
        Ok(())
    }

    #[test]
    fn a_locked_file_stays_and_is_counted() -> AppResult<()> {
        let base = scratch("remove-locked")?;
        let dir = game(&base)?;
        let held = OpenOptions::new().read(true).share_mode(0x1).open(dir.join("x64").join("data").join("big.pak"))?;
        let removal = remove_tree(&dir);
        assert_eq!((removal.files, removal.freed_bytes), (1, 5));
        assert_eq!(removal.left, 4, "the file and the folders down to it");
        drop(held);
        assert_eq!(remove_tree(&dir), Removal { files: 1, freed_bytes: 1_000, left: 0 }, "once it is free");
        fs::remove_dir_all(base)?;
        Ok(())
    }
}
