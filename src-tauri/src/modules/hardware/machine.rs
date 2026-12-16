//! This computer, as far as the hardware service is concerned: the service
//! control manager, the installed files, the service's pipe and the UAC
//! prompt. Behind [`Machine`], so `service` is tested without touching any of
//! it. Everything but [`Machine::run_elevated`] works with a normal user's
//! rights.

use std::fs;
use std::io;
use std::path::Path;

use vanta_hw_service::protocol::{PIPE_NAME, Request, SERVICE_NAME, Snapshot};
use winreg::RegKey;
use winreg::enums::HKEY_LOCAL_MACHINE;

use super::client;
use super::lock::{self, SERVICE_EXE};
use super::model::HardwareError;
use crate::core::elevate;
use crate::core::error::AppResult;
use crate::core::setup_files::sha256_hex;
use crate::core::win_service::{Found, UserSid, WindowsService, program_files};

const SERVICE: WindowsService = WindowsService(SERVICE_NAME);
/// Where PawnIO's own installer notes itself, in this order.
const PAWNIO_KEYS: [&str; 2] = [
    r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\PawnIO",
    r"SOFTWARE\WOW6432Node\Microsoft\Windows\CurrentVersion\Uninstall\PawnIO",
];

/// The service and the PawnIO modules in Program Files.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct InstalledFiles {
    pub missing: bool,
    /// Of the service itself, when it can be read.
    pub service_sha256: Option<String>,
}

pub trait Machine: Send + Sync + 'static {
    fn find(&self) -> Found;
    /// `Err`: a Windows error code. Only asks; it does not wait.
    fn start(&self) -> Result<(), i32>;
    fn stop(&self) -> Result<(), i32>;
    fn files(&self) -> InstalledFiles;
    /// The installed PawnIO driver's version, whoever installed it.
    fn pawnio(&self) -> Option<String>;
    /// The user the app runs as.
    fn user(&self) -> Option<UserSid>;
    /// Runs a script behind one UAC prompt, through the new file `at`; its
    /// exit code.
    fn run_elevated(&self, script: &str, at: &Path) -> AppResult<i32>;
    /// One request to the running service.
    fn ask(&self, request: &Request) -> Result<Snapshot, HardwareError>;
}

pub struct ThisPc;

impl Machine for ThisPc {
    fn find(&self) -> Found {
        SERVICE.find()
    }

    fn start(&self) -> Result<(), i32> {
        SERVICE.start()
    }

    fn stop(&self) -> Result<(), i32> {
        SERVICE.stop()
    }

    fn files(&self) -> InstalledFiles {
        let dir = program_files("hardware");
        let gone = |name: &str| fs::symlink_metadata(dir.join(name)).is_err_and(|err| err.kind() == io::ErrorKind::NotFound);
        let modules = lock::pins().map(|pins| pins.modules.files).unwrap_or_default();
        InstalledFiles {
            missing: gone(SERVICE_EXE) || modules.iter().any(|file| gone(&file.name)),
            service_sha256: fs::read(dir.join(SERVICE_EXE)).ok().map(|bytes| sha256_hex(&bytes)),
        }
    }

    fn pawnio(&self) -> Option<String> {
        let machine = RegKey::predef(HKEY_LOCAL_MACHINE);
        let key = PAWNIO_KEYS.iter().find_map(|path| machine.open_subkey(path).ok())?;
        Some(key.get_value("DisplayVersion").unwrap_or_default())
    }

    fn user(&self) -> Option<UserSid> {
        UserSid::current()
    }

    fn run_elevated(&self, script: &str, at: &Path) -> AppResult<i32> {
        elevate::run_elevated_script_file(script, at)
    }

    fn ask(&self, request: &Request) -> Result<Snapshot, HardwareError> {
        client::ask(PIPE_NAME, request)
    }
}
