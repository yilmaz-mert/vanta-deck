//! The service's files. It runs as LocalSystem, so it writes only into its own
//! protected folder, and opens the one file the user may write without
//! following a link in its place.

use std::fs;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};

use serde::Serialize;
use serde::de::DeserializeOwned;

use crate::config::Config;
use crate::error::{HwError, HwResult, ReportedError};

/// Written by Vanta Deck (the user), read by the service.
pub const CONFIG_FILE: &str = "config.json";
pub const BIOS_BACKUP_FILE: &str = "bios-backup.json";
pub const CALIBRATION_FILE: &str = "calibration.json";
/// Why the last start failed; there is no pipe to ask then.
pub const LAST_ERROR_FILE: &str = "last-error.json";

/// `FILE_FLAG_OPEN_REPARSE_POINT`: open a link itself, not what it points to.
#[cfg(windows)]
const OPEN_THE_LINK: u32 = 0x0020_0000;
/// More than any of the files may hold; the parsers refuse what is cut off.
const MAX_READ: u64 = 1024 * 1024;

#[derive(Debug, Clone)]
pub struct Files {
    config: PathBuf,
    data: PathBuf,
}

impl Files {
    /// `data`: where the service writes; only administrators may.
    pub fn new(config: impl Into<PathBuf>, data: impl Into<PathBuf>) -> Self {
        Self { config: config.into(), data: data.into() }
    }

    pub fn read_config(&self) -> HwResult<Config> {
        Config::parse(&read(&self.config).map_err(HwError::ReadConfig)?)
    }

    pub fn data(&self, name: &str) -> PathBuf {
        self.data.join(name)
    }

    /// A missing or damaged file is the same as none.
    pub fn read_data<T: DeserializeOwned>(&self, name: &str) -> Option<T> {
        serde_json::from_slice(&read(&self.data(name)).ok()?).ok()
    }

    pub fn write_data(&self, name: &'static str, value: &impl Serialize) -> HwResult<()> {
        write_json(&self.data(name), value).map_err(|err| HwError::WriteFile(name, err))
    }

    pub fn write_last_error(&self, error: Option<&HwError>) {
        let reported: Option<ReportedError> = error.map(HwError::report);
        // Best effort: the failure itself is also the service's exit code.
        let _ = self.write_data(LAST_ERROR_FILE, &reported);
    }
}

fn read(path: &Path) -> io::Result<Vec<u8>> {
    let mut options = fs::OpenOptions::new();
    options.read(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        options.custom_flags(OPEN_THE_LINK);
    }
    let file = options.open(path)?;
    if !file.metadata()?.is_file() {
        return Err(io::Error::other("a link, not a file"));
    }
    let mut bytes = Vec::new();
    file.take(MAX_READ).read_to_end(&mut bytes)?;
    Ok(bytes)
}

/// Whole or not at all, and on the disk before this returns: the BIOS backup
/// must survive the very crash it is for.
pub fn write_json(path: &Path, value: &impl Serialize) -> io::Result<()> {
    let bytes = serde_json::to_vec_pretty(value)?;
    let temporary = path.with_extension(format!("{}.tmp", std::process::id()));
    match fs::remove_file(&temporary) {
        Err(err) if err.kind() != io::ErrorKind::NotFound => return Err(err),
        _ => {}
    }
    let mut file = fs::OpenOptions::new().write(true).create_new(true).open(&temporary)?;
    let written = file.write_all(&bytes).and_then(|()| file.sync_all());
    drop(file);
    written.and_then(|()| fs::rename(&temporary, path)).inspect_err(|_| {
        let _ = fs::remove_file(&temporary);
    })
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// A folder of its own per test, gone afterwards.
    pub(crate) struct TempDir(pub PathBuf);

    impl TempDir {
        pub(crate) fn new(name: &str) -> io::Result<Self> {
            let dir = std::env::temp_dir().join(format!("vanta-hw-{}-{name}", std::process::id()));
            let _ = fs::remove_dir_all(&dir);
            fs::create_dir_all(&dir)?;
            Ok(Self(dir))
        }

        pub(crate) fn files(&self) -> Files {
            Files::new(self.0.join(CONFIG_FILE), &self.0)
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn files_are_replaced_whole_and_leave_nothing_behind() -> io::Result<()> {
        let dir = TempDir::new("files")?;
        let files = dir.files();
        for value in [1, 2] {
            assert!(files.write_data(CALIBRATION_FILE, &value).is_ok());
        }
        assert_eq!(files.read_data::<u32>(CALIBRATION_FILE), Some(2));
        assert_eq!(fs::read_dir(&dir.0)?.count(), 1, "no temporary file");
        fs::write(dir.0.join(CALIBRATION_FILE), "{ half")?;
        assert_eq!(files.read_data::<u32>(CALIBRATION_FILE), None);
        Ok(())
    }

    #[test]
    fn a_missing_config_is_an_error_not_a_default() -> io::Result<()> {
        let dir = TempDir::new("no-config")?;
        assert!(matches!(dir.files().read_config(), Err(HwError::ReadConfig(_))));
        fs::write(dir.0.join(CONFIG_FILE), "{}")?;
        assert!(dir.files().read_config().is_ok());
        Ok(())
    }

    #[test]
    fn the_last_error_is_kept_with_its_code() -> io::Result<()> {
        let dir = TempDir::new("last-error")?;
        let files = dir.files();
        files.write_last_error(Some(&HwError::BusBusy));
        let read: Option<Option<ReportedError>> = files.read_data(LAST_ERROR_FILE);
        assert_eq!(read.flatten().map(|e| e.code), Some("hardware.busBusy".into()));
        files.write_last_error(None);
        assert_eq!(files.read_data::<Option<ReportedError>>(LAST_ERROR_FILE), Some(None));
        Ok(())
    }
}
