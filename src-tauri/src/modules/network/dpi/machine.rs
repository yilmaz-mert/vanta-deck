//! This computer, as far as the DPI engine is concerned: the service control
//! manager, the running programs, the installed files and the UAC prompt.
//! Behind [`Machine`], so `service` is tested without touching any of it.
//! Everything but [`Machine::run_elevated`] works with a normal user's rights.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use sysinfo::{ProcessRefreshKind, ProcessesToUpdate, System, UpdateKind};
use windows_service::Error;
use windows_service::service::{Service, ServiceAccess, ServiceExitCode, ServiceState};
use windows_service::service_manager::{ServiceManager, ServiceManagerAccess};
use winreg::RegKey;
use winreg::enums::HKEY_LOCAL_MACHINE;

use super::installer::{OTHER_TOOLS, UserSid};
use super::lock::{DLL, DRIVER, SERVICE_EXE, sha256_hex};
use crate::core::elevate;
use crate::core::error::AppResult;

const SERVICE: &str = "VantaDeckDpi";
pub const ERROR_ACCESS_DENIED: i32 = 5;
const ERROR_SERVICE_DOES_NOT_EXIST: i32 = 1060;
/// Exit code of a service that has not run since Windows started.
const ERROR_SERVICE_NEVER_STARTED: u32 = 1077;
const START_AUTOMATICALLY: u32 = 2;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Found {
    NotInstalled,
    /// Installed, but this user may not even ask about it.
    Denied,
    Starting,
    Running,
    Stopping,
    Stopped,
    /// Stopped by a failure of its own.
    Failed,
}

/// The three files in Program Files.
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
    /// Whether Windows starts the service itself; `None` when it is not there.
    fn starts_with_windows(&self) -> Option<bool>;
    /// Names of [`OTHER_TOOLS`] that run now.
    fn other_tools(&self) -> Vec<String>;
    fn files(&self) -> InstalledFiles;
    /// The user the app runs as.
    fn user(&self) -> Option<UserSid>;
    /// Runs a script behind one UAC prompt, through the new file `at` when it
    /// is too long for a command line; its exit code.
    fn run_elevated(&self, script: &str, at: Option<&Path>) -> AppResult<i32>;
}

pub struct ThisPc;

fn windows_code(err: &Error) -> i32 {
    match err {
        Error::Winapi(source) => source.raw_os_error().unwrap_or(0),
        _ => 0,
    }
}

fn open(access: ServiceAccess) -> Result<Service, i32> {
    let manager = ServiceManager::local_computer(None::<&str>, ServiceManagerAccess::CONNECT).map_err(|e| windows_code(&e))?;
    manager.open_service(SERVICE, access).map_err(|e| windows_code(&e))
}

fn program_files() -> PathBuf {
    let root = std::env::var_os("ProgramW6432").or_else(|| std::env::var_os("ProgramFiles")).unwrap_or_else(|| "C:\\Program Files".into());
    PathBuf::from(root).join(r"Vanta Deck\dpi")
}

/// `goodbyedpi` for `GoodbyeDPI.exe`.
fn tool_name(process: &str) -> Option<&'static str> {
    let name = process.to_ascii_lowercase();
    let name = name.strip_suffix(".exe").unwrap_or(&name);
    OTHER_TOOLS.iter().find(|tool| **tool == name).copied()
}

impl Machine for ThisPc {
    fn find(&self) -> Found {
        let status = match open(ServiceAccess::QUERY_STATUS) {
            Ok(service) => service.query_status().map_err(|e| windows_code(&e)),
            Err(code) => Err(code),
        };
        match status {
            Ok(status) => match status.current_state {
                ServiceState::StartPending | ServiceState::ContinuePending => Found::Starting,
                ServiceState::StopPending => Found::Stopping,
                ServiceState::Stopped => match status.exit_code {
                    ServiceExitCode::Win32(0 | ERROR_SERVICE_NEVER_STARTED) => Found::Stopped,
                    ServiceExitCode::Win32(_) | ServiceExitCode::ServiceSpecific(_) => Found::Failed,
                },
                ServiceState::Running | ServiceState::PausePending | ServiceState::Paused => Found::Running,
            },
            Err(ERROR_SERVICE_DOES_NOT_EXIST) => Found::NotInstalled,
            Err(code) => {
                if code != ERROR_ACCESS_DENIED {
                    tracing::warn!(code, "could not ask about the DPI service");
                }
                Found::Denied
            }
        }
    }

    fn start(&self) -> Result<(), i32> {
        open(ServiceAccess::START)?.start::<&str>(&[]).map_err(|e| windows_code(&e))
    }

    fn stop(&self) -> Result<(), i32> {
        open(ServiceAccess::STOP)?.stop().map(drop).map_err(|e| windows_code(&e))
    }

    fn starts_with_windows(&self) -> Option<bool> {
        let key = RegKey::predef(HKEY_LOCAL_MACHINE).open_subkey(format!(r"SYSTEM\CurrentControlSet\Services\{SERVICE}")).ok()?;
        key.get_value::<u32, _>("Start").ok().map(|start| start == START_AUTOMATICALLY)
    }

    fn other_tools(&self) -> Vec<String> {
        let Ok(mut system) = System::new() else { return Vec::new() };
        system.refresh_processes_specifics(ProcessesToUpdate::All, true, ProcessRefreshKind::nothing());
        let mut names: Vec<String> = system.processes().values().filter_map(|p| tool_name(&p.name().to_string_lossy())).map(str::to_owned).collect();
        names.sort_unstable();
        names.dedup();
        names
    }

    fn files(&self) -> InstalledFiles {
        let dir = program_files();
        let gone = |name: &str| fs::symlink_metadata(dir.join(name)).is_err_and(|err| err.kind() == io::ErrorKind::NotFound);
        InstalledFiles {
            missing: [SERVICE_EXE, DLL, DRIVER].into_iter().any(gone),
            service_sha256: fs::read(dir.join(SERVICE_EXE)).ok().map(|bytes| sha256_hex(&bytes)),
        }
    }

    fn user(&self) -> Option<UserSid> {
        let mut system = System::new().ok()?;
        let own = sysinfo::get_current_pid().ok()?;
        system.refresh_processes_specifics(ProcessesToUpdate::Some(&[own]), true, ProcessRefreshKind::nothing().with_user(UpdateKind::Always));
        UserSid::parse(&system.process(own)?.user_id()?.to_string())
    }

    fn run_elevated(&self, script: &str, at: Option<&Path>) -> AppResult<i32> {
        match at {
            Some(path) => elevate::run_elevated_script_file(script, path),
            None => elevate::run_elevated_script(script),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn other_tools_are_known_by_their_process_names() {
        assert_eq!(tool_name("GoodbyeDPI.exe"), Some("goodbyedpi"));
        assert_eq!(tool_name("winws.exe"), Some("winws"));
        assert_eq!(tool_name("breeze-flow"), Some("breeze-flow"));
        for other in ["winword.exe", "vanta-dpi-service.exe", "goodbyedpi.exe.txt", ""] {
            assert_eq!(tool_name(other), None, "{other}");
        }
    }

    /// Read-only: works on whatever PC runs the tests and changes nothing.
    #[test]
    fn this_computer_can_be_asked_without_admin_rights() {
        assert!(ThisPc.user().is_some(), "a person runs the tests");
        assert_eq!(ThisPc.find() == Found::NotInstalled, ThisPc.starts_with_windows().is_none());
        let tools = ThisPc.other_tools();
        assert!(tools.iter().all(|name| OTHER_TOOLS.contains(&name.as_str())));
    }
}
