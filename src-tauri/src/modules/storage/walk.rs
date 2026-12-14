//! Read-only folder sizes. Never follows symbolic links, junctions or mount
//! points (a link to `C:\` inside a game folder must not count the whole
//! drive, nor loop); folders that refuse access are counted as skipped and
//! passed over; files that live only in the cloud (OneDrive placeholders)
//! take no local space and add nothing. Stops early when `cancel` is set.

use std::fs::Metadata;
use std::os::windows::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};

use crate::core::links::is_link;

const FILE_ATTRIBUTE_OFFLINE: u32 = 0x1000;
const FILE_ATTRIBUTE_RECALL_ON_OPEN: u32 = 0x4_0000;
const FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS: u32 = 0x40_0000;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Tally {
    pub bytes: u64,
    pub files: u64,
    /// Folders or entries that could not be read.
    pub skipped: u64,
}

/// A file whose data is not on this disk.
fn is_cloud_only(meta: &Metadata) -> bool {
    meta.file_attributes() & (FILE_ATTRIBUTE_OFFLINE | FILE_ATTRIBUTE_RECALL_ON_OPEN | FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS) != 0
}

/// Everything under `dir` (not `dir` itself when it is a link).
pub fn dir_size(dir: &Path, cancel: &AtomicBool) -> Tally {
    let mut tally = Tally::default();
    match std::fs::symlink_metadata(dir) {
        Ok(meta) if meta.is_dir() && !is_link(&meta) => {}
        Ok(_) => return tally,
        Err(_) => {
            tally.skipped += 1;
            return tally;
        }
    }
    let mut stack = vec![dir.to_path_buf()];
    while let Some(folder) = stack.pop() {
        if cancel.load(Ordering::Relaxed) {
            break;
        }
        let Ok(entries) = std::fs::read_dir(&folder) else {
            tally.skipped += 1;
            continue;
        };
        for entry in entries {
            // On Windows a directory entry's metadata comes from the listing
            // itself and describes the link, not its target.
            let Ok(meta) = entry.and_then(|e| e.metadata().map(|m| (e.path(), m))) else {
                tally.skipped += 1;
                continue;
            };
            let (path, meta) = meta;
            if is_link(&meta) {
                continue;
            }
            if meta.is_dir() {
                stack.push(path);
            } else {
                tally.files += 1;
                if !is_cloud_only(&meta) {
                    tally.bytes += meta.len();
                }
            }
        }
    }
    tally
}

/// Sizes of several folders at once on a few threads (`threads` ≥ 1). The
/// answer is in the order of `dirs`. `done(i)` runs as each finishes.
pub fn sizes_parallel(dirs: &[PathBuf], threads: usize, cancel: &AtomicBool, done: &(dyn Fn(usize, &Tally) + Sync)) -> Vec<Tally> {
    let queue = Mutex::new((0..dirs.len()).rev().collect::<Vec<usize>>());
    let results = Mutex::new(vec![Tally::default(); dirs.len()]);
    std::thread::scope(|scope| {
        for _ in 0..threads.clamp(1, dirs.len().max(1)) {
            scope.spawn(|| {
                loop {
                    let next = queue.lock().unwrap_or_else(std::sync::PoisonError::into_inner).pop();
                    let Some(index) = next else { break };
                    if cancel.load(Ordering::Relaxed) {
                        break;
                    }
                    let tally = dir_size(&dirs[index], cancel);
                    done(index, &tally);
                    results.lock().unwrap_or_else(std::sync::PoisonError::into_inner)[index] = tally;
                }
            });
        }
    });
    results.into_inner().unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// Worker threads for a scan: the CPU count, at most 8.
pub fn threads() -> usize {
    std::thread::available_parallelism().map_or(4, |n| n.get().min(8))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::error::AppResult;
    use crate::core::test_support::{junction, scratch};

    #[test]
    fn sizes_add_up_and_junctions_are_never_followed() -> AppResult<()> {
        let root = scratch("walk")?;
        let outside = scratch("walk-outside")?;
        std::fs::write(outside.join("big.bin"), vec![0u8; 5_000])?;
        std::fs::create_dir_all(root.join("a").join("b"))?;
        std::fs::write(root.join("top.txt"), b"12345")?;
        std::fs::write(root.join("a").join("b").join("deep.txt"), b"1234567890")?;
        junction(&root.join("link-out"), &outside)?;
        junction(&root.join("a").join("loop"), &root)?;

        let cancel = AtomicBool::new(false);
        let tally = dir_size(&root, &cancel);
        assert_eq!((tally.bytes, tally.files), (15, 2), "neither the outside folder nor the loop is counted");
        assert_eq!(dir_size(&root.join("link-out"), &cancel), Tally::default(), "a junction itself is not entered");
        assert_eq!(dir_size(&root.join("missing"), &cancel).skipped, 1);

        std::fs::remove_dir(root.join("link-out"))?;
        std::fs::remove_dir(root.join("a").join("loop"))?;
        std::fs::remove_dir_all(&root)?;
        std::fs::remove_dir_all(&outside)?;
        Ok(())
    }

    #[test]
    fn parallel_sizes_keep_their_order_and_stop_when_cancelled() -> AppResult<()> {
        let root = scratch("walk-par")?;
        let mut dirs = Vec::new();
        for n in 0..6_usize {
            let dir = root.join(format!("d{n}"));
            std::fs::create_dir_all(&dir)?;
            std::fs::write(dir.join("f"), vec![0u8; n * 10])?;
            dirs.push(dir);
        }
        let cancel = AtomicBool::new(false);
        let seen = std::sync::atomic::AtomicUsize::new(0);
        let sizes = sizes_parallel(&dirs, 3, &cancel, &|_, _| {
            seen.fetch_add(1, Ordering::Relaxed);
        });
        assert_eq!(sizes.iter().map(|t| t.bytes).collect::<Vec<_>>(), [0, 10, 20, 30, 40, 50]);
        assert_eq!(seen.load(Ordering::Relaxed), 6);

        cancel.store(true, Ordering::Relaxed);
        let none = sizes_parallel(&dirs, 3, &cancel, &|_, _| {});
        assert!(none.iter().all(|t| t.bytes == 0), "a cancelled scan does no work");
        std::fs::remove_dir_all(&root)?;
        Ok(())
    }
}
