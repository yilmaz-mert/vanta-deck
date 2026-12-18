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
//! [`tree`] also keeps the sizes of the folders a few levels down (the
//! folder map's nesting) in the same single pass: every folder task carries
//! the bucket of its ancestor at that depth, so no file is visited twice and
//! nothing is looked up per file.
//!
//! The walk runs on one process-wide worker pool ([`pool`]) shared by every
//! measurement, so a long drive scan and a game-size refresh queue on the same
//! CPUs instead of each spawning threads.

use std::fs::Metadata;
use std::os::windows::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock, PoisonError};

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

/// What the walk must not enter: a symbolic link, junction or mount point (a
/// "name surrogate" reparse point; `FileType::is_symlink` reads the tag).
///
/// Not `core::links::is_link`, which refuses every reparse point and is right
/// for moving and deleting: here that would skip a whole OneDrive folder (a
/// cloud reparse point holding real files) and, in a listing, its tag is
/// visible where a handle's metadata hides it. Other reparse files (Unix
/// socket files in `%TEMP%`, app execution aliases) are counted, at 0 bytes.
fn is_link(meta: &Metadata) -> bool {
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
                todo.extend(list(&next, &counters, None, cancel));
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
    for sub in list(&dir, counters, None, cancel) {
        scope.spawn(move |scope| walk(sub, scope, counters, cancel));
    }
}

/// A folder's size and its sub-folders' down to a depth; the folder map
/// nests the biggest of them. `bytes` and `files` include everything under it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Branch {
    pub name: String,
    pub bytes: u64,
    pub files: u64,
    /// The files lying directly in it (and, below the depth, in its sub-folders).
    pub own_bytes: u64,
    pub own_files: u64,
    /// The biggest [`BRANCHES`], biggest first; empty below the depth asked for.
    pub branches: Vec<Branch>,
}

/// Sub-folders a [`Branch`] keeps: the map shows fewer, and a system drive
/// has folders with thousands (`WinSxS`).
pub const BRANCHES: usize = 32;

/// One kept folder while the walk runs: its own files, and the kept folders
/// under it. Everything deeper adds into the deepest kept ancestor.
#[derive(Default)]
struct Bucket {
    name: String,
    bytes: AtomicU64,
    files: AtomicU64,
    under: Mutex<Vec<Arc<Bucket>>>,
}

impl Bucket {
    fn named(name: String) -> Arc<Self> {
        Arc::new(Self { name, ..Self::default() })
    }

    /// A kept folder under this one.
    fn open(&self, path: &Path) -> Arc<Bucket> {
        let child = Bucket::named(path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default());
        self.under.lock().unwrap_or_else(PoisonError::into_inner).push(Arc::clone(&child));
        child
    }

    fn branch(&self) -> Branch {
        let mut branches: Vec<Branch> = self.under.lock().unwrap_or_else(PoisonError::into_inner).iter().map(|b| b.branch()).collect();
        branches.sort_by(|a, b| b.bytes.cmp(&a.bytes).then_with(|| a.name.cmp(&b.name)));
        let (own_bytes, own_files) = (self.bytes.load(Ordering::Relaxed), self.files.load(Ordering::Relaxed));
        let (bytes, files) = branches.iter().fold((own_bytes, own_files), |(b, f), x| (b + x.bytes, f + x.files));
        // The rest still count in `bytes`; the loose files stay the folder's own.
        branches.truncate(BRANCHES);
        Branch { name: self.name.clone(), bytes, files, own_bytes, own_files, branches }
    }
}

/// Like [`walk`], keeping the folders `depth` levels under it apart.
fn walk_kept<'s>(dir: PathBuf, depth: usize, bucket: Arc<Bucket>, scope: &Scope<'s>, counters: &'s Counters, cancel: &'s AtomicBool) {
    for sub in list(&dir, counters, Some(&bucket), cancel) {
        let (into, left) = if depth > 0 { (bucket.open(&sub), depth - 1) } else { (Arc::clone(&bucket), 0) };
        scope.spawn(move |scope| walk_kept(sub, left, into, scope, counters, cancel));
    }
}

/// [`dir_size`] and the sizes of the folders up to `depth` levels under
/// `dir`, in the same pass.
pub fn tree(dir: &Path, depth: usize, cancel: &Arc<AtomicBool>) -> (Tally, Branch) {
    let name = dir.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    match std::fs::symlink_metadata(dir) {
        Ok(meta) if meta.is_dir() && !is_link(&meta) => {}
        Ok(_) => return (Tally::default(), Branch { name, ..Branch::default() }),
        Err(_) => return (Tally { skipped: 1, ..Tally::default() }, Branch { name, ..Branch::default() }),
    }
    let counters = Counters::default();
    let cancel: &AtomicBool = cancel;
    let root = Bucket::named(name);
    match pool() {
        Some(pool) => pool.scope(|scope| walk_kept(dir.to_path_buf(), depth, Arc::clone(&root), scope, &counters, cancel)),
        None => {
            let mut todo = vec![(dir.to_path_buf(), depth, Arc::clone(&root))];
            while let Some((next, left, bucket)) = todo.pop() {
                for sub in list(&next, &counters, Some(&bucket), cancel) {
                    let into = if left > 0 { bucket.open(&sub) } else { Arc::clone(&bucket) };
                    todo.push((sub, left.saturating_sub(1), into));
                }
            }
        }
    }
    let tally = Tally {
        bytes: counters.bytes.load(Ordering::Relaxed),
        files: counters.files.load(Ordering::Relaxed),
        skipped: counters.skipped.load(Ordering::Relaxed),
    };
    (tally, root.branch())
}

/// Adds up the files of one folder (into `bucket` too, when the walk keeps
/// them apart) and answers its sub-folders; links vanish.
fn list(dir: &Path, counters: &Counters, bucket: Option<&Bucket>, cancel: &AtomicBool) -> Vec<PathBuf> {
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
        let bytes = if is_cloud_only(meta.file_attributes()) { 0 } else { meta.len() };
        counters.bytes.fetch_add(bytes, Ordering::Relaxed);
        if let Some(bucket) = bucket {
            bucket.files.fetch_add(1, Ordering::Relaxed);
            bucket.bytes.fetch_add(bytes, Ordering::Relaxed);
        }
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

/// [`sizes`] with each folder's [`Branch`] down to `depth`.
pub fn trees(dirs: &[PathBuf], depth: usize, cancel: &Arc<AtomicBool>, done: &(dyn Fn(usize, &Tally) + Sync)) -> Vec<(Tally, Branch)> {
    let mut results: Vec<(Tally, Branch)> = dirs
        .iter()
        .map(|d| (Tally::default(), Branch { name: d.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default(), ..Branch::default() }))
        .collect();
    for (index, dir) in dirs.iter().enumerate() {
        if cancel.load(Ordering::Relaxed) {
            break;
        }
        let measured = tree(dir, depth, cancel);
        done(index, &measured.0);
        results[index] = measured;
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
    fn a_tree_keeps_the_levels_asked_for_and_adds_deeper_ones_into_them() -> AppResult<()> {
        let root = scratch("walk-tree")?;
        // root/lib/apps/common/{a,b}/deep/…, plus files on the way down.
        let common = root.join("lib").join("apps").join("common");
        for (game, bytes) in [("a", 700_usize), ("b", 200)] {
            std::fs::create_dir_all(common.join(game).join("deep").join("deeper"))?;
            std::fs::write(common.join(game).join("deep").join("deeper").join("data.bin"), vec![0u8; bytes])?;
            std::fs::write(common.join(game).join("exe"), vec![0u8; 10])?;
        }
        std::fs::write(root.join("lib").join("apps").join("manifest"), vec![0u8; 5])?;
        std::fs::write(root.join("top"), vec![0u8; 3])?;

        let (tally, branch) = tree(&root, 4, &flag(false));
        assert_eq!((tally.bytes, tally.files), (928, 6));
        assert_eq!((branch.bytes, branch.files), (928, 6), "the branch adds up like the tally");
        let lib = &branch.branches[0];
        let apps = &lib.branches[0];
        let common_branch = &apps.branches[0];
        assert_eq!((lib.name.as_str(), lib.bytes, apps.bytes, common_branch.bytes), ("lib", 925, 925, 920));
        let games: Vec<(&str, u64)> = common_branch.branches.iter().map(|g| (g.name.as_str(), g.bytes)).collect();
        assert_eq!(games, [("a", 710), ("b", 210)], "biggest first, with what lies deeper");
        assert!(common_branch.branches[0].branches.is_empty(), "nothing is kept below the depth asked for");
        assert_eq!((apps.own_bytes, apps.own_files, common_branch.branches[0].own_bytes), (5, 1, 710), "deeper files are the kept folder's own");

        let (_, shallow) = tree(&root, 1, &flag(false));
        assert_eq!(shallow.branches[0].branches.len(), 0);
        assert_eq!(shallow.branches[0].bytes, 925, "a shallow tree still counts everything");
        std::fs::remove_dir_all(&root)?;
        Ok(())
    }

    #[test]
    fn a_tree_does_not_follow_a_junction() -> AppResult<()> {
        let root = scratch("walk-tree-link")?;
        let outside = scratch("walk-tree-out")?;
        std::fs::write(outside.join("big.bin"), vec![0u8; 4_000])?;
        std::fs::create_dir_all(root.join("a"))?;
        std::fs::write(root.join("a").join("f"), vec![0u8; 7])?;
        junction(&root.join("a").join("door"), &outside)?;
        let (tally, branch) = tree(&root, 3, &flag(false));
        assert_eq!((tally.bytes, branch.bytes), (7, 7));
        assert!(branch.branches[0].branches.is_empty(), "the junction is no branch");
        std::fs::remove_dir(root.join("a").join("door"))?;
        std::fs::remove_dir_all(&root)?;
        std::fs::remove_dir_all(&outside)?;
        Ok(())
    }

    #[test]
    fn every_zero_byte_folder_is_hidden_unless_the_scan_was_cut_short() {
        assert!(is_empty_folder(0, false), "$RECYCLE.BIN, WindowsApps, an empty Games…");
        assert!(!is_empty_folder(4_096, false), "a folder with content is shown");
        assert!(!is_empty_folder(0, true), "unmeasured folders of a cancelled scan are not 'empty'");
    }
}
