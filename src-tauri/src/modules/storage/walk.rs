//! Read-only folder sizes on every core. Never follows symbolic links,
//! junctions or mount points (a link to `C:\` inside a game folder must not
//! count the whole drive, nor loop): they are dropped from each listing before
//! the walk descends, so a link is neither entered nor counted. Folders that
//! refuse access are counted as skipped and passed over; files that live only
//! in the cloud (OneDrive placeholders) take no local space and add nothing.
//! Stops early when `cancel` is set.
//!
//! Sizes come with the folder listing itself (`read_dir` = FindFirstFileEx:
//! size, attributes and reparse tag of every entry), so no file is opened or
//! asked again. Measured on a 2.8-million-file system drive (Step 16): 6–8×
//! faster than the former `jwalk` walk, which asked for every entry's
//! metadata a second time.
//!
//! The walk runs on one process-wide worker pool ([`pool`]) shared by every
//! measurement, so a long drive scan and a game-size refresh queue on the same
//! CPUs instead of each spawning threads.

use std::fs::Metadata;
use std::os::windows::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, OnceLock};

use rayon::{Scope, ThreadPool, ThreadPoolBuilder};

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

/// What a file counts for: nothing when its data is only in the cloud.
pub fn local_len(meta: &Metadata) -> u64 {
    if is_cloud_only(meta.file_attributes()) { 0 } else { meta.len() }
}

/// What the walk must not enter: a symbolic link, junction or mount point (a
/// "name surrogate" reparse point; `FileType::is_symlink` reads the tag).
///
/// Not `core::links::is_link`, which refuses every reparse point and is right
/// for moving and deleting: here that would skip a whole OneDrive folder (a
/// cloud reparse point holding real files) and, in a listing, its tag is
/// visible where a handle's metadata hides it. Other reparse files (Unix
/// socket files in `%TEMP%`, app execution aliases) are counted, at 0 bytes.
pub fn is_link(meta: &Metadata) -> bool {
    meta.file_type().is_symlink()
}

/// A folder the list hides by default: it measured `0 B`. That is every empty
/// or unreadable folder (`$RECYCLE.BIN`, `System Volume Information`,
/// `WindowsApps`, an empty `Games`…), which only add noise to the list. A
/// cancelled scan measured nothing for the folders it never reached, so it
/// hides none.
pub fn is_empty_folder(bytes: u64, cancelled: bool) -> bool {
    bytes == 0 && !cancelled
}

/// The shared worker pool; `None` if the OS refused to start threads (the
/// walk then runs on the calling thread).
fn pool() -> Option<&'static ThreadPool> {
    static POOL: OnceLock<Option<ThreadPool>> = OnceLock::new();
    POOL.get_or_init(|| {
        ThreadPoolBuilder::new()
            .num_threads(threads())
            .thread_name(|n| format!("vd-walk-{n}"))
            .build()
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
    let counters = Counters::default();
    let cancel: &AtomicBool = cancel;
    match pool() {
        Some(pool) => pool.scope(|scope| walk(dir.to_path_buf(), scope, &counters, cancel)),
        None => {
            let mut todo = vec![dir.to_path_buf()];
            while let Some(next) = todo.pop() {
                todo.extend(list(&next, &counters, cancel));
            }
        }
    }
    Tally {
        bytes: counters.bytes.load(Ordering::Relaxed),
        files: counters.files.load(Ordering::Relaxed),
        skipped: counters.skipped.load(Ordering::Relaxed),
    }
}

/// One folder on a worker, its sub-folders handed back to the pool.
fn walk<'s>(dir: PathBuf, scope: &Scope<'s>, counters: &'s Counters, cancel: &'s AtomicBool) {
    for sub in list(&dir, counters, cancel) {
        scope.spawn(move |scope| walk(sub, scope, counters, cancel));
    }
}

/// Adds up the files of one folder and answers its sub-folders; links vanish.
fn list(dir: &Path, counters: &Counters, cancel: &AtomicBool) -> Vec<PathBuf> {
    if cancel.load(Ordering::Relaxed) {
        return Vec::new();
    }
    let Ok(entries) = std::fs::read_dir(dir) else {
        counters.skipped.fetch_add(1, Ordering::Relaxed);
        return Vec::new();
    };
    let mut subs = Vec::new();
    for entry in entries {
        // From the listing: describes a link, not its target, and costs no call.
        let Ok((entry, meta)) = entry.and_then(|entry| entry.metadata().map(|meta| (entry, meta))) else {
            counters.skipped.fetch_add(1, Ordering::Relaxed);
            continue;
        };
        if is_link(&meta) {
            continue;
        }
        if meta.is_dir() {
            subs.push(entry.path());
            continue;
        }
        counters.files.fetch_add(1, Ordering::Relaxed);
        counters.bytes.fetch_add(local_len(&meta), Ordering::Relaxed);
    }
    subs
}

/// Sizes of several folders, one after another, each walked on every core.
/// The answer is in the order of `dirs`. `done(i)` runs as each finishes; a
/// cancelled run leaves the rest at zero.
pub fn sizes(dirs: &[PathBuf], cancel: &Arc<AtomicBool>, done: &(dyn Fn(usize, &Tally) + Sync)) -> Vec<Tally> {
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
    fn a_hard_link_counts_once_per_name_like_explorer() -> AppResult<()> {
        // WinSxS is full of these: the listing cannot tell two names of one
        // file apart without opening every file, so each name counts.
        let root = scratch("walk-hard")?;
        std::fs::write(root.join("one.bin"), vec![0u8; 1_000])?;
        std::fs::hard_link(root.join("one.bin"), root.join("two.bin"))?;
        let tally = dir_size(&root, &flag(false));
        assert_eq!((tally.bytes, tally.files), (2_000, 2));
        std::fs::remove_dir_all(&root)?;
        Ok(())
    }

    #[test]
    fn a_junction_given_as_the_root_is_not_entered_and_a_missing_one_is_skipped() -> AppResult<()> {
        let root = scratch("walk-root")?;
        let target = scratch("walk-root-target")?;
        std::fs::write(target.join("big.bin"), vec![0u8; 3_000])?;
        junction(&root.join("door"), &target)?;
        assert_eq!(dir_size(&root.join("door"), &flag(false)), Tally::default());
        assert_eq!(dir_size(&root, &flag(false)), Tally::default(), "the junction inside is dropped too");
        std::fs::remove_dir(root.join("door"))?;
        std::fs::remove_dir_all(&root)?;
        std::fs::remove_dir_all(&target)?;
        Ok(())
    }

    #[test]
    fn a_cancel_before_the_walk_counts_nothing_below_the_root() -> AppResult<()> {
        let root = scratch("walk-cancel")?;
        std::fs::create_dir_all(root.join("a"))?;
        std::fs::write(root.join("a").join("f.bin"), vec![0u8; 500])?;
        assert_eq!(dir_size(&root, &flag(true)), Tally::default());
        std::fs::remove_dir_all(&root)?;
        Ok(())
    }

    #[test]
    fn every_zero_byte_folder_is_hidden_unless_the_scan_was_cut_short() {
        assert!(is_empty_folder(0, false), "$RECYCLE.BIN, WindowsApps, an empty Games…");
        assert!(!is_empty_folder(4_096, false), "a folder with content is shown");
        assert!(!is_empty_folder(0, true), "unmeasured folders of a cancelled scan are not 'empty'");
    }
}
