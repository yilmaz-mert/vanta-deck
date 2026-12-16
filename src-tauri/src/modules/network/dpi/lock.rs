//! Proof of every file the installation puts in place.
//!
//! - WinDivert: the official `WinDivert-2.2.2-A.zip`, pinned as a whole and
//!   again file by file. Only the two 64-bit files are taken out of it.
//! - `vanta-dpi-service.exe`: our own build. Its SHA-256 and size are taken by
//!   `build.rs` from the file `pnpm tauri …` put in `binaries/`.
//!
//! The WinDivert files wait in a `core::setup_files::Staging` for the minute
//! the installation takes; nothing is ever run from there.

use std::path::{Path, PathBuf};

use super::model::DpiSetupError;
use crate::core::error::{AppError, AppResult};
use crate::core::setup_files::{Checked, FilePin, PlaceError, Staging, unzip};

pub const ARCHIVE_URL: &str = "https://github.com/basil00/WinDivert/releases/download/v2.2.2/WinDivert-2.2.2-A.zip";
/// Refuse to download more than this.
pub const ARCHIVE_MAX_BYTES: usize = 1024 * 1024;
const ARCHIVE: FilePin<'static> = FilePin { sha256: "63cb41763bb4b20f600b6de04e991a9c2be73279e317d4d82f237b150c5f3f15", size: 405_137 };

pub const SERVICE_EXE: &str = "vanta-dpi-service.exe";
pub const DLL: &str = "WinDivert.dll";
pub const DRIVER: &str = "WinDivert64.sys";

struct Entry {
    name: &'static str,
    in_archive: &'static str,
    pin: FilePin<'static>,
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

/// Checks `archive` and lays its two files out in a new folder under `root`.
pub fn unpack(archive: &[u8], root: &Path) -> AppResult<Staging> {
    if !ARCHIVE.matches(archive) {
        tracing::warn!(size = archive.len(), "the WinDivert archive is not the pinned one");
        return Err(DpiSetupError::ArchiveMismatch.into());
    }
    let mut staging = Staging::new(root)?;
    for entry in &ENTRIES {
        let bytes = unzip(archive, entry.in_archive, entry.pin.size).filter(|bytes| entry.pin.matches(bytes)).ok_or(DpiSetupError::ArchiveMismatch)?;
        staging.place(entry.name, &bytes, entry.pin).map_err(|err| match err {
            PlaceError::Blocked => DpiSetupError::Antivirus.into(),
            PlaceError::Other(err) => err,
        })?;
    }
    Ok(staging)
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
    let pin = FilePin { sha256, size: env!("VANTA_DPI_SERVICE_SIZE").parse().unwrap_or(0) };
    Checked::open(path, "Vanta DPI servisi", SERVICE_EXE, pin).map_err(|err| match err {
        AppError::NotFound(_) => DpiSetupError::ServiceFileMissing.into(),
        err => err,
    })
}

#[cfg(test)]
mod tests {
    use std::fs::{self, OpenOptions};

    use super::*;
    use crate::core::setup_files::tests::zip_of;
    use crate::core::test_support::scratch;

    #[test]
    fn only_the_pinned_archive_is_unpacked() -> AppResult<()> {
        let root = scratch("dpi-lock")?;
        for archive in [zip_of("WinDivert-2.2.2-A/x64/WinDivert.dll", b"evil")?, Vec::new(), vec![0; 405_137]] {
            let refused = unpack(&archive, &root);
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

    /// The official archive, read and laid out only — nothing is run or loaded:
    /// `VANTA_TEST_WINDIVERT=<zip> cargo test -- --ignored official_archive`.
    #[test]
    #[ignore = "needs a downloaded WinDivert-2.2.2-A.zip (VANTA_TEST_WINDIVERT)"]
    fn the_official_archive_unpacks_to_the_two_pinned_files() -> AppResult<()> {
        let Some(zip) = std::env::var_os("VANTA_TEST_WINDIVERT") else { return Ok(()) };
        let root = scratch("dpi-official")?;
        let staging = unpack(&fs::read(zip)?, &root)?;
        assert_eq!(staging.files().iter().map(|f| f.name.as_str()).collect::<Vec<_>>(), [DLL, DRIVER]);
        assert!(staging.files().iter().all(|f| OpenOptions::new().write(true).open(f.path()).is_err()), "held");
        drop(staging);
        assert_eq!(fs::read_dir(&root)?.count(), 0, "gone with the installation");
        fs::remove_dir_all(root)?;
        Ok(())
    }
}
