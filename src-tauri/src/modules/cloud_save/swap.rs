//! Replaces a set of files as one step: all of them or none. Knows nothing
//! about saves; blocking.
//!
//! # Interface
//! - [`Swap::prepare`] writes every new file next to the one it replaces
//!   (same folder, so the later renames stay on one drive) and waits until it
//!   is on the disk. An error leaves no trace: no target was touched.
//! - [`Swap::commit`] then only renames: each old file steps aside, its
//!   replacement takes the name. When one refuses (locked by a game or a
//!   virus scanner), everything replaced so far is put back; the
//!   [`SwapError`] names the files for which even that failed. Old files go
//!   once all the new ones are in place.
//! - Dropping a `Swap` that was not committed removes what `prepare` wrote.
//! - [`is_leftover`]: a file of ours a power cut left behind; never a save.

use std::fs::{self, OpenOptions};
use std::io;
use std::path::{Path, PathBuf};
use std::time::Duration;

/// Starts the name of every file this module makes next to a target.
const MARK: &str = ".vanta-swap-";
/// A scanner may hold a fresh file for a moment: how often and how long a
/// rename is tried again before it counts as refused.
const RENAME_TRIES: u32 = 6;
const RENAME_PAUSE: Duration = Duration::from_millis(60);
/// `ERROR_ACCESS_DENIED`, `ERROR_SHARING_VIOLATION`, `ERROR_LOCK_VIOLATION`.
const HELD_BY_OTHERS: [i32; 3] = [5, 32, 33];

pub fn is_leftover(name: &str) -> bool {
    name.starts_with(MARK)
}

#[derive(Debug)]
struct Item {
    target: PathBuf,
    /// The new contents, waiting next to `target`.
    new: PathBuf,
    /// Where the old contents step aside.
    old: PathBuf,
}

#[derive(Debug)]
pub struct Swap {
    items: Vec<Item>,
    /// Folders `prepare` made, outermost first.
    made: Vec<PathBuf>,
    committed: bool,
}

#[derive(Debug)]
pub struct SwapError {
    pub cause: io::Error,
    /// Targets that could not be given their old contents back.
    pub stuck: Vec<PathBuf>,
}

impl Swap {
    /// `files`: `(new contents, target)`. Targets may exist or not; an
    /// existing one must be a plain file.
    pub fn prepare<'a>(files: impl IntoIterator<Item = (&'a Path, &'a Path)>) -> io::Result<Self> {
        let run = uuid::Uuid::new_v4().simple().to_string();
        let run = run.get(..8).unwrap_or(&run);
        let mut swap = Self { items: Vec::new(), made: Vec::new(), committed: false };
        for (index, (source, target)) in files.into_iter().enumerate() {
            let folder = target.parent().ok_or_else(|| io::Error::from(io::ErrorKind::InvalidInput))?;
            make_folders(folder, &mut swap.made)?;
            let item = Item {
                target: target.to_path_buf(),
                new: folder.join(format!("{MARK}{run}-{index}.new")),
                old: folder.join(format!("{MARK}{run}-{index}.old")),
            };
            let new = item.new.clone();
            // Listed first, so a copy that breaks off is removed too.
            swap.items.push(item);
            fs::copy(source, &new)?;
            OpenOptions::new().write(true).open(&new)?.sync_all()?;
        }
        Ok(swap)
    }

    /// Puts every new file in place; returns how many.
    pub fn commit(mut self) -> Result<usize, SwapError> {
        // Per item done: whether it had old contents.
        let mut had_old: Vec<bool> = Vec::with_capacity(self.items.len());
        for item in &self.items {
            match replace(item) {
                Ok(existed) => had_old.push(existed),
                Err((cause, put_back)) => {
                    let mut stuck: Vec<PathBuf> = if put_back { Vec::new() } else { vec![item.target.clone()] };
                    stuck.extend(undo(&self.items, &had_old));
                    return Err(SwapError { cause, stuck });
                }
            }
        }
        self.committed = true;
        for (item, _) in self.items.iter().zip(&had_old).filter(|(_, existed)| **existed) {
            if let Err(err) = remove_even_read_only(&item.old) {
                tracing::warn!(error = %err, "could not remove a replaced file");
            }
        }
        Ok(self.items.len())
    }
}

impl Drop for Swap {
    fn drop(&mut self) {
        if self.committed {
            return;
        }
        for item in &self.items {
            match remove_even_read_only(&item.new) {
                Err(err) if err.kind() != io::ErrorKind::NotFound => tracing::warn!(error = %err, "could not remove a prepared file"),
                _ => {}
            }
        }
        for folder in self.made.iter().rev() {
            // Fails while something is inside: then it is not ours to remove.
            drop(fs::remove_dir(folder));
        }
    }
}

/// Swaps one file in; `Ok(true)` when it had old contents. On an error the
/// flag says whether the target is as it was.
fn replace(item: &Item) -> Result<bool, (io::Error, bool)> {
    let existed = match fs::symlink_metadata(&item.target) {
        Ok(_) => true,
        Err(err) if err.kind() == io::ErrorKind::NotFound => false,
        Err(err) => return Err((err, true)),
    };
    if existed {
        rename(&item.target, &item.old).map_err(|err| (err, true))?;
    }
    match rename(&item.new, &item.target) {
        Ok(()) => Ok(existed),
        Err(err) => Err((err, !existed || rename(&item.old, &item.target).is_ok())),
    }
}

/// Gives the first `had_old.len()` targets their old contents back, newest
/// first; returns those that refused.
fn undo(items: &[Item], had_old: &[bool]) -> Vec<PathBuf> {
    items
        .iter()
        .zip(had_old)
        .rev()
        .filter(|(item, existed)| {
            let undone = if **existed { rename(&item.old, &item.target) } else { remove_even_read_only(&item.target) };
            undone.inspect_err(|err| tracing::error!(error = %err, "could not put a file back")).is_err()
        })
        .map(|(item, _)| item.target.clone())
        .collect()
}

/// Replaces `to` if it exists.
fn rename(from: &Path, to: &Path) -> io::Result<()> {
    for _ in 1..RENAME_TRIES {
        match fs::rename(from, to) {
            Err(err) if err.raw_os_error().is_some_and(|code| HELD_BY_OTHERS.contains(&code)) => std::thread::sleep(RENAME_PAUSE),
            done => return done,
        }
    }
    fs::rename(from, to)
}

/// `create_dir_all` that remembers the folders it made.
fn make_folders(folder: &Path, made: &mut Vec<PathBuf>) -> io::Result<()> {
    let missing: Vec<&Path> = folder.ancestors().take_while(|dir| !dir.as_os_str().is_empty() && !dir.exists()).collect();
    for dir in missing.into_iter().rev() {
        fs::create_dir(dir)?;
        made.push(dir.to_path_buf());
    }
    Ok(())
}

fn remove_even_read_only(path: &Path) -> io::Result<()> {
    let meta = fs::symlink_metadata(path)?;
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
    use std::os::windows::fs::OpenOptionsExt;

    use super::*;
    use crate::core::error::AppResult;
    use crate::core::test_support::scratch;

    /// `<base>\new\{a,b,c}` to go over `<base>\saves\…`, where `a` and `b`
    /// exist and `c` would be new in a folder that is not there yet.
    struct Bench {
        base: PathBuf,
        pairs: Vec<(PathBuf, PathBuf)>,
    }

    impl Bench {
        fn new(name: &str) -> AppResult<Self> {
            let base = scratch(name)?;
            let (new, saves) = (base.join("new"), base.join("saves"));
            fs::create_dir_all(&new)?;
            fs::create_dir_all(&saves)?;
            for file in ["a", "b", "c"] {
                fs::write(new.join(file), format!("new {file}"))?;
            }
            fs::write(saves.join("a.sav"), "old a")?;
            fs::write(saves.join("b.sav"), "old b")?;
            fs::write(saves.join("other.txt"), "mine")?;
            let pairs = vec![
                (new.join("a"), saves.join("a.sav")),
                (new.join("b"), saves.join("b.sav")),
                (new.join("c"), saves.join("slots").join("deep").join("c.sav")),
            ];
            Ok(Self { base, pairs })
        }

        fn prepare(&self) -> io::Result<Swap> {
            Swap::prepare(self.pairs.iter().map(|(source, target)| (source.as_path(), target.as_path())))
        }

        /// Every file under `saves`, by name, with its contents.
        fn saves(&self) -> AppResult<Vec<(String, String)>> {
            let mut found = Vec::new();
            let mut stack = vec![self.base.join("saves")];
            while let Some(dir) = stack.pop() {
                for entry in fs::read_dir(dir)? {
                    let path = entry?.path();
                    if path.is_dir() {
                        stack.push(path);
                    } else {
                        let name = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
                        found.push((name, fs::read_to_string(&path)?));
                    }
                }
            }
            found.sort();
            Ok(found)
        }

        fn clean(self) -> AppResult<()> {
            Ok(fs::remove_dir_all(self.base)?)
        }
    }

    fn listed(files: &[(&str, &str)]) -> Vec<(String, String)> {
        files.iter().map(|(name, text)| ((*name).to_owned(), (*text).to_owned())).collect()
    }

    const BEFORE: [(&str, &str); 3] = [("a.sav", "old a"), ("b.sav", "old b"), ("other.txt", "mine")];

    #[test]
    fn all_files_change_at_once_and_nothing_is_left_behind() -> AppResult<()> {
        let bench = Bench::new("swap-all")?;
        let swap = bench.prepare()?;
        let touched = bench.saves()?.into_iter().filter(|(name, _)| !is_leftover(name)).collect::<Vec<_>>();
        assert_eq!(touched, listed(&BEFORE), "preparing changes no save");
        assert_eq!(swap.commit().map_err(|e| e.cause)?, 3);
        assert_eq!(bench.saves()?, listed(&[("a.sav", "new a"), ("b.sav", "new b"), ("c.sav", "new c"), ("other.txt", "mine")]));
        bench.clean()
    }

    #[test]
    fn a_swap_that_is_not_committed_leaves_no_trace() -> AppResult<()> {
        let bench = Bench::new("swap-drop")?;
        drop(bench.prepare()?);
        assert_eq!(bench.saves()?, listed(&BEFORE));
        assert!(!bench.base.join("saves").join("slots").exists(), "folders it made are gone too");

        fs::remove_file(bench.base.join("new").join("c"))?;
        assert!(bench.prepare().is_err(), "the last file cannot be read");
        assert_eq!(bench.saves()?, listed(&BEFORE), "the first ones were not touched");
        bench.clean()
    }

    /// The old restore replaced file after file: a locked one in the middle
    /// left saves of two different games behind.
    #[test]
    fn one_locked_file_puts_every_other_back() -> AppResult<()> {
        let bench = Bench::new("swap-locked")?;
        let held = OpenOptions::new().read(true).share_mode(0x1).open(bench.base.join("saves").join("b.sav"))?;
        let failed = bench.prepare()?.commit();
        assert!(failed.is_err_and(|e| e.stuck.is_empty()), "refused, and undone completely");
        drop(held);
        assert_eq!(bench.saves()?, listed(&BEFORE));

        // The new file is last in line: what was new goes again as well.
        let deep = bench.base.join("saves").join("slots").join("deep");
        fs::create_dir_all(&deep)?;
        fs::write(deep.join("c.sav"), "old c")?;
        let held = OpenOptions::new().read(true).share_mode(0x1).open(deep.join("c.sav"))?;
        assert!(bench.prepare()?.commit().is_err_and(|e| e.stuck.is_empty()));
        drop(held);
        assert_eq!(bench.saves()?, listed(&[("a.sav", "old a"), ("b.sav", "old b"), ("c.sav", "old c"), ("other.txt", "mine")]));
        bench.clean()
    }

    #[test]
    fn a_read_only_save_is_replaced_like_any_other() -> AppResult<()> {
        let bench = Bench::new("swap-readonly")?;
        let save = bench.base.join("saves").join("a.sav");
        let mut read_only = fs::metadata(&save)?.permissions();
        read_only.set_readonly(true);
        fs::set_permissions(&save, read_only)?;
        assert_eq!(bench.prepare()?.commit().map_err(|e| e.cause)?, 3);
        assert_eq!(fs::read_to_string(&save)?, "new a");
        assert!(bench.saves()?.iter().all(|(name, _)| !is_leftover(name)), "the old read-only file went as well");
        bench.clean()
    }

    #[test]
    fn a_file_held_for_a_moment_is_waited_for() -> AppResult<()> {
        let bench = Bench::new("swap-moment")?;
        let held = OpenOptions::new().read(true).share_mode(0x1).open(bench.base.join("saves").join("a.sav"))?;
        let letting_go = std::thread::spawn(move || {
            std::thread::sleep(RENAME_PAUSE * 2);
            drop(held);
        });
        assert_eq!(bench.prepare()?.commit().map_err(|e| e.cause)?, 3, "a virus scanner is no reason to fail");
        drop(letting_go.join());
        bench.clean()
    }
}
