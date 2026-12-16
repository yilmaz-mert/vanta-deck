//! Files on their way into an installation: proof of what they are, and a
//! folder that goes with them.
//!
//! # Interface
//! - [`FilePin`]: the SHA-256 and exact size a file must have.
//! - [`Checked`]: a file that was checked and cannot change while it is held
//!   (`core::sidecar::LockedBinary`).
//! - [`Staging`]: a fresh folder for the minute an installation takes. Nothing
//!   is run from there: the elevated script checks each file again after
//!   copying it to a folder only administrators may write.
//! - [`unzip`]: one file out of an archive whose hash was checked before.
//!
//! An antivirus may refuse or take away what is written here;
//! [`PlaceError::Blocked`] tells that from every other failure.

use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};

use sha2::{Digest, Sha256};

use super::error::{AppError, AppResult};
use super::sidecar::{LockedBinary, Pin, PinnedBinary};

/// Windows' "virus infected", "virus deleted" and "driver blocked from loading".
pub const BLOCKED_CODES: [i32; 3] = [225, 226, 1275];
const ERROR_ACCESS_DENIED: i32 = 5;

/// What a file must be, to the byte.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FilePin<'a> {
    pub sha256: &'a str,
    pub size: u64,
}

impl FilePin<'_> {
    pub fn matches(self, bytes: &[u8]) -> bool {
        bytes.len() as u64 == self.size && sha256_hex(bytes) == self.sha256
    }
}

pub fn sha256_hex(bytes: &[u8]) -> String {
    Sha256::digest(bytes).iter().map(|b| format!("{b:02x}")).collect()
}

/// A checked file that cannot change while this is held, and its SHA-256.
#[derive(Debug)]
pub struct Checked {
    /// Its name at the destination.
    pub name: String,
    pub sha256: String,
    locked: LockedBinary,
}

impl Checked {
    pub fn open(path: PathBuf, label: &'static str, name: &str, pin: FilePin) -> AppResult<Self> {
        let locked = LockedBinary::open(&PinnedBinary::new(path, label, Pin::new(pin.sha256, &pin.size.to_string())?))?;
        Ok(Self { name: name.to_owned(), sha256: pin.sha256.to_owned(), locked })
    }

    pub fn path(&self) -> &Path {
        self.locked.path()
    }
}

#[derive(Debug)]
pub enum PlaceError {
    /// An antivirus refused the file or took it away.
    Blocked,
    Other(AppError),
}

impl From<io::Error> for PlaceError {
    fn from(err: io::Error) -> Self {
        if is_blocked(&err) { Self::Blocked } else { Self::Other(err.into()) }
    }
}

/// Whether this failure on a file we have just written ourselves means that
/// an antivirus refused it or took it away.
fn is_blocked(err: &io::Error) -> bool {
    err.raw_os_error().is_some_and(|code| code == ERROR_ACCESS_DENIED || BLOCKED_CODES.contains(&code)) || err.kind() == io::ErrorKind::NotFound
}

/// Files waiting for their installation. Dropping it removes them.
#[derive(Debug)]
pub struct Staging {
    dir: PathBuf,
    files: Vec<Checked>,
}

impl Staging {
    /// A new folder under `root`.
    pub fn new(root: &Path) -> AppResult<Self> {
        let dir = root.join(uuid::Uuid::new_v4().simple().to_string());
        fs::create_dir_all(&dir)?;
        Ok(Self { dir, files: Vec::new() })
    }

    /// Writes one file (its bytes are already checked) and holds it. An
    /// antivirus may refuse the write, or take the file away before it can be
    /// opened again.
    pub fn place(&mut self, name: &str, bytes: &[u8], pin: FilePin) -> Result<(), PlaceError> {
        let path = self.dir.join(name);
        OpenOptions::new().write(true).create_new(true).open(&path).and_then(|mut file| file.write_all(bytes))?;
        // Asked first: `LockedBinary` words every failure to open the same way.
        File::open(&path)?;
        match Checked::open(path, "Kurulum dosyası", name, pin) {
            Ok(checked) => {
                self.files.push(checked);
                Ok(())
            }
            Err(AppError::NotFound(_)) => Err(PlaceError::Blocked),
            Err(err) => Err(PlaceError::Other(err)),
        }
    }

    /// Where the installation script goes; removed with the rest.
    pub fn script_path(&self) -> PathBuf {
        self.dir.join("setup.ps1")
    }

    pub fn files(&self) -> &[Checked] {
        &self.files
    }
}

impl Drop for Staging {
    fn drop(&mut self) {
        self.files.clear(); // lets go of the files first
        if let Err(err) = fs::remove_dir_all(&self.dir) {
            tracing::debug!(error = %err, "left a staging folder for the next start");
        }
    }
}

/// One file of a zip archive whose SHA-256 was already checked, so this only
/// has to find its way, not to survive hostile input: no panic, never more
/// than `size` bytes, `None` for anything unexpected.
pub fn unzip(archive: &[u8], name: &str, size: u64) -> Option<Vec<u8>> {
    const END: &[u8] = b"PK\x05\x06";
    const CENTRAL: &[u8] = b"PK\x01\x02";
    const LOCAL: &[u8] = b"PK\x03\x04";
    const DEFLATE: usize = 8;
    let u16_at = |at: usize| Some(usize::from(u16::from_le_bytes(archive.get(at..at + 2)?.try_into().ok()?)));
    let u32_at = |at: usize| usize::try_from(u32::from_le_bytes(archive.get(at..at + 4)?.try_into().ok()?)).ok();

    let end = archive.windows(4).rposition(|w| w == END)?;
    let (count, mut at) = (u16_at(end + 10)?, u32_at(end + 16)?);
    for _ in 0..count {
        if archive.get(at..at + 4)? != CENTRAL {
            return None;
        }
        let (method, packed, name_len) = (u16_at(at + 10)?, u32_at(at + 20)?, u16_at(at + 28)?);
        let (extra_len, comment_len, local) = (u16_at(at + 30)?, u16_at(at + 32)?, u32_at(at + 42)?);
        if archive.get(at + 46..at + 46 + name_len)? == name.as_bytes() {
            if archive.get(local..local + 4)? != LOCAL || method != DEFLATE {
                return None;
            }
            let start = local + 30 + u16_at(local + 26)? + u16_at(local + 28)?;
            let mut bytes = Vec::new();
            flate2::read::DeflateDecoder::new(archive.get(start..start + packed)?).take(size + 1).read_to_end(&mut bytes).ok()?;
            return (bytes.len() as u64 == size).then_some(bytes);
        }
        at += 46 + name_len + extra_len + comment_len;
    }
    None
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use crate::core::test_support::scratch;

    const HELLO: FilePin = FilePin { sha256: "2cf24dba5fb0a30e26e83b2ac5b9e29e1b161e5c1fa7425e73043362938b9824", size: 5 };

    /// A stand-in for a program: the five bytes `hello` at `path`.
    pub fn checked(path: PathBuf) -> AppResult<Checked> {
        fs::write(&path, b"hello")?;
        let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        Checked::open(path, "deneme", &name, HELLO)
    }

    /// A zip archive with one deflated file.
    pub fn zip_of(name: &str, content: &[u8]) -> io::Result<Vec<u8>> {
        let mut encoder = flate2::write::DeflateEncoder::new(Vec::new(), flate2::Compression::default());
        encoder.write_all(content)?;
        let packed = encoder.finish()?;
        let le32 = |n: usize| u32::try_from(n).unwrap_or(0).to_le_bytes();
        let name_len = u16::try_from(name.len()).unwrap_or(0).to_le_bytes();
        let sizes = [[0; 4], le32(packed.len()), le32(content.len())].concat();
        let mut zip = b"PK\x03\x04\x14\0\0\0\x08\0\0\0\0\0".to_vec();
        zip.extend([&sizes[..], &name_len, &[0, 0], name.as_bytes(), &packed].concat());
        let central = zip.len();
        zip.extend(b"PK\x01\x02\x14\0\x14\0\0\0\x08\0\0\0\0\0");
        zip.extend([&sizes[..], &name_len, &[0; 16], name.as_bytes()].concat());
        let size = zip.len() - central;
        zip.extend(b"PK\x05\x06\0\0\0\0\x01\0\x01\0");
        zip.extend([&le32(size)[..], &le32(central), &[0, 0]].concat());
        Ok(zip)
    }

    #[test]
    fn one_file_is_taken_out_of_an_archive_and_never_more_than_expected() -> AppResult<()> {
        let content = b"driver bytes ".repeat(100);
        let zip = zip_of("a/b.sys", &content)?;
        let size = content.len() as u64;
        assert_eq!(unzip(&zip, "a/b.sys", size), Some(content));
        assert_eq!(unzip(&zip, "a/b.sys", size - 1), None, "more than its pin says");
        assert_eq!(unzip(&zip, "a/c.sys", size), None);
        for cut in 0..zip.len() {
            assert_eq!(unzip(&zip[..cut], "a/c.sys", size), None); // and no panic
        }
        Ok(())
    }

    #[test]
    fn a_file_needs_its_hash_and_its_exact_size() {
        assert!(HELLO.matches(b"hello"));
        assert!(!HELLO.matches(b"hellO"));
        assert!(!FilePin { size: 6, ..HELLO }.matches(b"hello"));
    }

    #[test]
    fn a_staged_file_is_held_and_goes_with_its_folder() -> AppResult<()> {
        let root = scratch("staging")?;
        let mut staging = Staging::new(&root)?;
        assert!(staging.place("a.bin", b"hello", HELLO).is_ok());
        assert!(matches!(staging.place("b.bin", b"other", HELLO), Err(PlaceError::Other(AppError::Integrity(_)))));
        assert!(staging.files().iter().all(|f| f.name == "a.bin" && OpenOptions::new().write(true).open(f.path()).is_err()), "held");
        drop(staging);
        assert_eq!(fs::read_dir(&root)?.count(), 0);
        fs::remove_dir_all(root)?;
        Ok(())
    }

    #[test]
    fn what_an_antivirus_does_is_told_from_other_failures() {
        for code in [2, 5, 225, 226, 1275] {
            assert!(matches!(PlaceError::from(io::Error::from_raw_os_error(code)), PlaceError::Blocked), "{code}");
        }
        for code in [32, 112] {
            assert!(matches!(PlaceError::from(io::Error::from_raw_os_error(code)), PlaceError::Other(_)), "in use, disk full: {code}");
        }
    }
}
