//! The module's files on this computer: `%LOCALAPPDATA%\VantaDeck\modules\clawdstage`.
//! Not under the app's own local data: that folder goes before the
//! uninstaller's last step, which still needs the program
//! (`windows/installer-hooks.nsh`). Blocking.
//!
//! Which version belongs there: the one of the signed note beside it, if that
//! is newer than the one this build brings along, or else that one. The note
//! is read and its signature checked again before every start.
//!
//! An update sets the files aside as `.old` until the new version has run.
//! `.old` of the program is written last and deleted first: with it there the
//! others are whole.

use std::fs;
use std::io::{self, Read, Write};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use super::lock::{LICENCE, Lock};
use super::model::ClawdstageError;
use super::release::{self, Found, NOTE, NOTE_LIMIT, NOTE_SIGNATURE, Release, Trust};
use crate::core::error::AppResult;
use crate::core::setup_files::BLOCKED_CODES;
use crate::core::sidecar::{LockedBinary, PinnedBinary};

/// A closing program (or a virus scan) gets the time to let go of a file.
const TRIES: u32 = 10;
const PAUSE: Duration = Duration::from_millis(if cfg!(test) { 20 } else { 500 });
/// Windows' words for a file somebody else holds right now.
const HELD_CODES: [i32; 3] = [5, 32, 33];

pub struct Package {
    pub dir: PathBuf,
    /// The version this build brings along; the names of the files are the
    /// same in every other one.
    ours: Arc<Lock>,
    trust: Trust,
    /// The version that belongs there, once it was looked up.
    now: Mutex<Option<Arc<Lock>>>,
}

impl Package {
    pub fn new(dir: PathBuf, ours: Lock, trust: Trust) -> Self {
        Self { dir, ours: Arc::new(ours), trust, now: Mutex::default() }
    }

    pub fn ours(&self) -> &Lock {
        &self.ours
    }

    pub fn trust(&self) -> Trust {
        self.trust
    }

    /// The version that belongs there, as of the last look at the disk.
    pub fn lock(&self) -> Arc<Lock> {
        let known = self.now.lock().unwrap_or_else(PoisonError::into_inner).clone();
        known.unwrap_or_else(|| self.look().unwrap_or_else(|_| Arc::clone(&self.ours)))
    }

    /// The same, from the disk. A note that cannot be read right now is an
    /// error, not a missing one: an older version would take the place of the newer.
    pub fn look(&self) -> AppResult<Arc<Lock>> {
        let newer = match self.noted()? {
            Some((note, signature)) => match release::read(note, signature, self.trust, &self.ours) {
                Ok(Found::Fits(release)) => Some(release.lock).filter(|lock| super::lock::newer(&lock.version, &self.ours.version)),
                Ok(Found::NeedsApp { .. }) => None,
                Err(why) => {
                    tracing::warn!(why, "the note of the installed ClawdStage does not count");
                    None
                }
            },
            None => None,
        };
        let lock = newer.map_or_else(|| Arc::clone(&self.ours), Arc::new);
        *self.now.lock().unwrap_or_else(PoisonError::into_inner) = Some(Arc::clone(&lock));
        Ok(lock)
    }

    fn noted(&self) -> AppResult<Option<(Vec<u8>, Vec<u8>)>> {
        let read = |name: &str| -> io::Result<Option<Vec<u8>>> {
            let file = match fs::File::open(self.dir.join(name)) {
                Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(None),
                file => file?,
            };
            let mut bytes = Vec::new();
            file.take(NOTE_LIMIT as u64 + 1).read_to_end(&mut bytes)?;
            Ok(Some(bytes).filter(|bytes| bytes.len() <= NOTE_LIMIT))
        };
        Ok(read(NOTE)?.zip(read(NOTE_SIGNATURE)?))
    }

    pub fn program(&self) -> PathBuf {
        self.dir.join(&self.ours.program.name)
    }

    /// Some version of it is there. Whether it is the pinned one says [`Self::open`].
    pub fn is_there(&self) -> bool {
        self.program().is_file()
    }

    /// The program that belongs there, held so that nobody can change it;
    /// `None` when it is not there or is another one (Vanta Deck was updated
    /// since, or an update of ClawdStage broke off).
    pub fn open(&self) -> AppResult<Option<LockedBinary>> {
        let binary = PinnedBinary::new(self.program(), "ClawdStage", self.look()?.program.pin()?);
        match LockedBinary::open(&binary) {
            Ok(held) => Ok(Some(held)),
            Err(err) => {
                tracing::info!(error = %err, "the installed ClawdStage is not the pinned one");
                Ok(None)
            }
        }
    }

    /// Puts the downloaded files of `lock` ([`Self::lock`]) in place, in
    /// [`Lock::downloads`]' order. All of them are checked before the first
    /// one is written.
    pub fn place(&self, lock: &Lock, files: &[Vec<u8>]) -> AppResult<()> {
        check(lock, files)?;
        fs::create_dir_all(&self.dir)?;
        if lock.version == self.ours.version {
            // It takes the place of whatever was updated to before.
            self.forget_old()?;
            delete(&[self.dir.join(NOTE), self.dir.join(NOTE_SIGNATURE)])?;
        }
        self.write_all(lock, files)?;
        // Read back: a virus scanner may have taken it out of the folder at once.
        if self.open()?.is_some() { Ok(()) } else { Err(ClawdstageError::Antivirus.into()) }
    }

    fn write_all(&self, lock: &Lock, files: &[Vec<u8>]) -> AppResult<()> {
        self.write(LICENCE.0, "", LICENCE.1.as_bytes())?;
        lock.downloads().zip(files).try_for_each(|(download, bytes)| self.write(&download.name, "", bytes))
    }

    /// Another version, with its note, in the place of this one, which is set
    /// aside; back again at once if that does not work. Nothing of it may run.
    pub fn replace(&self, release: &Release, files: &[Vec<u8>]) -> AppResult<()> {
        check(&release.lock, files)?;
        // What an update before this one has set aside did run; this one may not have.
        if !self.has_old() {
            // One that is held right now is no reason to go on without a way back.
            match patiently(|| fs::read(self.program())) {
                Ok(program) if self.look()?.program.matches(&program) => self.set_aside()?,
                Ok(_) => {}
                Err(err) if err.kind() == io::ErrorKind::NotFound => {}
                Err(err) => return Err(err.into()),
            }
        }
        let placed = (|| {
            self.write(NOTE, "", &release.note)?;
            self.write(NOTE_SIGNATURE, "", &release.signature)?;
            self.write_all(&release.lock, files)?;
            let whole = self.open()?.is_some() && self.lock().version == release.lock.version;
            if whole { Ok(()) } else { Err(ClawdstageError::Antivirus.into()) }
        })();
        if placed.is_err() && self.has_old() {
            self.restore()?;
        }
        placed
    }

    /// An update has not proved itself yet.
    pub fn has_old(&self) -> bool {
        self.old(&self.ours.program.name).is_file()
    }

    fn old(&self, name: &str) -> PathBuf {
        self.dir.join(format!("{name}.old"))
    }

    fn set_aside(&self) -> AppResult<()> {
        for name in self.names() {
            match fs::read(self.dir.join(name)) {
                Ok(bytes) => self.write(name, ".old", &bytes)?,
                Err(err) if err.kind() == io::ErrorKind::NotFound => delete(&[self.old(name)])?,
                Err(err) => return Err(err.into()),
            }
        }
        Ok(())
    }

    /// The files set aside, back in place. Copies, so that it can be done
    /// again when it breaks off.
    pub fn restore(&self) -> AppResult<()> {
        for name in self.names() {
            match fs::read(self.old(name)) {
                Ok(bytes) => self.write(name, "", &bytes)?,
                Err(err) if err.kind() == io::ErrorKind::NotFound => delete(&[self.dir.join(name)])?,
                Err(err) => return Err(err.into()),
            }
        }
        self.look()?;
        // It is back; what is left over only takes room.
        if let Err(err) = self.forget_old() {
            tracing::warn!(error = %err, "the files that were set aside are still there");
        }
        Ok(())
    }

    pub fn forget_old(&self) -> AppResult<()> {
        delete(&[self.old(&self.ours.program.name)])?;
        delete(&self.names().map(|name| self.old(name)).collect::<Vec<_>>())
    }

    /// Every file of ours there, the program last.
    fn names(&self) -> impl Iterator<Item = &str> {
        [NOTE, NOTE_SIGNATURE, LICENCE.0].into_iter().chain(self.ours.downloads().map(|download| download.name.as_str()))
    }

    /// On the disk first, then renamed: never half a file under its name.
    fn write(&self, name: &str, suffix: &str, bytes: &[u8]) -> AppResult<()> {
        let new = self.dir.join(format!("{name}.new"));
        let written = (|| -> io::Result<()> {
            let mut file = fs::File::create(&new)?;
            file.write_all(bytes)?;
            file.sync_all()?;
            drop(file);
            patiently(|| fs::rename(&new, self.dir.join(format!("{name}{suffix}"))))
        })();
        written.map_err(|err| match err.raw_os_error() {
            Some(code) if BLOCKED_CODES.contains(&code) => ClawdstageError::Antivirus.into(),
            _ => err.into(),
        })
    }

    /// Deletes what this module wrote, by name, and the folders that are
    /// empty then. Whatever else lies there stays. The program goes first: as
    /// long as it is there, so is the note that says it is the right one.
    pub fn remove(&self) -> AppResult<()> {
        let all = |name: &str| ["", ".new", ".old"].map(|suffix| self.dir.join(format!("{name}{suffix}")));
        delete(&all(&self.ours.program.name))?;
        let deleted = delete(&self.names().flat_map(all).collect::<Vec<_>>());
        *self.now.lock().unwrap_or_else(PoisonError::into_inner) = None;
        deleted?;
        // `modules` and `VantaDeck` too, once nothing else is in them.
        for folder in self.dir.ancestors().take(3) {
            if fs::remove_dir(folder).is_err() {
                break;
            }
        }
        Ok(())
    }
}

/// Whether these are the files of `lock`, to the byte.
pub fn check(lock: &Lock, files: &[Vec<u8>]) -> AppResult<()> {
    if files.len() == lock.downloads().count() && lock.downloads().zip(files).all(|(download, bytes)| download.matches(bytes)) {
        return Ok(());
    }
    tracing::warn!("a downloaded file of ClawdStage is not the pinned one");
    Err(ClawdstageError::DownloadMismatch.into())
}

/// Those that are there.
fn delete(files: &[PathBuf]) -> AppResult<()> {
    for left in (0..TRIES).rev() {
        let failed = files.iter().filter_map(|file| fs::remove_file(file).err()).find(|err| err.kind() != io::ErrorKind::NotFound);
        match failed {
            None => break,
            Some(err) if left == 0 => {
                tracing::warn!(error = %err, "a file of ClawdStage could not be deleted");
                return Err(ClawdstageError::FilesLeft.into());
            }
            Some(_) => std::thread::sleep(PAUSE),
        }
    }
    Ok(())
}

/// Again and again while somebody else holds the file.
fn patiently<T>(mut work: impl FnMut() -> io::Result<T>) -> io::Result<T> {
    let mut left = TRIES;
    loop {
        left -= 1;
        match work() {
            Err(err) if left > 0 && err.raw_os_error().is_some_and(|code| HELD_CODES.contains(&code)) => std::thread::sleep(PAUSE),
            done => return done,
        }
    }
}

#[cfg(test)]
pub mod tests {
    use std::path::Path;

    use super::*;
    use crate::core::setup_files::sha256_hex;
    use crate::core::test_support::scratch;

    /// Three small files in the place of the real ones.
    pub fn small(program: &str) -> AppResult<(Lock, Vec<Vec<u8>>)> {
        let mut lock = Lock::load()?;
        let files: Vec<Vec<u8>> = [b"one".to_vec(), b"two".to_vec(), program.into()].into();
        for (download, bytes) in lock.licences.iter_mut().chain([&mut lock.program]).zip(&files) {
            download.sha256 = sha256_hex(bytes);
            download.size = bytes.len() as u64;
        }
        Ok((lock, files))
    }

    /// `signed` is the signature of everything here.
    pub fn trusting(_: &[u8], signature: &[u8]) -> bool {
        signature == b"signed"
    }

    fn dir(root: &Path) -> PathBuf {
        root.join("VantaDeck").join("modules").join("clawdstage")
    }

    pub fn package(root: &Path) -> AppResult<(Package, Vec<Vec<u8>>)> {
        let (lock, files) = small("program")?;
        Ok((Package::new(dir(root), lock, trusting), files))
    }

    /// Another version of it, its program with these bytes.
    pub fn release(version: &str, program: &str) -> AppResult<(Release, Vec<Vec<u8>>)> {
        let (lock, files) = small(program)?;
        match release::read(release::tests::note(&lock, version, 1), b"signed".to_vec(), trusting, &lock) {
            Ok(Found::Fits(release)) => Ok((*release, files)),
            other => Err(io::Error::other(format!("{other:?}")).into()),
        }
    }

    fn names(package: &Package) -> AppResult<Vec<String>> {
        let mut names: Vec<String> = fs::read_dir(&package.dir)?.filter_map(Result::ok).map(|e| e.file_name().to_string_lossy().into_owned()).collect();
        names.sort();
        Ok(names)
    }

    const FIRST: [&str; 4] = ["LICENSE.txt", "RUST-STANDARD-LIBRARY-LICENSES.html", "THIRD-PARTY-LICENSES.txt", "clawdstage-cli.exe"];

    #[test]
    fn it_is_installed_whole_with_its_licences_and_goes_with_its_folders() -> AppResult<()> {
        let root = scratch("clawd-package")?;
        let (package, files) = package(&root)?;
        assert!(!package.is_there() && package.open()?.is_none());
        package.place(&package.lock(), &files)?;
        assert!(package.is_there() && package.open()?.is_some());
        assert_eq!(names(&package)?, FIRST);
        // Over an older one, too.
        package.place(&package.lock(), &files)?;
        package.remove()?;
        assert!(!root.join("VantaDeck").exists());
        package.remove()?;
        Ok(fs::remove_dir_all(root)?)
    }

    #[test]
    fn one_wrong_file_and_nothing_is_written() -> AppResult<()> {
        let root = scratch("clawd-package")?;
        let (package, mut files) = package(&root)?;
        if let Some(program) = files.last_mut() {
            program.push(0);
        }
        assert!(package.place(&package.lock(), &files).is_err());
        assert!(package.place(&package.lock(), &files[..2]).is_err(), "a download that broke off");
        assert!(!package.dir.exists());
        Ok(fs::remove_dir_all(root)?)
    }

    #[test]
    fn another_version_is_there_but_is_not_run() -> AppResult<()> {
        let root = scratch("clawd-package")?;
        let (package, files) = package(&root)?;
        package.place(&package.lock(), &files)?;
        fs::write(package.program(), b"older 1")?;
        assert!(package.is_there() && package.open()?.is_none());
        Ok(fs::remove_dir_all(root)?)
    }

    #[test]
    fn an_update_counts_from_then_on_and_its_signature_every_time() -> AppResult<()> {
        let root = scratch("clawd-package")?;
        let (package, files) = package(&root)?;
        package.place(&package.lock(), &files)?;
        let (release, newer) = release("9.0.0", "newer")?;
        assert!(package.replace(&release, &files).is_err(), "not its files");
        assert!(!package.has_old() && package.open()?.is_some());
        package.replace(&release, &newer)?;
        assert_eq!((package.lock().version.as_str(), fs::read(package.program())?.as_slice()), ("9.0.0", b"newer".as_slice()));
        assert!(package.has_old());
        package.forget_old()?;
        assert_eq!(names(&package)?, ["LICENSE.txt", "RUST-STANDARD-LIBRARY-LICENSES.html", "THIRD-PARTY-LICENSES.txt", "clawdstage-cli.exe", NOTE, NOTE_SIGNATURE]);

        // The next start of Vanta Deck, and one that brings a newer version along itself.
        let (ours, _) = small("program")?;
        let again = Package::new(dir(&root), ours.clone(), trusting);
        assert!(again.lock().version == "9.0.0" && again.open()?.is_some());
        let later = Package::new(dir(&root), Lock { version: "9.0.1".into(), ..ours }, trusting);
        assert!(later.lock().version == "9.0.1" && later.open()?.is_none());
        later.place(&later.lock(), &files)?;
        assert_eq!(names(&later)?, FIRST, "the note goes with what it was for");

        package.replace(&release, &newer)?;
        fs::write(package.dir.join(NOTE_SIGNATURE), "forged")?;
        assert!(package.open()?.is_none());
        assert_eq!(package.lock().version, package.ours().version);
        package.remove()?;
        assert!(!root.join("VantaDeck").exists());
        Ok(fs::remove_dir_all(root)?)
    }

    #[test]
    fn what_was_set_aside_comes_back_whole() -> AppResult<()> {
        let root = scratch("clawd-package")?;
        let (package, files) = package(&root)?;
        package.place(&package.lock(), &files)?;
        let (second, newer) = release("9.0.0", "newer")?;
        package.replace(&second, &newer)?;
        package.restore()?;
        assert_eq!(names(&package)?, FIRST);
        assert!(package.open()?.is_some() && package.lock().version == package.ours().version);

        package.replace(&second, &newer)?;
        package.forget_old()?;
        let (third, newest) = release("9.1.0", "newest")?;
        package.replace(&third, &newest)?;
        let (fourth, last) = release("9.2.0", "last")?;
        // The third never ran: the second is what is known to work.
        package.replace(&fourth, &last)?;
        assert_eq!(package.lock().version, "9.2.0");
        package.restore()?;
        assert!(package.open()?.is_some() && !package.has_old());
        assert_eq!(package.lock().version, "9.0.0");
        Ok(fs::remove_dir_all(root)?)
    }

    /// Whoever writes a file lets nobody else read it.
    #[test]
    fn without_a_way_back_nothing_is_replaced() -> AppResult<()> {
        use std::os::windows::fs::OpenOptionsExt;
        let root = scratch("clawd-package")?;
        let (package, files) = package(&root)?;
        package.place(&package.lock(), &files)?;
        let (release, newer) = release("9.0.0", "newer")?;
        let held = fs::OpenOptions::new().read(true).share_mode(0).open(package.program())?;
        assert!(package.replace(&release, &newer).is_err());
        drop(held);
        assert_eq!(names(&package)?, FIRST);
        assert!(package.open()?.is_some());
        Ok(fs::remove_dir_all(root)?)
    }

    #[test]
    fn a_removal_that_breaks_off_leaves_the_note_with_the_program() -> AppResult<()> {
        let root = scratch("clawd-package")?;
        let (package, files) = package(&root)?;
        package.place(&package.lock(), &files)?;
        let (release, newer) = release("9.0.0", "newer")?;
        package.replace(&release, &newer)?;
        let held = package.open()?;
        assert!(held.is_some() && package.remove().is_err());
        drop(held);
        assert!(package.open()?.is_some() && package.lock().version == "9.0.0");
        package.remove()?;
        assert!(!root.join("VantaDeck").exists());
        Ok(fs::remove_dir_all(root)?)
    }

    #[test]
    fn an_update_that_cannot_be_written_leaves_the_old_one() -> AppResult<()> {
        let root = scratch("clawd-package")?;
        let (package, files) = package(&root)?;
        package.place(&package.lock(), &files)?;
        let (release, newer) = release("9.0.0", "newer")?;
        // Held like a file that is being scanned: it can be read, but not replaced.
        let held = LockedBinary::open(&PinnedBinary::new(package.program(), "ClawdStage", package.lock().program.pin()?))?;
        assert!(package.replace(&release, &newer).is_err());
        drop(held);
        // Not even that could be written back, but what is needed for it stays.
        assert!(package.has_old());
        package.restore()?;
        assert!(package.open()?.is_some() && package.lock().version == package.ours().version);
        Ok(fs::remove_dir_all(root)?)
    }

    /// The uninstaller of Vanta Deck deletes them by name as well.
    #[test]
    fn the_uninstaller_knows_every_file() -> AppResult<()> {
        let hook = include_str!("../../../windows/installer-hooks.nsh");
        let (package, _) = package(Path::new("C:\\"))?;
        for name in package.names() {
            for suffix in ["", ".new", ".old"] {
                assert!(hook.contains(&format!("Delete \"$0\\{name}{suffix}\"")), "{name}{suffix}");
            }
        }
        assert!(hook.contains(r"$LOCALAPPDATA\VantaDeck\modules\clawdstage"));
        Ok(())
    }

    #[test]
    fn what_somebody_else_put_there_stays() -> AppResult<()> {
        let root = scratch("clawd-package")?;
        let (package, files) = package(&root)?;
        package.place(&package.lock(), &files)?;
        fs::write(package.dir.join("mine.txt"), b"x")?;
        package.remove()?;
        assert!(package.dir.join("mine.txt").exists() && !package.is_there());
        Ok(fs::remove_dir_all(root)?)
    }
}
