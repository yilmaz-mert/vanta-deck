//! This computer, as far as the hardware service is concerned: the service
//! control manager, the installed files, the service's pipe and the UAC
//! prompt. Behind [`Machine`], so `service` is tested without touching any of
//! it. Everything but `run_elevated` works with a normal user's rights.

use vanta_hw_service::protocol::{PIPE_NAME, Request, SERVICE_NAME, Snapshot};
use winreg::RegKey;
use winreg::enums::HKEY_LOCAL_MACHINE;

use super::client;
use super::lock::{self, SERVICE_EXE};
use super::model::HardwareError;
use crate::core::win_service::{InstalledFiles, ServiceControl, WindowsService};

pub const SERVICE: WindowsService = WindowsService(SERVICE_NAME);
/// Where PawnIO's own installer notes itself, in this order.
const PAWNIO_KEYS: [&str; 2] = [
    r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\PawnIO",
    r"SOFTWARE\WOW6432Node\Microsoft\Windows\CurrentVersion\Uninstall\PawnIO",
];

pub trait Machine: ServiceControl + Send + Sync + 'static {
    fn files(&self) -> InstalledFiles;
    /// The installed PawnIO driver's version, whoever installed it.
    fn pawnio(&self) -> Option<String>;
    /// One request to the running service.
    fn ask(&self, request: &Request) -> Result<Snapshot, HardwareError>;
}

impl Machine for WindowsService {
    fn files(&self) -> InstalledFiles {
        let modules = lock::pins().map(|pins| pins.modules.files).unwrap_or_default();
        InstalledFiles::read("hardware", SERVICE_EXE, modules.iter().map(|file| file.name.as_str()))
    }

    fn pawnio(&self) -> Option<String> {
        let machine = RegKey::predef(HKEY_LOCAL_MACHINE);
        let key = PAWNIO_KEYS.iter().find_map(|path| machine.open_subkey(path).ok())?;
        Some(key.get_value("DisplayVersion").unwrap_or_default())
    }

    fn ask(&self, request: &Request) -> Result<Snapshot, HardwareError> {
        client::ask(PIPE_NAME, request)
    }
}
