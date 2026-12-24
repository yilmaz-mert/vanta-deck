//! The module's files on this computer: `%LOCALAPPDATA%\VantaDeck\modules\clawdstage`.
//! Not under the app's own local data: that folder goes before the
//! uninstaller's last step, which still needs the program
//! (`windows/installer-hooks.nsh`). Blocking.

use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;

use super::lock::{Download, LICENCE, Lock};
use super::model::ClawdstageError;
use crate::core::error::AppResult;
use crate::core::setup_files::BLOCKED_CODES;
use crate::core::sidecar::{LockedBinary, PinnedBinary};

/// A closing program (or a virus scan) gets the time to let go of a file.
const TRIES: u32 = 10;
const PAUSE: Duration = Duration::from_millis(500);

pub struct Package {
    pub dir: PathBuf,
    pub lock: Lock,
}

impl Package {
    pub fn program(&self) -> PathBuf {
        self.dir.join(&self.lock.program.name)
    }

    /// Some version of it is there. Whether it is the pinned one says [`Self::open`].
    pub fn is_there(&self) -> bool {
        self.program().is_file()
    }

    /// The pinned program, held so that nobody can change it; `None` when it
    /// is not there or is another one (Vanta Deck was updated since).
    pub fn open(&self) -> AppResult<Option<LockedBinary>> {
        let binary = PinnedBinary::new(self.program(), "ClawdStage", self.lock.program.pin()?);
        match LockedBinary::open(&binary) {
            Ok(held) => Ok(Some(held)),
            Err(err) => {
                tracing::info!(error = %err, "the installed ClawdStage is not the pinned one");
                Ok(None)
            }
        }
    }

    /// Puts the downloaded files in place, in [`Lock::downloads`]' order. All
    /// of them are checked before the first one is written.
    pub fn place(&self, files: &[Vec<u8>]) -> AppResult<()> {
        let wanted: Vec<&Download> = self.lock.downloads().collect();
        if files.len() != wanted.len() || !wanted.iter().zip(files).all(|(download, bytes)| download.matches(bytes)) {
            tracing::warn!("a downloaded file of ClawdStage is not the pinned one");
            return Err(ClawdstageError::DownloadMismatch.into());
        }
        fs::create_dir_all(&self.dir)?;
        write(&self.dir, LICENCE.0, LICENCE.1.as_bytes())?;
        for (download, bytes) in wanted.iter().zip(files) {
            write(&self.dir, &download.name, bytes)?;
        }
        // Read back: a virus scanner may have taken it out of the folder at once.
        if self.open()?.is_some() { Ok(()) } else { Err(ClawdstageError::Antivirus.into()) }
    }

    /// Deletes what [`Self::place`] wrote, by name, and the folders that are
    /// empty then. Whatever else lies there stays.
    pub fn remove(&self) -> AppResult<()> {
        let names = self.lock.downloads().map(|download| download.name.as_str()).chain([LICENCE.0]);
        let ours: Vec<PathBuf> = names.flat_map(|name| [self.dir.join(name), self.dir.join(format!("{name}.new"))]).collect();
        for left in (0..TRIES).rev() {
            let failed = ours.iter().filter_map(|file| fs::remove_file(file).err()).find(|err| err.kind() != io::ErrorKind::NotFound);
            match failed {
                None => break,
                Some(err) if left == 0 => {
                    tracing::warn!(error = %err, "a file of ClawdStage could not be deleted");
                    return Err(ClawdstageError::FilesLeft.into());
                }
                Some(_) => std::thread::sleep(PAUSE),
            }
        }
        // `modules` and `VantaDeck` too, once nothing else is in them.
        for folder in self.dir.ancestors().take(3) {
            if fs::remove_dir(folder).is_err() {
                break;
            }
        }
        Ok(())
    }
}

/// On the disk first, then renamed: never half a file under its name.
fn write(dir: &Path, name: &str, bytes: &[u8]) -> AppResult<()> {
    let new = dir.join(format!("{name}.new"));
    let written = (|| -> io::Result<()> {
        let mut file = fs::File::create(&new)?;
        file.write_all(bytes)?;
        file.sync_all()?;
        drop(file);
        fs::rename(&new, dir.join(name))
    })();
    written.map_err(|err| match err.raw_os_error() {
        Some(code) if BLOCKED_CODES.contains(&code) => ClawdstageError::Antivirus.into(),
        _ => err.into(),
    })
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use crate::core::setup_files::sha256_hex;
    use crate::core::test_support::scratch;

    /// Three small files in the place of the real ones.
    pub fn package(root: &Path) -> AppResult<(Package, Vec<Vec<u8>>)> {
        let mut lock = Lock::load()?;
        let files: Vec<Vec<u8>> = [b"one".to_vec(), b"two".to_vec(), b"program".to_vec()].into();
        for (download, bytes) in lock.licences.iter_mut().chain([&mut lock.program]).zip(&files) {
            download.sha256 = sha256_hex(bytes);
            download.size = bytes.len() as u64;
        }
        Ok((Package { dir: root.join("VantaDeck").join("modules").join("clawdstage"), lock }, files))
    }

    #[test]
    fn it_is_installed_whole_with_its_licences_and_goes_with_its_folders() -> AppResult<()> {
        let root = scratch("clawd-package")?;
        let (package, files) = package(&root)?;
        assert!(!package.is_there() && package.open()?.is_none());
        package.place(&files)?;
        assert!(package.is_there() && package.open()?.is_some());
        let mut names: Vec<String> = fs::read_dir(&package.dir)?.filter_map(Result::ok).map(|e| e.file_name().to_string_lossy().into_owned()).collect();
        names.sort();
        assert_eq!(names, ["LICENSE.txt", "RUST-STANDARD-LIBRARY-LICENSES.html", "THIRD-PARTY-LICENSES.txt", "clawdstage-cli.exe"]);
        // Over an older one, too.
        package.place(&files)?;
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
        assert!(package.place(&files).is_err());
        assert!(package.place(&files[..2]).is_err(), "a download that broke off");
        assert!(!package.dir.exists());
        Ok(fs::remove_dir_all(root)?)
    }

    #[test]
    fn another_version_is_there_but_is_not_run() -> AppResult<()> {
        let root = scratch("clawd-package")?;
        let (package, files) = package(&root)?;
        package.place(&files)?;
        fs::write(package.program(), b"older 1")?;
        assert!(package.is_there() && package.open()?.is_none());
        Ok(fs::remove_dir_all(root)?)
    }

    /// The uninstaller of Vanta Deck deletes them by name as well.
    #[test]
    fn the_uninstaller_knows_every_file() -> AppResult<()> {
        let hook = include_str!("../../../windows/installer-hooks.nsh");
        let lock = Lock::load()?;
        for name in lock.downloads().map(|download| download.name.as_str()).chain([LICENCE.0]) {
            assert!(hook.contains(&format!("Delete \"$0\\{name}\"")), "{name}");
        }
        assert!(hook.contains(r"$LOCALAPPDATA\VantaDeck\modules\clawdstage"));
        Ok(())
    }

    #[test]
    fn what_somebody_else_put_there_stays() -> AppResult<()> {
        let root = scratch("clawd-package")?;
        let (package, files) = package(&root)?;
        package.place(&files)?;
        fs::write(package.dir.join("mine.txt"), b"x")?;
        package.remove()?;
        assert!(package.dir.join("mine.txt").exists() && !package.is_there());
        Ok(fs::remove_dir_all(root)?)
    }
}
