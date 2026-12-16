//! Proof of every file the installation puts in place.
//!
//! - WinDivert: the official `WinDivert-2.2.2-A.zip`, pinned as a whole and
//!   again file by file. Only the two 64-bit files are taken out of it.
//! - `vanta-dpi-service.exe`: our own build. Its SHA-256 and size are taken by
//!   `build.rs` from the file `pnpm tauri …` put in `binaries/`.
//!
//! [`Staging`] holds the two WinDivert files for the minute the installation
//! takes, read-shared (`core::sidecar`), in a fresh folder that goes with it.
//! Nothing is ever run from there, and the elevated script checks each file
//! again after copying it to a folder only administrators may write.

use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};

use sha2::{Digest, Sha256};

use super::model::DpiSetupError;
use crate::core::error::{AppError, AppResult};
use crate::core::sidecar::{LockedBinary, Pin, PinnedBinary};

pub const ARCHIVE_URL: &str = "https://github.com/basil00/WinDivert/releases/download/v2.2.2/WinDivert-2.2.2-A.zip";
/// Refuse to download more than this.
pub const ARCHIVE_MAX_BYTES: usize = 1024 * 1024;
const ARCHIVE: FilePin = FilePin { sha256: "63cb41763bb4b20f600b6de04e991a9c2be73279e317d4d82f237b150c5f3f15", size: 405_137 };

pub const SERVICE_EXE: &str = "vanta-dpi-service.exe";
pub const DLL: &str = "WinDivert.dll";
pub const DRIVER: &str = "WinDivert64.sys";

/// A pin written out in the source.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct FilePin {
    sha256: &'static str,
    size: u64,
}

struct Entry {
    name: &'static str,
    in_archive: &'static str,
    pin: FilePin,
}

const ENTRIES: [Entry; 2] = [
    Entry {
        name: DLL,
        in_archive: "WinDivert-2.2.2-A/x64/WinDivert.dll",
        pin: FilePin { sha256: "c1e060ee19444a259b2162f8af0f3fe8c4428a1c6f694dce20de194ac8d7d9a2", size: 47_616 },
    },
    Entry {
        name: DRIVER,
        in_archive: "WinDivert-2.2.2-A/x64/WinDivert64.sys",
        pin: FilePin { sha256: "8da085332782708d8767bcace5327a6ec7283c17cfb85e40b03cd2323a90ddc2", size: 94_144 },
    },
];

/// Windows' "virus infected", "virus deleted" and "driver blocked from loading".
const BLOCKED_CODES: [i32; 3] = [225, 226, 1275];
const ERROR_ACCESS_DENIED: i32 = 5;

/// Whether this failure on a file we have just written ourselves means that
/// an antivirus refused it or took it away.
fn is_blocked(err: &io::Error) -> bool {
    err.raw_os_error().is_some_and(|code| code == ERROR_ACCESS_DENIED || BLOCKED_CODES.contains(&code)) || err.kind() == io::ErrorKind::NotFound
}

fn blocked(err: io::Error) -> AppError {
    if is_blocked(&err) { DpiSetupError::Antivirus.into() } else { err.into() }
}

pub fn sha256_hex(bytes: &[u8]) -> String {
    Sha256::digest(bytes).iter().map(|b| format!("{b:02x}")).collect()
}

fn matches_pin(bytes: &[u8], pin: FilePin) -> bool {
    bytes.len() as u64 == pin.size && sha256_hex(bytes) == pin.sha256
}

/// A checked file that cannot change while this is held, and its SHA-256.
#[derive(Debug)]
pub struct Checked {
    pub name: &'static str,
    pub sha256: &'static str,
    locked: LockedBinary,
}

impl Checked {
    pub fn path(&self) -> &Path {
        self.locked.path()
    }
}

/// The WinDivert files on their way to Program Files. Dropping it removes them.
#[derive(Debug)]
pub struct Staging {
    dir: PathBuf,
    files: Vec<Checked>,
}

impl Staging {
    /// Checks `archive` and lays its two files out in a new folder under `root`.
    pub fn unpack(archive: &[u8], root: &Path) -> AppResult<Self> {
        if !matches_pin(archive, ARCHIVE) {
            tracing::warn!(size = archive.len(), "the WinDivert archive is not the pinned one");
            return Err(DpiSetupError::ArchiveMismatch.into());
        }
        let dir = root.join(uuid::Uuid::new_v4().simple().to_string());
        fs::create_dir_all(&dir)?;
        let mut staging = Self { dir, files: Vec::new() };
        for entry in &ENTRIES {
            let bytes = unzip(archive, entry.in_archive, entry.pin.size).filter(|bytes| matches_pin(bytes, entry.pin)).ok_or(DpiSetupError::ArchiveMismatch)?;
            let checked = staging.place(entry, &bytes)?;
            staging.files.push(checked);
        }
        Ok(staging)
    }

    /// Writes one file and holds it. An antivirus may refuse the write, or
    /// take the file away before it can be opened again.
    fn place(&self, entry: &Entry, bytes: &[u8]) -> AppResult<Checked> {
        let path = self.dir.join(entry.name);
        OpenOptions::new().write(true).create_new(true).open(&path).and_then(|mut file| file.write_all(bytes)).map_err(blocked)?;
        // Asked first: `LockedBinary` words every failure to open the same way.
        File::open(&path).map_err(blocked)?;
        let pin = Pin::new(entry.pin.sha256, &entry.pin.size.to_string())?;
        match LockedBinary::open(&PinnedBinary::new(path, entry.name, pin)) {
            Ok(locked) => Ok(Checked { name: entry.name, sha256: entry.pin.sha256, locked }),
            Err(AppError::NotFound(_)) => Err(DpiSetupError::Antivirus.into()),
            Err(err) => Err(err),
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
            tracing::debug!(error = %err, "left the DPI staging folder for the next start");
        }
    }
}

/// One file of a zip archive whose SHA-256 was already checked, so this only
/// has to find its way, not to survive hostile input: no panic, never more
/// than `size` bytes, `None` for anything unexpected.
fn unzip(archive: &[u8], name: &str, size: u64) -> Option<Vec<u8>> {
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

/// The SHA-256 of the service this build brings; `None` when it was built
/// without one (`cargo` alone does not need it).
pub fn service_sha256() -> Option<&'static str> {
    Some(env!("VANTA_DPI_SERVICE_SHA256")).filter(|hash| !hash.is_empty())
}

/// Our service, beside Vanta Deck (a debug build: where `pnpm tauri dev` built
/// it). The installation copies it from there; it never runs there.
pub fn service_binary() -> AppResult<Checked> {
    #[cfg(debug_assertions)]
    let path = PathBuf::from(env!("VANTA_DPI_SERVICE_DEV_PATH"));
    #[cfg(not(debug_assertions))]
    let path = std::env::current_exe()?.with_file_name(SERVICE_EXE);
    let sha256 = service_sha256().ok_or(DpiSetupError::ServiceFileMissing)?;
    let pin = Pin::new(sha256, env!("VANTA_DPI_SERVICE_SIZE"))?;
    match LockedBinary::open(&PinnedBinary::new(path, "Vanta DPI servisi", pin)) {
        Ok(locked) => Ok(Checked { name: SERVICE_EXE, sha256, locked }),
        Err(AppError::NotFound(_)) => Err(DpiSetupError::ServiceFileMissing.into()),
        Err(err) => Err(err),
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use crate::core::test_support::scratch;

    /// A stand-in for the service: the five bytes `hello` at `path`.
    pub fn checked(path: PathBuf) -> AppResult<Checked> {
        const HELLO: &str = "2cf24dba5fb0a30e26e83b2ac5b9e29e1b161e5c1fa7425e73043362938b9824";
        fs::write(&path, b"hello")?;
        let locked = LockedBinary::open(&PinnedBinary::new(path, "deneme", Pin::new(HELLO, "5")?))?;
        Ok(Checked { name: SERVICE_EXE, sha256: HELLO, locked })
    }

    /// A zip archive with one deflated file.
    fn zip_of(name: &str, content: &[u8]) -> io::Result<Vec<u8>> {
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
    fn only_the_pinned_archive_is_unpacked() -> AppResult<()> {
        let root = scratch("dpi-lock")?;
        for archive in [zip_of("WinDivert-2.2.2-A/x64/WinDivert.dll", b"evil")?, Vec::new(), vec![0; 405_137]] {
            let refused = Staging::unpack(&archive, &root);
            assert_eq!(refused.err().and_then(|e| e.code()).map(|c| c.code).as_deref(), Some("dpi.archiveMismatch"));
        }
        assert_eq!(fs::read_dir(&root)?.count(), 0, "nothing was written");
        fs::remove_dir_all(root)?;
        Ok(())
    }

    /// The pin this build carries is that of the file the installation opens.
    #[test]
    fn the_service_file_is_the_one_that_was_pinned() -> AppResult<()> {
        match service_sha256() {
            Some(sha256) => assert_eq!(service_binary()?.sha256, sha256),
            None => assert!(service_binary().is_err(), "plain cargo, no service built yet"),
        }
        Ok(())
    }

    #[test]
    fn a_file_needs_its_hash_and_its_exact_size() {
        const PIN: FilePin = FilePin { sha256: "2cf24dba5fb0a30e26e83b2ac5b9e29e1b161e5c1fa7425e73043362938b9824", size: 5 };
        assert!(matches_pin(b"hello", PIN));
        assert!(!matches_pin(b"hellO", PIN));
        assert!(!matches_pin(b"hello", FilePin { size: 6, ..PIN }));
        for pin in ENTRIES.iter().map(|e| e.pin).chain([ARCHIVE]) {
            assert!(Pin::new(pin.sha256, &pin.size.to_string()).is_ok());
        }
    }

    #[test]
    fn what_an_antivirus_does_is_told_from_other_failures() {
        for code in [2, 5, 225, 226, 1275] {
            assert!(is_blocked(&io::Error::from_raw_os_error(code)), "{code}");
        }
        for code in [32, 112] {
            assert!(!is_blocked(&io::Error::from_raw_os_error(code)), "in use, disk full: {code}");
        }
        assert!(matches!(blocked(io::Error::from_raw_os_error(225)), AppError::InvalidCoded { code, .. } if code.code == "dpi.antivirus"));
    }

    /// The official archive, read and laid out only — nothing is run or loaded:
    /// `VANTA_TEST_WINDIVERT=<zip> cargo test -- --ignored official_archive`.
    #[test]
    #[ignore = "needs a downloaded WinDivert-2.2.2-A.zip (VANTA_TEST_WINDIVERT)"]
    fn the_official_archive_unpacks_to_the_two_pinned_files() -> AppResult<()> {
        let Some(zip) = std::env::var_os("VANTA_TEST_WINDIVERT") else { return Ok(()) };
        let root = scratch("dpi-official")?;
        let staging = Staging::unpack(&fs::read(zip)?, &root)?;
        assert_eq!(staging.files().iter().map(|f| f.name).collect::<Vec<_>>(), [DLL, DRIVER]);
        assert!(staging.files().iter().all(|f| OpenOptions::new().write(true).open(f.path()).is_err()), "held");
        drop(staging);
        assert_eq!(fs::read_dir(&root)?.count(), 0, "gone with the installation");
        fs::remove_dir_all(root)?;
        Ok(())
    }
}
