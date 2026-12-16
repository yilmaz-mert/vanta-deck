//! Proof of every file the installation puts in place.
//!
//! - PawnIO: the official installer and the official modules archive. URL,
//!   SHA-256 and exact size are those of `vanta-hw-service`'s
//!   `pawnio.lock.json`, compiled in: the service checks its modules against
//!   the same list again before it loads one, so the two can never disagree.
//! - `vanta-hw-service.exe`: our own build. Its SHA-256 and size are taken by
//!   `build.rs` from the file `pnpm tauri …` put in `binaries/`.
//!
//! The downloads wait in a `core::setup_files::Staging` for the minute the
//! installation takes; nothing is ever run from there.

use std::path::{Path, PathBuf};

use vanta_hw_service::pins::{self, Download, Pins};

use super::model::HardwareError;
use crate::core::error::{AppError, AppResult};
use crate::core::setup_files::{Checked, FilePin, PlaceError, Staging, unzip};

pub const SERVICE_EXE: &str = "vanta-hw-service.exe";
/// The official PawnIO installer, under the name `install.ps1` knows it by.
pub const PAWNIO_SETUP: &str = "PawnIO_setup.exe";

pub fn pins() -> Result<Pins, HardwareError> {
    Ok(pins::pins()?)
}

/// Refuse to download more than this.
pub fn max_bytes(download: &Download) -> usize {
    usize::try_from(download.size).unwrap_or(0)
}

/// What was downloaded, not yet checked. Without `setup`: PawnIO is already
/// installed and is left as it is.
pub struct Downloads {
    pub modules: Vec<u8>,
    pub setup: Option<Vec<u8>>,
}

fn checked(bytes: &[u8], pin: &Download) -> Result<(), HardwareError> {
    if (FilePin { sha256: &pin.sha256, size: pin.size }).matches(bytes) {
        return Ok(());
    }
    tracing::warn!(size = bytes.len(), url = %pin.url, "a PawnIO download is not the pinned one");
    Err(HardwareError::DownloadMismatch)
}

/// Checks the downloads and lays their files out in a new folder under `root`.
pub fn unpack(downloads: &Downloads, pins: &Pins, root: &Path) -> AppResult<Staging> {
    checked(&downloads.modules, &pins.modules.archive)?;
    if let Some(setup) = &downloads.setup {
        checked(setup, &pins.setup)?;
    }
    let mut staging = Staging::new(root)?;
    let mut place = |name: &str, bytes: &[u8], pin: FilePin| {
        staging.place(name, bytes, pin).map_err(|err| match err {
            PlaceError::Blocked => AppError::from(HardwareError::Antivirus),
            PlaceError::Other(err) => err,
        })
    };
    for file in &pins.modules.files {
        let pin = FilePin { sha256: &file.sha256, size: file.size };
        let bytes = unzip(&downloads.modules, &file.name, file.size).filter(|bytes| pin.matches(bytes)).ok_or(HardwareError::DownloadMismatch)?;
        place(&file.name, &bytes, pin)?;
    }
    if let Some(setup) = &downloads.setup {
        place(PAWNIO_SETUP, setup, FilePin { sha256: &pins.setup.sha256, size: pins.setup.size })?;
    }
    Ok(staging)
}

/// The SHA-256 of the service this build brings; `None` when it was built
/// without one (`cargo` alone does not need it).
pub fn service_sha256() -> Option<&'static str> {
    Some(env!("VANTA_HW_SERVICE_SHA256")).filter(|hash| !hash.is_empty())
}

/// Our service, beside Vanta Deck (a debug build: where `pnpm tauri dev` built
/// it). The installation copies it from there; it never runs there.
pub fn service_binary() -> AppResult<Checked> {
    #[cfg(debug_assertions)]
    let path = PathBuf::from(env!("VANTA_HW_SERVICE_DEV_PATH"));
    #[cfg(not(debug_assertions))]
    let path = std::env::current_exe()?.with_file_name(SERVICE_EXE);
    let sha256 = service_sha256().ok_or(HardwareError::ServiceFileMissing)?;
    let pin = FilePin { sha256, size: env!("VANTA_HW_SERVICE_SIZE").parse().unwrap_or(0) };
    Checked::open(path, "Vanta donanım servisi", SERVICE_EXE, pin).map_err(|err| match err {
        AppError::NotFound(_) => HardwareError::ServiceFileMissing.into(),
        err => err,
    })
}

#[cfg(test)]
pub mod tests {
    use std::fs::{self, OpenOptions};

    use vanta_hw_service::pins::PinnedFile;

    use super::*;
    use crate::core::setup_files::sha256_hex;
    use crate::core::setup_files::tests::zip_of;
    use crate::core::test_support::scratch;

    /// Stand-ins for the downloads, with the pins that match them.
    pub fn sample(with_setup: bool) -> AppResult<(Downloads, Pins)> {
        let module = b"module".repeat(20);
        let downloads = Downloads { modules: zip_of("LpcIO.bin", &module)?, setup: with_setup.then(|| b"setup".to_vec()) };
        let mut pins = pins()?;
        let pin = |download: &mut Download, bytes: &[u8]| (download.sha256, download.size) = (sha256_hex(bytes), bytes.len() as u64);
        pin(&mut pins.modules.archive, &downloads.modules);
        pin(&mut pins.setup, b"setup");
        pins.modules.files = vec![PinnedFile { name: "LpcIO.bin".into(), sha256: sha256_hex(&module), size: module.len() as u64 }];
        Ok((downloads, pins))
    }

    fn code<T>(result: AppResult<T>) -> Option<String> {
        result.err().and_then(|e| e.code()).map(|c| c.code)
    }

    /// The published hashes, written out a second time: a changed lock file has
    /// to be meant.
    #[test]
    fn the_pins_are_the_official_releases() -> AppResult<()> {
        let pins = pins()?;
        assert_eq!((pins.setup.version.as_str(), pins.modules.archive.version.as_str()), ("2.2.0", "0.2.12"));
        assert_eq!(pins.modules.files.iter().map(|f| f.name.as_str()).collect::<Vec<_>>(), ["LpcIO.bin", "AMDFamily17.bin", "IntelMSR.bin", "COPYING"]);
        assert!(pins.setup.url.ends_with(PAWNIO_SETUP) && max_bytes(&pins.setup) < 16 * 1024 * 1024);
        Ok(())
    }

    #[test]
    fn only_the_pinned_downloads_are_laid_out() -> AppResult<()> {
        let root = scratch("hw-lock")?;
        let (good, pins) = sample(true)?;
        let staging = unpack(&good, &pins, &root)?;
        assert_eq!(staging.files().iter().map(|f| f.name.as_str()).collect::<Vec<_>>(), ["LpcIO.bin", PAWNIO_SETUP]);
        assert!(staging.files().iter().all(|f| OpenOptions::new().write(true).open(f.path()).is_err()), "held");
        drop(staging);

        let evil = Downloads { modules: good.modules.clone(), setup: Some(b"setuq".to_vec()) };
        assert_eq!(code(unpack(&evil, &pins, &root)).as_deref(), Some("hardware.downloadMismatch"));
        let evil = Downloads { modules: zip_of("LpcIO.bin", b"evil")?, setup: None };
        assert_eq!(code(unpack(&evil, &pins, &root)).as_deref(), Some("hardware.downloadMismatch"));
        assert_eq!(fs::read_dir(&root)?.count(), 0, "nothing stays, and nothing was written for a wrong one");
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

    /// The official files, read and laid out only — nothing is run or loaded:
    /// `VANTA_TEST_PAWNIO=<folder with release_0_2_12.zip and PawnIO_setup.exe> cargo test -- --ignored official_pawnio`.
    #[test]
    #[ignore = "needs the downloaded official PawnIO files (VANTA_TEST_PAWNIO)"]
    fn the_official_pawnio_files_match_every_pin() -> AppResult<()> {
        let Some(folder) = std::env::var_os("VANTA_TEST_PAWNIO").map(PathBuf::from) else { return Ok(()) };
        let root = scratch("hw-official")?;
        let downloads = Downloads { modules: fs::read(folder.join("release_0_2_12.zip"))?, setup: Some(fs::read(folder.join(PAWNIO_SETUP))?) };
        let staging = unpack(&downloads, &pins()?, &root)?;
        assert_eq!(staging.files().len(), 5);
        drop(staging);
        fs::remove_dir_all(root)?;
        Ok(())
    }
}
