//! The tool's files on this computer: `$APPLOCALDATA/fitgirl/`. One folder
//! for each version (`0.3.0/`, with its signed note beside the program) and
//! the tool's own database. Blocking.
//!
//! A version is downloaded into `<version>.new` and gets its own name only once
//! it has answered: until then it does not count, however the app ends. The one
//! before it stays that long.

use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;

use super::model::ToolError;
use super::release::{self, Found, LICENCE, LICENCES, NOTE, NOTE_SIGNATURE, PROGRAM, Release};
use crate::core::error::{AppError, AppResult};
use crate::core::setup_files::BLOCKED_CODES;
use crate::core::sidecar::{LockedBinary, PinnedBinary};
use crate::core::signed_release::{Trust, number};

/// A virus scan gets the time to let go of a file.
const TRIES: u32 = 10;
const PAUSE: Duration = Duration::from_millis(if cfg!(test) { 20 } else { 500 });
/// Windows' words for a file somebody else holds right now.
const HELD_CODES: [i32; 3] = [5, 32, 33];
const NEW: &str = ".new";
const DATABASE: &str = "fitgirl.db";

pub struct Package {
    root: PathBuf,
    trust: Trust,
}

/// A version whose signature and bytes were checked, held so that it cannot change.
#[derive(Debug)]
pub struct Installed {
    pub version: String,
    pub program: LockedBinary,
}

impl Package {
    pub fn new(root: PathBuf, trust: Trust) -> Self {
        Self { root, trust }
    }

    pub fn trust(&self) -> Trust {
        self.trust
    }

    pub fn database(&self) -> PathBuf {
        self.root.join(DATABASE)
    }

    /// The versions there are, the newest first. Whether they are whole says [`Self::installed`].
    fn versions(&self) -> Vec<String> {
        let entries = fs::read_dir(&self.root).into_iter().flatten().filter_map(Result::ok);
        let mut versions: Vec<_> = entries.filter_map(|entry| entry.file_name().into_string().ok()).filter_map(|name| Some((number(&name)?, name))).collect();
        versions.sort_by(|a, b| b.cmp(a));
        versions.into_iter().map(|(_, name)| name).collect()
    }

    /// Only the name of the newest folder: for the page.
    pub fn version(&self) -> Option<String> {
        self.versions().into_iter().next()
    }

    /// The newest version that is whole and signed.
    pub fn installed(&self) -> Option<Installed> {
        self.versions().into_iter().find_map(|version| match self.open(&version) {
            Ok(program) => Some(Installed { version, program }),
            Err(err) => {
                tracing::warn!(version, error = %err, "a version of the catalog's tool cannot be used");
                None
            }
        })
    }

    /// The newest version that was signed for us, also if its program is gone
    /// or held: no older one may take its place.
    pub fn floor(&self) -> Option<String> {
        self.versions().into_iter().find(|version| self.noted(&self.root.join(version), version).is_ok())
    }

    /// The signed note beside the program of `version` in `dir`.
    fn noted(&self, dir: &Path, version: &str) -> AppResult<Release> {
        match release::read(fs::read(dir.join(NOTE))?, fs::read(dir.join(NOTE_SIGNATURE))?, self.trust) {
            Ok(Found::Fits(release)) if release.version == version => Ok(release),
            _ => Err(ToolError::Signature.into()),
        }
    }

    fn open(&self, version: &str) -> AppResult<LockedBinary> {
        self.open_in(&self.root.join(version), version)
    }

    fn open_in(&self, dir: &Path, version: &str) -> AppResult<LockedBinary> {
        let release = self.noted(dir, version)?;
        let program = release.files.last().ok_or(ToolError::Signature)?;
        LockedBinary::open(&PinnedBinary::new(dir.join(PROGRAM), "fitgirl-sync", program.pin()?))
    }

    fn new_of(&self, version: &str) -> PathBuf {
        self.root.join(format!("{version}{NEW}"))
    }

    /// Writes the downloaded files of `release` to try them. All of them are
    /// checked before the first one is written. It counts after [`Self::accept`].
    pub fn place(&self, release: &Release, files: &[Vec<u8>]) -> AppResult<Installed> {
        if files.len() != release.files.len() || !release.files.iter().zip(files).all(|(file, bytes)| file.matches(bytes)) {
            return Err(ToolError::Signature.into());
        }
        let new = self.new_of(&release.version);
        clear(&new)?;
        let written = (|| -> io::Result<()> {
            fs::create_dir_all(&new)?;
            write(&new.join(LICENCE.0), LICENCE.1.as_bytes())?;
            write(&new.join(NOTE), &release.note)?;
            write(&new.join(NOTE_SIGNATURE), &release.signature)?;
            release.files.iter().zip(files).try_for_each(|(file, bytes)| write(&new.join(&file.name), bytes))
        })();
        if let Err(err) = written {
            // What was written of it only takes room.
            let _ = clear(&new);
            return Err(told(err));
        }
        // Read back: a virus scanner may have taken it out of the folder at once.
        match self.open_in(&new, &release.version) {
            Ok(program) => Ok(Installed { version: release.version.clone(), program }),
            Err(err) => {
                tracing::warn!(error = %err, "the tool that was just written cannot be opened");
                Err(ToolError::Antivirus.into())
            }
        }
    }

    /// The version that was placed has answered: from now on it counts.
    /// Nobody may hold its program any more.
    pub fn accept(&self, version: &str) -> AppResult<()> {
        let dir = self.root.join(version);
        clear(&dir)?;
        patiently(|| fs::rename(self.new_of(version), &dir)).map_err(told)
    }

    /// The version that was placed does not work here.
    pub fn discard(&self, version: &str) -> AppResult<()> {
        Ok(clear(&self.new_of(version))?)
    }

    /// Every other version goes, whole or not.
    pub fn keep_only(&self, version: &str) {
        let names = fs::read_dir(&self.root).into_iter().flatten().filter_map(Result::ok).filter_map(|entry| entry.file_name().into_string().ok());
        for name in names.filter(|name| name != version && number(name.trim_end_matches(NEW)).is_some()) {
            if let Err(err) = clear(&self.root.join(&name)) {
                tracing::warn!(version = name, error = %err, "an older version of the catalog's tool is still there");
            }
        }
    }

    /// The tool reads the whole archive again after this.
    pub fn forget_database(&self) -> AppResult<()> {
        for suffix in ["", "-wal", "-shm", "-journal"] {
            delete(&self.root.join(format!("{DATABASE}{suffix}")))?;
        }
        Ok(())
    }
}

fn told(err: io::Error) -> AppError {
    let blocked = err.raw_os_error().is_some_and(|code| BLOCKED_CODES.contains(&code));
    if blocked { ToolError::Antivirus.into() } else { err.into() }
}

/// Deletes the files a version has, by name, and its folder. The program goes
/// first: without it the version does not count.
fn clear(dir: &Path) -> io::Result<()> {
    for name in [PROGRAM, NOTE, NOTE_SIGNATURE, LICENCE.0].into_iter().chain(LICENCES) {
        delete(&dir.join(name))?;
    }
    absent(patiently(|| fs::remove_dir(dir)))
}

fn delete(file: &Path) -> io::Result<()> {
    absent(patiently(|| fs::remove_file(file)))
}

fn absent(done: io::Result<()>) -> io::Result<()> {
    done.or_else(|err| if err.kind() == io::ErrorKind::NotFound { Ok(()) } else { Err(err) })
}

fn write(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let mut file = fs::File::create(path)?;
    file.write_all(bytes)?;
    file.sync_all()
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
    use super::super::release::tests::{note, trusting};
    use super::*;
    use crate::core::test_support::scratch;

    pub fn release(version: &str, program: &str) -> AppResult<(Release, Vec<Vec<u8>>)> {
        let files = LICENCES.map(|name| name.as_bytes().to_vec()).into_iter().chain([program.into()]).collect();
        match release::read(note(version, 1, program.as_bytes()), b"signed".to_vec(), trusting) {
            Ok(Found::Fits(release)) => Ok((release, files)),
            other => Err(io::Error::other(format!("{other:?}")).into()),
        }
    }

    /// Placed, and it has answered.
    pub fn put(package: &Package, version: &str, program: &str) -> AppResult<()> {
        let (release, files) = release(version, program)?;
        drop(package.place(&release, &files)?);
        package.accept(version)
    }

    fn names(dir: &Path) -> AppResult<Vec<String>> {
        let mut names: Vec<String> = fs::read_dir(dir)?.filter_map(Result::ok).map(|e| e.file_name().to_string_lossy().into_owned()).collect();
        names.sort();
        Ok(names)
    }

    #[test]
    fn a_version_is_placed_whole_beside_the_one_before() -> AppResult<()> {
        let root = scratch("fitgirl-package")?;
        let package = Package::new(root.join("fitgirl"), trusting);
        assert!(package.installed().is_none() && package.version().is_none());
        put(&package, "0.3.0", "first")?;
        put(&package, "0.10.0", "second")?;
        assert_eq!(package.installed().map(|i| i.version).as_deref(), Some("0.10.0"), "compared as numbers");
        assert_eq!(names(&root.join("fitgirl"))?, ["0.10.0", "0.3.0"]);
        assert_eq!(names(&root.join("fitgirl").join("0.3.0"))?.len(), 6, "the licences and the note are beside it");
        package.keep_only("0.10.0");
        assert_eq!(names(&root.join("fitgirl"))?, ["0.10.0"]);
        Ok(fs::remove_dir_all(root)?)
    }

    #[test]
    fn a_download_that_broke_off_is_never_a_version() -> AppResult<()> {
        let root = scratch("fitgirl-package")?;
        let package = Package::new(root.join("fitgirl"), trusting);
        let (first, mut files) = release("0.3.0", "first")?;
        assert!(package.place(&first, &files[..2]).is_err());
        if let Some(program) = files.last_mut() {
            program.push(0);
        }
        assert!(package.place(&first, &files).is_err());
        assert!(!root.join("fitgirl").exists());

        // The app was closed in the middle of writing it.
        let half = root.join("fitgirl").join("0.3.0.new");
        fs::create_dir_all(&half)?;
        fs::write(half.join(PROGRAM), "fir")?;
        assert!(package.installed().is_none() && package.version().is_none());
        files.last_mut().map(Vec::pop);
        drop(package.place(&first, &files)?);
        assert!(package.installed().is_none() && package.version().is_none(), "whole, but it has not answered yet");
        package.accept("0.3.0")?;
        assert_eq!(names(&root.join("fitgirl"))?, ["0.3.0"]);
        Ok(fs::remove_dir_all(root)?)
    }

    #[test]
    fn a_version_that_was_changed_does_not_run_and_the_one_before_does() -> AppResult<()> {
        let root = scratch("fitgirl-package")?;
        let package = Package::new(root.join("fitgirl"), trusting);
        for version in ["0.3.0", "0.4.0"] {
            put(&package, version, version)?;
        }
        let of = |file: &str| root.join("fitgirl").join("0.4.0").join(file);
        fs::write(of(PROGRAM), "0.4.1")?;
        assert_eq!(package.installed().map(|i| i.version).as_deref(), Some("0.3.0"));
        assert_eq!(package.floor().as_deref(), Some("0.4.0"), "it was here, and nothing older takes its place");
        fs::write(of(PROGRAM), "0.4.0")?;
        assert_eq!(package.installed().map(|i| i.version).as_deref(), Some("0.4.0"));
        fs::write(of(NOTE_SIGNATURE), "forged")?;
        assert_eq!(package.installed().map(|i| i.version).as_deref(), Some("0.3.0"));
        assert_eq!(package.floor().as_deref(), Some("0.3.0"));
        // A signed note of another version under this name.
        fs::write(of(NOTE_SIGNATURE), "signed")?;
        fs::write(of(NOTE), note("0.5.0", 1, b"0.4.0"))?;
        assert_eq!(package.installed().map(|i| i.version).as_deref(), Some("0.3.0"));
        Ok(fs::remove_dir_all(root)?)
    }

    #[test]
    fn the_database_goes_with_its_side_files() -> AppResult<()> {
        let root = scratch("fitgirl-package")?;
        let package = Package::new(root.clone(), trusting);
        for name in ["fitgirl.db", "fitgirl.db-wal", "fitgirl.db-shm", "fitgirl.db.lock"] {
            fs::write(root.join(name), "x")?;
        }
        package.forget_database()?;
        package.forget_database()?;
        assert_eq!(names(&root)?, ["fitgirl.db.lock"], "the lock may be held by another run");
        Ok(fs::remove_dir_all(root)?)
    }
}
