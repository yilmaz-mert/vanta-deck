//! Deletes a folder with everything in it, for good. Shared by the library
//! (removing a game, Step 15.9) and the torrent module (an unfinished
//! install); both decide first that the folder may go.
//!
//! # Interface
//! - [`tree_size`]: what [`remove_tree`] would delete. Reads only.
//! - [`remove_tree`]: deletes it, as far as Windows lets the user.
//! - [`remove_file`], [`remove_folder`]: one file, one empty folder, also a
//!   read-only one (`folder_move` and the torrent module delete the files of
//!   their own lists with them).
//! - [`holds_something`]: whether anything but empty folders is in one.
//!
//! Links and junctions are never entered and never deleted: the folder that
//! holds one stays. A file that is locked or that the user may not delete
//! stays too, and is counted with the reason Windows gave ([`Removal`]);
//! nothing is elevated, nothing goes to the Recycle Bin (it would not make
//! room). A drive that is gone in the middle of it is no deletion
//! ([`Removal::drive_gone`]). What stayed is logged here, for every caller.
//! All blocking.

use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::fs::{self, Metadata};
use std::io;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use super::folder_move::drive_is_there;
use super::links::is_link;

/// The waits between the tries while files stay: a virus scan or a closing
/// program gets the time to let go of them.
const FILE_PAUSES: [Duration; 4] = [Duration::from_millis(500), Duration::from_millis(800), Duration::from_millis(1_200), Duration::from_millis(1_500)];
/// The one wait when only empty folders stay: they are worth no more.
const FOLDER_PAUSE: Duration = Duration::from_millis(700);
/// No new try after this long. The closing app waits 5 s for a removal
/// (`MOVE_STOP_WAIT` in `library::service`): stay below that.
const LONGEST_WAIT: Duration = Duration::from_millis(4_500);
/// Names kept of the files that stayed.
const NAMES: usize = 3;
/// `ERROR_SHARING_VIOLATION` and `ERROR_LOCK_VIOLATION`.
const HELD_OPEN: [i32; 2] = [32, 33];

/// What is in a folder now.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct TreeSize {
    pub files: u64,
    pub bytes: u64,
    /// Links and junctions: they stay, and so does the folder.
    pub links: u64,
}

/// What [`remove_tree`] did.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Removal {
    pub files: u64,
    pub freed_bytes: u64,
    /// Files still there, each counted once; the folders above them are not.
    /// A folder that could not be looked into counts as one.
    pub left: u64,
    /// Those of `left` that another program holds open. Windows refused the
    /// others ([`Self::refused`]).
    pub held: u64,
    /// Links and junctions, left on purpose.
    pub links: u64,
    /// Some of the files that stayed, relative to the folder.
    pub names: Vec<String>,
    /// No file and no link is left, but a folder without anything in it is
    /// (a program works in it, for example).
    pub empty_folders: bool,
    /// The drive cannot be reached any more. Whatever was not deleted before
    /// is still on it, and nothing can be said about it.
    pub drive_gone: bool,
}

impl Removal {
    /// Files Windows did not let go for another reason than being open: no
    /// permission, but also a program that runs from the file. Its error does
    /// not tell the two apart.
    pub fn refused(&self) -> u64 {
        self.left - self.held
    }

    /// Nothing of what was in the folder is left; empty folders may be.
    pub fn is_done(&self) -> bool {
        self.left == 0 && self.links == 0 && !self.drive_gone
    }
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

/// Whether `root` holds a file, a link or a folder that cannot be looked into:
/// anything but empty folders. A folder that is gone holds nothing.
pub fn holds_something(root: &Path) -> bool {
    let mut open = vec![root.to_path_buf()];
    while let Some(dir) = open.pop() {
        let read = match fs::read_dir(&dir) {
            Ok(read) => read,
            Err(err) if err.kind() == io::ErrorKind::NotFound => continue,
            Err(_) => return true,
        };
        for entry in read {
            match entry.and_then(|entry| Ok((entry.path(), entry.metadata()?))) {
                Ok((path, meta)) if meta.is_dir() && !is_link(&meta) => open.push(path),
                _ => return true,
            }
        }
    }
    false
}

/// Deletes the files under `root`, then the folders that became empty, `root`
/// last. While files stay it tries those a few more times (at most about
/// 4.5 s); empty folders get one more try, links none. Another try never
/// touches what came into the folder since: that is somebody else's.
/// `root` must be a real folder (a link deletes nothing); one that is already
/// gone is done.
pub fn remove_tree(root: &Path) -> Removal {
    let mut work = Work::new(root);
    work.walk(root);
    work.sweep();
    let began = Instant::now();
    let mut file_pauses = FILE_PAUSES.into_iter();
    let mut folder_pause = Some(FOLDER_PAUSE);
    loop {
        let pause = if work.left() > 0 {
            file_pauses.next()
        } else if work.empty_folders {
            folder_pause.take()
        } else {
            None
        };
        let Some(pause) = pause.filter(|pause| began.elapsed() + *pause <= LONGEST_WAIT) else { break };
        std::thread::sleep(pause);
        work.again();
    }
    let removal = work.outcome();
    let Removal { files, left, held, links, drive_gone, .. } = removal;
    if !removal.is_done() {
        tracing::warn!(files, left, held, refused = removal.refused(), links, drive_gone, file = ?removal.names.join(" | "), "not everything in a folder could be deleted");
    } else if removal.empty_folders {
        tracing::info!(files, "a folder was emptied, but Windows keeps the empty folder for now");
    }
    removal
}

/// Why something stayed.
#[derive(Clone, Copy)]
struct Stayed {
    /// Another program holds it open.
    held: bool,
    /// A folder that could not be looked into.
    unread: bool,
}

/// One deletion: what went, and what is still there to be tried again.
struct Work<'a> {
    root: &'a Path,
    files: u64,
    freed_bytes: u64,
    /// By path, so that nothing is counted twice.
    stayed: BTreeMap<PathBuf, Stayed>,
    links: BTreeSet<PathBuf>,
    /// The folders still there, each before the ones inside it.
    folders: Vec<PathBuf>,
    /// Those of them something new came into: a program still writes there.
    filled: BTreeSet<PathBuf>,
    /// A folder without anything in it could not be deleted.
    empty_folders: bool,
}

impl<'a> Work<'a> {
    fn new(root: &'a Path) -> Self {
        Self { root, files: 0, freed_bytes: 0, stayed: BTreeMap::new(), links: BTreeSet::new(), folders: Vec::new(), filled: BTreeSet::new(), empty_folders: false }
    }

    fn left(&self) -> usize {
        self.stayed.len() + self.filled.len()
    }

    fn stays(&mut self, path: PathBuf, err: &io::Error, unread: bool) {
        self.stayed.insert(path, Stayed { held: is_held(err), unread });
    }

    /// Deletes every file from `top` down and notes the folders.
    fn walk(&mut self, top: &Path) {
        let mut open = vec![top.to_path_buf()];
        while let Some(dir) = open.pop() {
            // Asked again right before it is entered: it may have been swapped for a link.
            let read = match fs::symlink_metadata(&dir) {
                Ok(meta) if is_link(&meta) => {
                    self.links.insert(dir);
                    continue;
                }
                Ok(_) => fs::read_dir(&dir),
                Err(err) => Err(err),
            };
            let read = match read {
                Ok(read) => read,
                Err(err) if err.kind() == io::ErrorKind::NotFound => continue,
                Err(err) => {
                    self.stays(dir, &err, true);
                    continue;
                }
            };
            for entry in read {
                match entry.and_then(|entry| Ok((entry.path(), entry.file_type()?))) {
                    Ok((path, kind)) if kind.is_dir() => open.push(path),
                    Ok((path, _)) => self.file(path),
                    // What is in the rest of it is not known, so it is not empty.
                    Err(err) => self.stays(dir.clone(), &err, true),
                }
            }
            self.folders.push(dir);
        }
    }

    fn file(&mut self, path: PathBuf) {
        let removed = match fs::symlink_metadata(&path) {
            Ok(meta) if is_link(&meta) => {
                self.links.insert(path);
                return;
            }
            // A folder took its name since: not ours to go into.
            Ok(meta) if meta.is_dir() => return,
            Ok(meta) => remove_file(&path, &meta).map(|()| meta.len()),
            Err(err) => Err(err),
        };
        match removed {
            Ok(bytes) => {
                self.files += 1;
                self.freed_bytes = self.freed_bytes.saturating_add(bytes);
            }
            Err(err) if err.kind() == io::ErrorKind::NotFound => {}
            Err(err) => self.stays(path, &err, false),
        }
    }

    /// Tries once more, only what stayed. A folder nobody could look into has
    /// to be gone through as a whole.
    fn again(&mut self) {
        for (path, Stayed { unread, .. }) in std::mem::take(&mut self.stayed) {
            if unread { self.walk(&path) } else { self.file(path) }
        }
        self.sweep();
    }

    /// Deletes the noted folders that are empty, the innermost first.
    fn sweep(&mut self) {
        self.empty_folders = false;
        self.filled.clear();
        // Folders in which something stayed: trying to delete them is no use.
        let around = |path: &Path| path.parent().map(Path::to_path_buf);
        let mut full: HashSet<PathBuf> = self.links.iter().filter_map(|link| around(link)).collect();
        for (path, Stayed { unread, .. }) in &self.stayed {
            full.extend(if *unread { Some(path.clone()) } else { around(path) });
            full.extend(around(path));
        }
        // One read a second time stands in the list twice.
        let mut seen = HashSet::new();
        let mut kept: Vec<PathBuf> = Vec::new();
        for dir in std::mem::take(&mut self.folders).into_iter().rev() {
            if !seen.insert(dir.clone()) {
                continue;
            }
            if !full.contains(&dir) {
                // Swapped for a link: Windows would delete that.
                if fs::symlink_metadata(&dir).is_ok_and(|meta| is_link(&meta)) {
                    full.extend(around(&dir));
                    self.links.insert(dir);
                    continue;
                }
                match remove_folder(&dir).map_err(|err| err.kind()) {
                    Ok(()) | Err(io::ErrorKind::NotFound) => continue,
                    Err(io::ErrorKind::DirectoryNotEmpty) => {
                        self.filled.insert(dir.clone());
                    }
                    Err(_) => self.empty_folders = true,
                }
            }
            full.extend(around(&dir));
            kept.push(dir);
        }
        kept.reverse();
        self.folders = kept;
    }

    fn outcome(self) -> Removal {
        let Self { root, files, freed_bytes, stayed, links, filled, .. } = self;
        let name = |path: &Path| {
            let rest = path.strip_prefix(root).ok().filter(|rest| !rest.as_os_str().is_empty()).or(path.file_name().map(Path::new));
            rest.unwrap_or(path).to_string_lossy().into_owned()
        };
        let mut removal = Removal {
            files,
            freed_bytes,
            left: (stayed.len() + filled.len()) as u64,
            held: (stayed.values().filter(|why| why.held).count() + filled.len()) as u64,
            links: links.len() as u64,
            names: stayed.keys().chain(&filled).take(NAMES).map(|path| name(path)).collect(),
            empty_folders: false,
            drive_gone: !drive_is_there(root),
        };
        // A drive that was away for a moment had nothing to delete then: look
        // at what is there now before anybody forgets the folder.
        if removal.is_done() && root.exists() {
            let TreeSize { files, links, .. } = tree_size(root);
            (removal.left, removal.held, removal.links) = (files, files, links);
            removal.empty_folders = removal.is_done();
        }
        removal
    }
}

fn is_held(err: &io::Error) -> bool {
    err.raw_os_error().is_some_and(|os| HELD_OPEN.contains(&os))
}

/// Deletes one file, also a read-only one.
pub fn remove_file(path: &Path, meta: &Metadata) -> io::Result<()> {
    if meta.permissions().readonly() {
        clear_read_only(path, meta)?;
    }
    fs::remove_file(path)
}

/// Deletes one empty folder, also a read-only one. Never call it on a link.
pub fn remove_folder(dir: &Path) -> io::Result<()> {
    let Err(err) = fs::remove_dir(dir) else { return Ok(()) };
    match fs::symlink_metadata(dir) {
        Ok(meta) if meta.permissions().readonly() && !is_link(&meta) => {
            clear_read_only(dir, &meta)?;
            fs::remove_dir(dir)
        }
        _ => Err(err),
    }
}

fn clear_read_only(path: &Path, meta: &Metadata) -> io::Result<()> {
    let mut writable = meta.permissions();
    #[allow(clippy::permissions_set_readonly_false)] // Windows: only clears the read-only attribute.
    writable.set_readonly(false);
    fs::set_permissions(path, writable)
}

#[cfg(test)]
mod tests {
    use std::fs::OpenOptions;
    use std::os::windows::fs::OpenOptionsExt;

    use super::*;
    use crate::core::error::AppResult;
    use crate::core::test_support::{drive_away, end_program, junction, program_in, scratch, shell};

    fn read_only(path: &Path) -> AppResult<()> {
        let mut marked = fs::metadata(path)?.permissions();
        marked.set_readonly(true);
        fs::set_permissions(path, marked)?;
        Ok(())
    }

    fn game(base: &Path) -> AppResult<PathBuf> {
        let dir = base.join("Hades");
        fs::create_dir_all(dir.join("x64").join("data"))?;
        fs::create_dir_all(dir.join("empty"))?;
        fs::write(dir.join("readme.txt"), b"hello")?;
        fs::write(dir.join("x64").join("data").join("big.pak"), vec![1_u8; 1_000])?;
        read_only(&dir.join("readme.txt"))?;
        Ok(dir)
    }

    #[test]
    fn everything_goes_also_read_only_files_and_empty_folders() -> AppResult<()> {
        let base = scratch("remove-all")?;
        let dir = game(&base)?;
        fs::create_dir(base.join("Hades II"))?;
        assert_eq!(tree_size(&dir), TreeSize { files: 2, bytes: 1_005, links: 0 });
        assert_eq!(remove_tree(&dir), Removal { files: 2, freed_bytes: 1_005, ..Removal::default() });
        assert!(!dir.exists() && base.join("Hades II").is_dir(), "only that folder");
        assert_eq!(remove_tree(&dir), Removal::default(), "already gone");
        fs::remove_dir_all(base)?;
        Ok(())
    }

    #[test]
    fn a_read_only_folder_goes_like_a_read_only_file() -> AppResult<()> {
        let base = scratch("remove-read-only")?;
        let dir = game(&base)?;
        for marked in [dir.join("empty"), dir.join("x64"), dir.clone()] {
            read_only(&marked)?;
        }
        assert_eq!(remove_tree(&dir), Removal { files: 2, freed_bytes: 1_005, ..Removal::default() });
        assert!(!dir.exists());
        fs::remove_dir_all(base)?;
        Ok(())
    }

    #[test]
    fn a_folder_a_program_works_in_stays_empty_and_that_is_done() -> AppResult<()> {
        let base = scratch("remove-worked-in")?;
        let dir = game(&base)?;
        let program = program_in(&shell(), &dir)?;
        let began = Instant::now();
        let removal = remove_tree(&dir);
        let took = began.elapsed();
        end_program(program)?;
        assert_eq!(removal, Removal { files: 2, freed_bytes: 1_005, empty_folders: true, ..Removal::default() });
        assert!(removal.is_done() && took < Duration::from_secs(3), "one short second try: {took:?}");
        assert!(dir.is_dir() && fs::read_dir(&dir)?.next().is_none());
        assert_eq!(remove_tree(&dir), Removal::default(), "once the program is gone");
        assert!(!dir.exists());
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
        let began = Instant::now();
        let removal = remove_tree(&dir);
        assert_eq!(removal, Removal { files: 2, freed_bytes: 1_005, links: 1, ..Removal::default() }, "a link, not a file that failed");
        assert!(!removal.is_done() && began.elapsed() < FILE_PAUSES[0], "waiting changes nothing about a link");
        assert!(fs::symlink_metadata(&link).is_ok_and(|m| is_link(&m)));
        assert_eq!(fs::read(outside.join("precious.txt"))?, b"keep me");
        fs::remove_dir(&link)?;

        let alias = base.join("alias");
        junction(&alias, &outside)?;
        assert_eq!(remove_tree(&alias), Removal { links: 1, ..Removal::default() }, "a root that is a link deletes nothing");
        assert!(outside.join("precious.txt").exists());
        fs::remove_dir(&alias)?;
        fs::remove_dir_all(base)?;
        Ok(())
    }

    #[test]
    fn a_held_file_is_counted_once_with_its_name_and_reason() -> AppResult<()> {
        let base = scratch("remove-locked")?;
        let dir = game(&base)?;
        let held = OpenOptions::new().read(true).share_mode(0x1).open(dir.join("x64").join("data").join("big.pak"))?;
        let began = Instant::now();
        let removal = remove_tree(&dir);
        assert!(began.elapsed() < Duration::from_secs(5), "the closing app waits no longer");
        assert_eq!(removal, Removal { files: 1, freed_bytes: 5, left: 1, held: 1, names: vec![r"x64\data\big.pak".into()], ..Removal::default() });
        assert_eq!(removal.refused(), 0);
        drop(held);
        assert_eq!(remove_tree(&dir), Removal { files: 1, freed_bytes: 1_000, ..Removal::default() }, "once it is free");
        fs::remove_dir_all(base)?;
        Ok(())
    }

    #[test]
    fn a_file_that_is_let_go_after_a_moment_is_deleted_after_all() -> AppResult<()> {
        let base = scratch("remove-late")?;
        let dir = game(&base)?;
        let held = OpenOptions::new().read(true).share_mode(0x1).open(dir.join("readme.txt"))?;
        let scan = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(1_500));
            drop(held);
        });
        assert_eq!(remove_tree(&dir), Removal { files: 2, freed_bytes: 1_005, ..Removal::default() });
        assert!(scan.join().is_ok() && !dir.exists());
        fs::remove_dir_all(base)?;
        Ok(())
    }

    /// What an install writes into the folder while a file of the old game is
    /// still held open is not the old game's.
    #[test]
    fn another_try_leaves_alone_what_came_in_since() -> AppResult<()> {
        let base = scratch("remove-retry")?;
        let dir = game(&base)?;
        let old = dir.join("x64").join("data").join("big.pak");
        let held = OpenOptions::new().read(true).share_mode(0x1).open(&old)?;
        let new = [dir.join("setup.tmp"), dir.join("x64").join("data").join("new.pak"), dir.join("bin").join("new.exe")];
        let written = new.clone();
        let install = std::thread::spawn(move || -> io::Result<()> {
            std::thread::sleep(Duration::from_millis(200));
            for file in &written {
                fs::create_dir_all(file.parent().unwrap_or(Path::new("")))?;
                fs::write(file, b"the new game")?;
            }
            drop(held);
            Ok(())
        });
        let removal = remove_tree(&dir);
        assert!(install.join().is_ok_and(|written| written.is_ok()));
        assert!(!old.exists(), "what stayed was tried again");
        assert!(new.iter().all(|file| file.exists()), "nothing else was");
        assert!(!removal.is_done() && removal.held == removal.left && removal.left > 0, "the folder is not empty: {removal:?}");
        assert_eq!((removal.files, removal.freed_bytes), (2, 1_005));
        fs::remove_dir_all(base)?;
        Ok(())
    }

    #[test]
    fn a_drive_that_is_gone_is_not_a_folder_that_was_deleted() -> AppResult<()> {
        let base = scratch("remove-away")?;
        if let Some(away) = drive_away() {
            let removal = remove_tree(&away.join("Games").join("Hades"));
            assert!(removal.drive_gone && !removal.is_done(), "{removal:?}");
        }
        assert!(remove_tree(&base.join("gone")).is_done(), "the drive is there: the folder is gone");
        fs::remove_dir_all(base)?;
        Ok(())
    }

    #[test]
    fn a_folder_with_only_empty_folders_holds_nothing() -> AppResult<()> {
        let base = scratch("holds")?;
        let dir = game(&base)?;
        assert!(holds_something(&dir));
        assert!(!holds_something(&dir.join("empty")) && !holds_something(&dir.join("gone")));
        let around = base.join("around");
        fs::create_dir_all(around.join("a").join("b"))?;
        assert!(!holds_something(&around), "at any depth");
        junction(&around.join("a").join("link"), &dir)?;
        assert!(holds_something(&around), "a link is something");
        fs::remove_dir(around.join("a").join("link"))?;
        fs::remove_dir_all(base)?;
        Ok(())
    }

    /// A program that runs from the folder gives the same error as a missing permission.
    #[test]
    fn a_running_program_is_refused_not_held_open() -> AppResult<()> {
        let base = scratch("remove-running")?;
        let dir = game(&base)?;
        let exe = dir.join("game.exe");
        fs::copy(shell(), &exe)?;
        let program = program_in(&exe, &base)?;
        let removal = remove_tree(&dir);
        end_program(program)?;
        assert_eq!((removal.files, removal.left, removal.held, removal.refused()), (2, 1, 0, 1));
        assert_eq!(removal.names, ["game.exe"]);
        assert!(remove_tree(&dir).is_done());
        fs::remove_dir_all(base)?;
        Ok(())
    }
}
