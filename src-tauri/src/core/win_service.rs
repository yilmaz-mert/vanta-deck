//! Our own Windows services as a standard user sees them, and the rights an
//! installation gives that user. Shared by the DPI engine (`VantaDeckDpi`) and
//! the hardware service (`VantaDeckHw`).
//!
//! # Interface
//! - [`WindowsService`]: one service, by its name. [`ServiceControl`] is what the
//!   app does with it: a module's `Machine` adds what only its service has, and
//!   its tests a computer that only remembers. Finding, starting and stopping
//!   needs no administrator: the installation grants exactly that
//!   ([`UserSid::service_sddl`]).
//! - [`start_and_wait`], [`stop_and_wait`], [`describe`], [`ServiceFiles`]: what
//!   both services share on top of it, in each module's own coded errors
//!   ([`ServiceError`]).
//! - [`StartMode`]: whether Windows starts it. Everyone may read that
//!   ([`ServiceControl::starts_with_windows`]); changing it is
//!   [`WindowsService::start_mode_script`], behind one UAC prompt.
//! - [`UserSid`]: the one form of a user's identity that may go into a security
//!   descriptor or an elevated script; [`UserSid::current`] is the user the app
//!   runs as.
//! - [`program_files`] / [`program_data`]: a component's two folders. Programs
//!   lie where only administrators may write, data where the user may.
//!
//! Installing and removing is each module's own elevated script.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

use sysinfo::{ProcessRefreshKind, ProcessesToUpdate, System, UpdateKind};
use windows_service::Error;
use windows_service::service::{Service, ServiceAccess, ServiceExitCode, ServiceState};
use windows_service::service_manager::{ServiceManager, ServiceManagerAccess};
use winreg::RegKey;
use winreg::enums::HKEY_LOCAL_MACHINE;

use super::elevate;
use super::error::{AppError, AppResult};
use super::service_status::ServiceStatus;
use super::setup_files::{BLOCKED_CODES, sha256_hex};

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

/// Everything but [`Self::run_elevated`] works with a normal user's rights.
pub trait ServiceControl {
    fn find(&self) -> Found;
    /// `Err`: a Windows error code. Only asks; it does not wait.
    fn start(&self) -> Result<(), i32>;
    /// As [`Self::start`].
    fn stop(&self) -> Result<(), i32>;
    /// Whether Windows starts the service itself; `None` when it is not there.
    fn starts_with_windows(&self) -> Option<bool>;
    /// The user the app runs as.
    fn user(&self) -> Option<UserSid>;
    /// Runs a script behind one UAC prompt, through the new file `at` when it
    /// is too long for a command line; its exit code.
    fn run_elevated(&self, script: &str, at: Option<&Path>) -> AppResult<i32>;
}

impl WindowsService {
    fn open(self, access: ServiceAccess) -> Result<Service, i32> {
        let manager = ServiceManager::local_computer(None::<&str>, ServiceManagerAccess::CONNECT).map_err(|e| windows_code(&e))?;
        manager.open_service(self.0, access).map_err(|e| windows_code(&e))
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

impl ServiceControl for WindowsService {
    fn find(&self) -> Found {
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

    fn start(&self) -> Result<(), i32> {
        self.open(ServiceAccess::START)?.start::<&str>(&[]).map_err(|e| windows_code(&e))
    }

    fn stop(&self) -> Result<(), i32> {
        self.open(ServiceAccess::STOP)?.stop().map(drop).map_err(|e| windows_code(&e))
    }

    fn starts_with_windows(&self) -> Option<bool> {
        let key = RegKey::predef(HKEY_LOCAL_MACHINE).open_subkey(format!(r"SYSTEM\CurrentControlSet\Services\{}", self.0)).ok()?;
        key.get_value::<u32, _>("Start").ok().map(|start| start == START_AUTOMATICALLY)
    }

    fn user(&self) -> Option<UserSid> {
        UserSid::current()
    }

    fn run_elevated(&self, script: &str, at: Option<&Path>) -> AppResult<i32> {
        match at {
            Some(path) => elevate::run_elevated_script_file(script, path),
            None => elevate::run_elevated_script(script),
        }
    }
}

/// A service's programs in Program Files.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct InstalledFiles {
    pub missing: bool,
    /// Of the service itself, when it can be read.
    pub service_sha256: Option<String>,
}

impl InstalledFiles {
    /// Of `component`: its service `exe` and what that cannot run without.
    pub fn read<'a>(component: &str, exe: &'a str, others: impl IntoIterator<Item = &'a str>) -> Self {
        let dir = program_files(component);
        let gone = |name: &str| fs::symlink_metadata(dir.join(name)).is_err_and(|err| err.kind() == io::ErrorKind::NotFound);
        Self {
            missing: gone(exe) || others.into_iter().any(gone),
            service_sha256: fs::read(dir.join(exe)).ok().map(|bytes| sha256_hex(&bytes)),
        }
    }
}

/// Reading and hashing the installed files on every look would be waste.
const FILES_FRESH: Duration = Duration::from_secs(20);

/// The installed files, read again only when old or replaced by us.
#[derive(Default)]
pub struct ServiceFiles(Mutex<Option<(Instant, InstalledFiles)>>);

impl ServiceFiles {
    pub fn get(&self, read: impl FnOnce() -> InstalledFiles) -> InstalledFiles {
        let mut cached = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        cached.take_if(|(read_at, _)| read_at.elapsed() >= FILES_FRESH);
        cached.get_or_insert_with(|| (Instant::now(), read())).1.clone()
    }

    pub fn forget(&self) {
        *self.0.lock().unwrap_or_else(PoisonError::into_inner) = None;
    }
}

/// A module's words for why its service did not start or stop. The numbers are
/// Windows error codes.
pub trait ServiceError: Into<AppError> {
    const NOT_INSTALLED: Self;
    const DENIED: Self;
    const ANTIVIRUS: Self;
    const TIMEOUT: Self;
    const START_FAILED: fn(i32) -> Self;
    const STOP_FAILED: fn(i32) -> Self;
}

const POLL: Duration = Duration::from_millis(150);

/// `missing`: whether a program file is gone, looked at anew. `failure`: why a
/// service that stopped at once did so.
pub fn start_and_wait<E: ServiceError>(service: &impl ServiceControl, wait: Duration, missing: impl FnOnce() -> bool, failure: impl FnOnce() -> E) -> Result<(), E> {
    match service.start() {
        Ok(()) | Err(ERROR_SERVICE_ALREADY_RUNNING) => {}
        Err(code) => {
            let missing = missing();
            return Err(match code {
                ERROR_ACCESS_DENIED => E::DENIED,
                code if missing || BLOCKED_CODES.contains(&code) => E::ANTIVIRUS,
                code => E::START_FAILED(code),
            });
        }
    }
    let deadline = Instant::now() + wait;
    loop {
        match service.find() {
            Found::Running => return Ok(()),
            Found::Failed | Found::Stopped => return Err(failure()),
            Found::NotInstalled => return Err(E::NOT_INSTALLED),
            Found::Denied | Found::Starting | Found::Stopping if Instant::now() < deadline => std::thread::sleep(POLL.min(wait)),
            Found::Denied | Found::Starting | Found::Stopping => return Err(E::TIMEOUT),
        }
    }
}

pub fn stop_and_wait<E: ServiceError>(service: &impl ServiceControl, wait: Duration) -> Result<(), E> {
    match service.stop() {
        Ok(()) | Err(ERROR_SERVICE_NOT_ACTIVE) => {}
        Err(ERROR_ACCESS_DENIED) => return Err(E::DENIED),
        Err(code) => return Err(E::STOP_FAILED(code)),
    }
    let deadline = Instant::now() + wait;
    while matches!(service.find(), Found::Running | Found::Starting | Found::Stopping) {
        if Instant::now() >= deadline {
            return Err(E::TIMEOUT);
        }
        std::thread::sleep(POLL.min(wait));
    }
    Ok(())
}

pub fn describe<E: ServiceError>(found: Found, failure: impl FnOnce() -> E) -> ServiceStatus {
    match found {
        Found::NotInstalled => ServiceStatus::NotInstalled,
        Found::Denied => ServiceStatus::NeedsElevation,
        Found::Starting | Found::Running => ServiceStatus::Running,
        Found::Stopping | Found::Stopped => ServiceStatus::Stopped,
        Found::Failed => {
            let reason: AppError = failure().into();
            ServiceStatus::Error { code: reason.code().map(|c| c.code).unwrap_or_default(), message: reason.to_string() }
        }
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
