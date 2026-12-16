//! Our own Windows services as a standard user sees them, and the rights an
//! installation gives that user. Shared by the DPI engine (`VantaDeckDpi`) and
//! the hardware service (`VantaDeckHw`).
//!
//! # Interface
//! - [`WindowsService`]: find, start and stop one service by its name. Needs no
//!   administrator: the installation grants exactly that ([`UserSid::service_sddl`]).
//! - [`StartMode`]: whether Windows starts it. Everyone may read that
//!   ([`WindowsService::starts_with_windows`]); changing it is
//!   [`WindowsService::start_mode_script`], behind one UAC prompt.
//! - [`UserSid`]: the one form of a user's identity that may go into a security
//!   descriptor or an elevated script; [`UserSid::current`] is the user the app
//!   runs as.
//! - [`program_files`] / [`program_data`]: a component's two folders. Programs
//!   lie where only administrators may write, data where the user may.
//!
//! Installing and removing is each module's own elevated script.

use std::path::PathBuf;

use sysinfo::{ProcessRefreshKind, ProcessesToUpdate, System, UpdateKind};
use windows_service::Error;
use windows_service::service::{Service, ServiceAccess, ServiceExitCode, ServiceState};
use windows_service::service_manager::{ServiceManager, ServiceManagerAccess};
use winreg::RegKey;
use winreg::enums::HKEY_LOCAL_MACHINE;

pub const ERROR_ACCESS_DENIED: i32 = 5;
pub const ERROR_SERVICE_ALREADY_RUNNING: i32 = 1056;
pub const ERROR_SERVICE_NOT_ACTIVE: i32 = 1062;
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

/// When Windows starts a service.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StartMode {
    /// Only when asked.
    Demand,
    WithWindows,
}

impl StartMode {
    pub fn from_setting(start_on_boot: bool) -> Self {
        if start_on_boot { Self::WithWindows } else { Self::Demand }
    }

    /// PowerShell's and WMI's word for it, for an installation script.
    pub fn word(self) -> &'static str {
        match self {
            Self::Demand => "Manual",
            Self::WithWindows => "Automatic",
        }
    }
}

/// One service, by its name.
#[derive(Debug, Clone, Copy)]
pub struct WindowsService(pub &'static str);

fn windows_code(err: &Error) -> i32 {
    match err {
        Error::Winapi(source) => source.raw_os_error().unwrap_or(0),
        _ => 0,
    }
}

impl WindowsService {
    fn open(self, access: ServiceAccess) -> Result<Service, i32> {
        let manager = ServiceManager::local_computer(None::<&str>, ServiceManagerAccess::CONNECT).map_err(|e| windows_code(&e))?;
        manager.open_service(self.0, access).map_err(|e| windows_code(&e))
    }

    pub fn find(self) -> Found {
        let status = match self.open(ServiceAccess::QUERY_STATUS) {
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
                    tracing::warn!(code, service = self.0, "could not ask about the service");
                }
                Found::Denied
            }
        }
    }

    /// `Err`: a Windows error code. Only asks; it does not wait.
    pub fn start(self) -> Result<(), i32> {
        self.open(ServiceAccess::START)?.start::<&str>(&[]).map_err(|e| windows_code(&e))
    }

    /// As [`Self::start`].
    pub fn stop(self) -> Result<(), i32> {
        self.open(ServiceAccess::STOP)?.stop().map(drop).map_err(|e| windows_code(&e))
    }

    /// Whether Windows starts the service itself; `None` when it is not there.
    pub fn starts_with_windows(self) -> Option<bool> {
        let key = RegKey::predef(HKEY_LOCAL_MACHINE).open_subkey(format!(r"SYSTEM\CurrentControlSet\Services\{}", self.0)).ok()?;
        key.get_value::<u32, _>("Start").ok().map(|start| start == START_AUTOMATICALLY)
    }

    /// An elevated script that changes only this. Fixed text, short enough for
    /// the command line; exit code 0 = done.
    pub fn start_mode_script(self, mode: StartMode) -> String {
        let mode = match mode {
            StartMode::Demand => "demand",
            StartMode::WithWindows => "auto",
        };
        format!("$sc=[Environment]::SystemDirectory+'\\sc.exe';& $sc config {} start= {mode}|Out-Null;exit $LASTEXITCODE", self.0)
    }
}

/// A Windows user's security identifier, in the one form the SDDL below takes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UserSid(String);

impl UserSid {
    /// A person's account: local, domain (`S-1-5-21-…`) or Entra ID
    /// (`S-1-12-1-…`). Nothing else may be given rights: not a group, not
    /// "Everyone", not a service account.
    pub fn parse(raw: &str) -> Option<Self> {
        let raw = raw.trim();
        let numbers = raw.strip_prefix("S-1-5-21-").or_else(|| raw.strip_prefix("S-1-12-1-"))?;
        let parts: Vec<&str> = numbers.split('-').collect();
        let number = |part: &&str| !part.is_empty() && part.len() <= 10 && part.bytes().all(|b| b.is_ascii_digit()) && part.parse::<u32>().is_ok();
        (parts.len() == 4 && parts.iter().all(number)).then(|| Self(raw.to_owned()))
    }

    /// The user the app runs as.
    pub fn current() -> Option<Self> {
        let mut system = System::new().ok()?;
        let own = sysinfo::get_current_pid().ok()?;
        system.refresh_processes_specifics(ProcessesToUpdate::Some(&[own]), true, ProcessRefreshKind::nothing().with_user(UpdateKind::Always));
        Self::parse(&system.process(own)?.user_id()?.to_string())
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// `sc sdset`: SYSTEM and administrators as Windows sets them up; this user
    /// gets `LC` (query status), `RP` (start), `WP` (stop) and `LO`
    /// (interrogate). Not `DC` (change config), `SD` (delete), `WD`/`WO`
    /// (rights, owner): any of those would make the user an administrator.
    pub fn service_sddl(&self) -> String {
        format!("D:(A;;CCLCSWRPWPDTLOCRSDRCWDWO;;;SY)(A;;CCDCLCSWRPWPDTLOCRSDRCWDWO;;;BA)(A;;LCRPWPLO;;;{})", self.0)
    }

    /// A folder the user writes for the service: they may list it and add
    /// files (not folders), and read, change and delete the files in it, but
    /// not execute them (`0x13019f` has no `FILE_EXECUTE`).
    pub fn data_sddl(&self) -> String {
        format!("O:BAG:SYD:P(A;OICI;FA;;;SY)(A;OICI;FA;;;BA)(A;;0x1200ab;;;{0})(A;OIIO;0x13019f;;;{0})", self.0)
    }
}

/// `%ProgramFiles%\Vanta Deck\<component>`.
pub fn program_files(component: &str) -> PathBuf {
    let root = std::env::var_os("ProgramW6432").or_else(|| std::env::var_os("ProgramFiles")).unwrap_or_else(|| "C:\\Program Files".into());
    PathBuf::from(root).join("Vanta Deck").join(component)
}

/// `%ProgramData%\Vanta Deck\<component>`.
pub fn program_data(component: &str) -> PathBuf {
    let root = std::env::var_os("ProgramData").unwrap_or_else(|| "C:\\ProgramData".into());
    PathBuf::from(root).join("Vanta Deck").join(component)
}

#[cfg(test)]
mod tests {
    use super::*;

    const USER: &str = "S-1-5-21-1111111111-2222222222-3333333333-1001";

    #[test]
    fn only_a_persons_sid_is_taken() {
        assert!(UserSid::parse(" S-1-5-21-1-2-3-1001\r\n").is_some());
        assert!(UserSid::parse("S-1-12-1-11-22-33-44").is_some(), "an Entra ID account");
        for bad in [
            "", "S-1-1-0", "S-1-5-18", "S-1-5-32-545", "S-1-5-21-1-2-3", "S-1-5-21-1-2-3-4-5", "S-1-5-21-1-2-3-", "S-1-5-21-1-2-3-x",
            "S-1-5-21-1-2-3-4294967296", "S-1-5-21-1-2-3-1001)(A;;GA;;;WD", "S-1-5-21-1-2-3-1'; calc; '", "WD", "BA", "S-1-5-21-1-2-3-+1",
        ] {
            assert_eq!(UserSid::parse(bad), None, "{bad:?}");
        }
    }

    #[test]
    fn the_user_may_start_and_stop_a_service_and_nothing_more() {
        let sddl = UserSid::parse(USER).map(|sid| sid.service_sddl()).unwrap_or_default();
        let aces: Vec<&str> = sddl.trim_start_matches("D:(").trim_end_matches(')').split(")(").collect();
        let user: Vec<&&str> = aces.iter().filter(|ace| ace.ends_with(USER)).collect();
        assert_eq!(user, [&format!("A;;LCRPWPLO;;;{USER}").as_str()]);
        let rights = "LCRPWPLO".as_bytes().chunks(2).map(|r| String::from_utf8_lossy(r).into_owned()).collect::<Vec<_>>();
        for refused in ["DC", "SD", "WD", "WO", "CC", "GA", "GW", "GX"] {
            assert!(!rights.iter().any(|r| r == refused), "{refused}");
        }
        assert!(aces.iter().all(|ace| ["SY", "BA", USER].iter().any(|who| ace.ends_with(who))), "nobody else: {sddl}");
    }

    #[test]
    fn the_start_mode_script_changes_nothing_else() {
        let script = |on| WindowsService("VantaDeckDpi").start_mode_script(StartMode::from_setting(on));
        assert_eq!(script(true), "$sc=[Environment]::SystemDirectory+'\\sc.exe';& $sc config VantaDeckDpi start= auto|Out-Null;exit $LASTEXITCODE");
        assert_eq!(script(false), script(true).replace("auto", "demand"));
        assert_eq!((StartMode::from_setting(true).word(), StartMode::from_setting(false).word()), ("Automatic", "Manual"));
    }

    /// Read-only: works on whatever PC runs the tests and changes nothing.
    #[test]
    fn this_computer_can_be_asked_without_admin_rights() {
        assert!(UserSid::current().is_some(), "a person runs the tests");
        let nobody = WindowsService("VantaDeckTestDoesNotExist");
        assert_eq!((nobody.find(), nobody.starts_with_windows()), (Found::NotInstalled, None));
        assert_eq!(nobody.start(), Err(ERROR_SERVICE_DOES_NOT_EXIST));
        // Every Windows has it, and it always runs.
        assert_eq!(WindowsService("RpcSs").find(), Found::Running);
    }
}
