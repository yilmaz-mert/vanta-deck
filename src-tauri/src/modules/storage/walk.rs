//! Read-only folder sizes on every core (`jwalk`). Never follows symbolic
//! links, junctions or mount points (a link to `C:\` inside a game folder
//! must not count the whole drive, nor loop): they are dropped from each
//! directory listing *before* the walker descends, so a link is neither
//! entered nor counted. Folders that refuse access are counted as skipped and
//! passed over; files that live only in the cloud (OneDrive placeholders)
//! take no local space and add nothing. Stops early when `cancel` is set.
//!
//! The walk itself runs on one process-wide worker pool ([`pool`]) shared by
//! every measurement, so a long drive scan and a game-size refresh queue on
//! the same CPUs instead of each spawning threads.

use std::os::windows::fs::MetadataExt;
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, OnceLock};

use jwalk::rayon::{ThreadPool, ThreadPoolBuilder};
use jwalk::{Parallelism, WalkDir};

use crate::core::links::is_link;

const FILE_ATTRIBUTE_HIDDEN: u32 = 0x2;
const FILE_ATTRIBUTE_SYSTEM: u32 = 0x4;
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
fn is_cloud_only(attributes: u32) -> bool {
    attributes & (FILE_ATTRIBUTE_OFFLINE | FILE_ATTRIBUTE_RECALL_ON_OPEN | FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS) != 0
}

/// Whether the attributes mark a hidden or system entry.
pub fn is_hidden_or_system(attributes: u32) -> bool {
    attributes & (FILE_ATTRIBUTE_HIDDEN | FILE_ATTRIBUTE_SYSTEM) != 0
}

/// Windows' own housekeeping folders that show up at a drive root. Shown as
/// `0 B` (access denied or empty), they only add noise to a folder list.
const SYSTEM_NOISE: [&str; 8] = [
    "$recycle.bin",
    "system volume information",
    "wpsystem",
    "recovery",
    "config.msi",
    "$winreagent",
    "$windows.~bt",
    "documents and settings",
];

/// A folder the list hides by default: it measured `0 B` and is a known
/// Windows housekeeping folder or carries the hidden/system attribute. A
/// system folder with real content is shown; so is any ordinary empty folder.
pub fn is_system_noise(name: &str, attributes: u32, bytes: u64) -> bool {
    bytes == 0 && (is_hidden_or_system(attributes) || SYSTEM_NOISE.iter().any(|n| name.eq_ignore_ascii_case(n)))
}

/// The shared worker pool; `None` if the OS refused to start threads (the
/// walk then runs on the calling thread).
fn pool() -> Option<&'static Arc<ThreadPool>> {
    static POOL: OnceLock<Option<Arc<ThreadPool>>> = OnceLock::new();
    POOL.get_or_init(|| {
        ThreadPoolBuilder::new()
            .num_threads(threads())
            .thread_name(|n| format!("vd-walk-{n}"))
            .build()
            .map(Arc::new)
            .inspect_err(|err| tracing::warn!(error = %err, "could not start the folder walk pool"))
            .ok()
    })
    .as_ref()
}

/// Worker threads of the walk: the CPU count, at most 8.
pub fn threads() -> usize {
    std::thread::available_parallelism().map_or(4, |n| n.get().min(8))
}

#[derive(Default)]
struct Counters {
    bytes: AtomicU64,
    files: AtomicU64,
    skipped: AtomicU64,
}

/// Everything under `dir` (not `dir` itself when it is a link).
pub fn dir_size(dir: &Path, cancel: &Arc<AtomicBool>) -> Tally {
    match std::fs::symlink_metadata(dir) {
        Ok(meta) if meta.is_dir() && !is_link(&meta) => {}
        Ok(_) => return Tally::default(),
        Err(_) => return Tally { skipped: 1, ..Tally::default() },
    }
    let counters = Arc::new(Counters::default());
    let parallelism = pool().map_or(Parallelism::Serial, |pool| Parallelism::RayonExistingPool { pool: pool.clone(), busy_timeout: None });
    let walker = WalkDir::new(dir).follow_links(false).skip_hidden(false).sort(false).parallelism(parallelism).process_read_dir({
        let (counters, cancel) = (counters.clone(), cancel.clone());
        // Runs on the worker threads, once per folder. Keeping only the
        // sub-folders in the listing makes the walker yield (and descend into)
        // nothing else: files are added up here, links vanish.
        move |_, _, _, children| {
            if cancel.load(Ordering::Relaxed) {
                children.clear();
                return;
            }
            children.retain(|child| {
                let Ok(entry) = child else {
                    counters.skipped.fetch_add(1, Ordering::Relaxed);
                    return false;
                };
                // `symlink_metadata`: describes the link, not its target.
                let Ok(meta) = entry.metadata() else {
                    counters.skipped.fetch_add(1, Ordering::Relaxed);
                    return false;
                };
                if is_link(&meta) {
                    return false;
                }
                if meta.is_dir() {
                    return true;
                }
                counters.files.fetch_add(1, Ordering::Relaxed);
                if !is_cloud_only(meta.file_attributes()) {
                    counters.bytes.fetch_add(meta.len(), Ordering::Relaxed);
                }
                false
            });
        }
    });
    // What is left to iterate are the folders: a folder that could not be listed carries its error.
    for item in walker {
        match item {
            Ok(entry) if entry.read_children_error.is_some() => {
                counters.skipped.fetch_add(1, Ordering::Relaxed);
            }
            Ok(_) => {}
            Err(_) => {
                counters.skipped.fetch_add(1, Ordering::Relaxed);
            }
        }
    }
    Tally {
        bytes: counters.bytes.load(Ordering::Relaxed),
        files: counters.files.load(Ordering::Relaxed),
        skipped: counters.skipped.load(Ordering::Relaxed),
    }
}

/// Sizes of several folders, one after another, each walked on every core.
/// The answer is in the order of `dirs`. `done(i)` runs as each finishes; a
/// cancelled run leaves the rest at zero.
pub fn sizes(dirs: &[std::path::PathBuf], cancel: &Arc<AtomicBool>, done: &(dyn Fn(usize, &Tally) + Sync)) -> Vec<Tally> {
    let mut results = vec![Tally::default(); dirs.len()];
    for (index, dir) in dirs.iter().enumerate() {
        if cancel.load(Ordering::Relaxed) {
            break;
        }
        let tally = dir_size(dir, cancel);
        done(index, &tally);
        results[index] = tally;
    }
    results
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::error::AppResult;
    use crate::core::test_support::{junction, scratch};

    fn flag(on: bool) -> Arc<AtomicBool> {
        Arc::new(AtomicBool::new(on))
    }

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

        let cancel = flag(false);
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
    fn a_wide_deep_tree_is_summed_exactly_on_many_threads() -> AppResult<()> {
        let root = scratch("walk-wide")?;
        let mut expected = 0_u64;
        for a in 0..12_u64 {
            for b in 0..6_u64 {
                let dir = root.join(format!("a{a}")).join(format!("b{b}"));
                std::fs::create_dir_all(&dir)?;
                let len = a * 10 + b + 1;
                std::fs::write(dir.join("f.bin"), vec![0u8; usize::try_from(len).unwrap_or(0)])?;
                expected += len;
            }
        }
        let tally = dir_size(&root, &flag(false));
        assert_eq!((tally.bytes, tally.files, tally.skipped), (expected, 72, 0));
        std::fs::remove_dir_all(&root)?;
        Ok(())
    }

    #[test]
    fn folders_are_measured_in_order_and_a_cancelled_run_does_no_work() -> AppResult<()> {
        let root = scratch("walk-par")?;
        let mut dirs = Vec::new();
        for n in 0..6_usize {
            let dir = root.join(format!("d{n}"));
            std::fs::create_dir_all(&dir)?;
            std::fs::write(dir.join("f"), vec![0u8; n * 10])?;
            dirs.push(dir);
        }
        let seen = std::sync::atomic::AtomicUsize::new(0);
        let result = sizes(&dirs, &flag(false), &|_, _| {
            seen.fetch_add(1, Ordering::Relaxed);
        });
        assert_eq!(result.iter().map(|t| t.bytes).collect::<Vec<_>>(), [0, 10, 20, 30, 40, 50]);
        assert_eq!(seen.load(Ordering::Relaxed), 6);

        let none = sizes(&dirs, &flag(true), &|_, _| {});
        assert!(none.iter().all(|t| t.bytes == 0), "a cancelled scan does no work");
        std::fs::remove_dir_all(&root)?;
        Ok(())
    }

    #[test]
    fn only_empty_system_folders_are_noise() {
        const HIDDEN: u32 = FILE_ATTRIBUTE_HIDDEN;
        const SYSTEM: u32 = FILE_ATTRIBUTE_SYSTEM;
        assert!(is_system_noise("$RECYCLE.BIN", 0, 0));
        assert!(is_system_noise("System Volume Information", SYSTEM | HIDDEN, 0));
        assert!(is_system_noise("wpsystem", 0, 0), "case does not matter");
        assert!(is_system_noise("Recovery", 0, 0));
        assert!(is_system_noise("Anything", HIDDEN, 0), "an empty hidden folder");
        assert!(!is_system_noise("Recovery", 0, 4_096), "a system folder with content is shown");
        assert!(!is_system_noise("Games", 0, 0), "an ordinary empty folder is shown");
        assert!(!is_system_noise("Steam", 0, 10));
    }
}
