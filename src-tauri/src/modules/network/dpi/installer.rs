//! The elevated scripts: what goes into them and what their exit codes mean.
//!
//! `install.ps1` and `uninstall.ps1` are fixed text. What is filled in is
//! base64 (file paths, the config), hex (SHA-256), the user's SID after a
//! strict check, and one of two words. They travel as a file whose hash is on
//! the elevated command line (`core::elevate::run_elevated_script_file`).

use std::path::Path;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;

use vanta_dpi_service::config::Config;

use super::lock::Checked;
use super::model::DpiSetupError;

const INSTALL: &str = include_str!("install.ps1");
const UNINSTALL: &str = include_str!("uninstall.ps1");

/// Exit codes of `install.ps1` that mean an antivirus took a file.
const EXIT_BLOCKED: i32 = 14;
/// `uninstall.ps1`: everything is gone but the driver file others still use.
const EXIT_DRIVER_LEFT: i32 = 40;

/// Programs known to change packets the same way (process names without
/// `.exe`, lower case). Two of them at once undo each other's work, and they
/// share the WinDivert driver.
pub const OTHER_TOOLS: &[&str] =
    &["breeze-flow", "goodbyedpi", "winws", "winws2", "zapret", "ciadpi", "byedpi", "spoofdpi", "greentunnel", "powertunnel"];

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

    /// `sc sdset`: SYSTEM and administrators as Windows sets them up; this user
    /// gets `LC` (query status), `RP` (start), `WP` (stop) and `LO`
    /// (interrogate). Not `DC` (change config), `SD` (delete), `WD`/`WO`
    /// (rights, owner): any of those would make the user an administrator.
    pub fn service_sddl(&self) -> String {
        format!("D:(A;;CCLCSWRPWPDTLOCRSDRCWDWO;;;SY)(A;;CCDCLCSWRPWPDTLOCRSDRCWDWO;;;BA)(A;;LCRPWPLO;;;{})", self.0)
    }

    /// The data folder: the user may list it and add files (not folders), and
    /// read, change and delete the files in it, but not execute them
    /// (`0x13019f` has no `FILE_EXECUTE`).
    pub fn data_sddl(&self) -> String {
        format!("O:BAG:SYD:P(A;OICI;FA;;;SY)(A;OICI;FA;;;BA)(A;;0x1200ab;;;{0})(A;OIIO;0x13019f;;;{0})", self.0)
    }
}

/// When Windows starts the service.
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
}

fn base64_path(path: &Path) -> Result<String, DpiSetupError> {
    // A path Windows can hold but text cannot: nothing to be done with it here.
    path.to_str().map(|text| STANDARD.encode(text)).ok_or(DpiSetupError::InstallFailed(0))
}

/// `files` are already checked and held; the script checks them again at
/// their destination.
pub fn install_script(files: &[&Checked], sid: &UserSid, config: &Config, mode: StartMode) -> Result<String, DpiSetupError> {
    let mut list = Vec::new();
    for file in files {
        list.push(format!("  @{{ Name = '{}'; Sha256 = '{}'; From = '{}' }}", file.name, file.sha256, base64_path(file.path())?));
    }
    let config = serde_json::to_vec_pretty(config).map_err(|_| DpiSetupError::ConfigNotWritten)?;
    let mode = match mode {
        StartMode::Demand => "Manual",
        StartMode::WithWindows => "Automatic",
    };
    Ok(INSTALL
        .replace("@FILES@", &list.join("\n"))
        .replace("@CONFIG@", &STANDARD.encode(config))
        .replace("@MODE@", mode)
        .replace("@SERVICE_SDDL@", &sid.service_sddl())
        .replace("@DATA_SDDL@", &sid.data_sddl()))
}

pub fn uninstall_script() -> String {
    let tools: Vec<String> = OTHER_TOOLS.iter().map(|name| format!("'{name}'")).collect();
    UNINSTALL.replace("@TOOLS@", &tools.join(", "))
}

/// Short enough for the command line.
pub fn start_mode_script(mode: StartMode) -> String {
    let mode = match mode {
        StartMode::Demand => "demand",
        StartMode::WithWindows => "auto",
    };
    format!("$sc=[Environment]::SystemDirectory+'\\sc.exe';& $sc config VantaDeckDpi start= {mode}|Out-Null;exit $LASTEXITCODE")
}

pub fn installed(code: i32) -> Result<(), DpiSetupError> {
    match code {
        0 => Ok(()),
        EXIT_BLOCKED => Err(DpiSetupError::Antivirus),
        step => Err(DpiSetupError::InstallFailed(step)),
    }
}

/// `Ok(true)`: the driver file stayed.
pub fn uninstalled(code: i32) -> Result<bool, DpiSetupError> {
    match code {
        0 => Ok(false),
        EXIT_DRIVER_LEFT => Ok(true),
        step => Err(DpiSetupError::UninstallFailed(step)),
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::process::Command;

    use super::*;
    use crate::core::elevate;
    use crate::core::error::AppResult;
    use crate::core::test_support::scratch;
    use crate::modules::network::dpi::lock;

    const USER: &str = "S-1-5-21-1111111111-2222222222-3333333333-1001";

    fn sid() -> Result<UserSid, DpiSetupError> {
        UserSid::parse(USER).ok_or(DpiSetupError::UserUnknown)
    }

    fn sample(config: &Config, mode: StartMode) -> AppResult<String> {
        let dir = scratch("dpi ğ 'quote'")?;
        let file = lock::tests::checked(dir.join("vanta-dpi-service.exe"))?;
        let script = install_script(&[&file], &sid()?, config, mode)?;
        drop(file);
        fs::remove_dir_all(dir)?;
        Ok(script)
    }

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
    fn the_user_may_start_and_stop_the_service_and_nothing_more() -> AppResult<()> {
        let sddl = sid()?.service_sddl();
        let aces: Vec<&str> = sddl.trim_start_matches("D:(").trim_end_matches(')').split(")(").collect();
        let user: Vec<&&str> = aces.iter().filter(|ace| ace.ends_with(USER)).collect();
        assert_eq!(user, [&format!("A;;LCRPWPLO;;;{USER}").as_str()]);
        let rights = "LCRPWPLO".as_bytes().chunks(2).map(|r| String::from_utf8_lossy(r).into_owned()).collect::<Vec<_>>();
        for refused in ["DC", "SD", "WD", "WO", "CC", "GA", "GW", "GX"] {
            assert!(!rights.iter().any(|r| r == refused), "{refused}");
        }
        assert!(aces.iter().all(|ace| ["SY", "BA", USER].iter().any(|who| ace.ends_with(who))), "nobody else: {sddl}");
        Ok(())
    }

    #[test]
    fn the_install_script_holds_only_checked_values() -> AppResult<()> {
        let evil = Config { include: vec!["a.example'; calc; '".into()], ..Config::default() };
        let script = sample(&evil, StartMode::Demand)?;
        assert!(!script.contains("calc") && !script.contains("a.example"), "the config travels as base64");
        assert!(!script.contains('@') || script.lines().filter(|l| l.contains('@')).all(|l| l.contains("@(") || l.contains("@{") || l.trim_start().starts_with('#')), "every place is filled");
        assert!(script.is_ascii() && !script.contains('`'));
        assert!(script.contains("$mode = 'Manual'") && sample(&Config::default(), StartMode::WithWindows)?.contains("$mode = 'Automatic'"));
        assert!(script.contains(&sid()?.service_sddl()) && script.contains(&sid()?.data_sddl()));
        // Nothing the service runs may lie in the folder the user can write to.
        assert!(script.contains("$exe = $bin + '\\vanta-dpi-service.exe'") && script.contains("$to = $bin + '\\' + $f.Name"));
        Ok(())
    }

    #[test]
    fn the_shared_driver_is_only_stopped_when_it_is_ours_and_unused() {
        let script = uninstall_script();
        let stop = script.lines().position(|l| l.contains("stop WinDivert"));
        let guard = script.lines().position(|l| l.contains("-eq $driver -and -not (Test-DriverInUse)"));
        assert!(guard.is_some() && guard.map(|at| at + 1) == stop);
        assert_eq!(script.matches("WinDivert |").count(), 1, "stopped in one place, deleted nowhere");
        assert!(!script.contains("delete WinDivert"));
        for tool in ["'breeze-flow'", "'goodbyedpi'", "'winws'"] {
            assert!(script.contains(tool), "{tool}");
        }
    }

    #[test]
    fn exit_codes_say_what_happened() {
        assert_eq!(installed(0), Ok(()));
        assert_eq!(installed(14), Err(DpiSetupError::Antivirus));
        assert_eq!(installed(16), Err(DpiSetupError::InstallFailed(16)));
        assert_eq!((uninstalled(0), uninstalled(40), uninstalled(18)), (Ok(false), Ok(true), Err(DpiSetupError::UninstallFailed(18))));
    }

    /// Parses only: nothing in the scripts runs.
    #[test]
    fn powershell_parses_every_script_and_windows_every_descriptor() -> AppResult<()> {
        let scripts = [
            sample(&Config::default(), StartMode::Demand)?,
            uninstall_script(),
            start_mode_script(StartMode::Demand),
            start_mode_script(StartMode::WithWindows),
        ];
        for script in scripts {
            let parse = "$e = $null; [void][Management.Automation.Language.Parser]::ParseInput($env:VANTA_TEST, [ref]$null, [ref]$e); $e.Count; $e";
            let output = Command::new(elevate::powershell()).args(["-NoProfile", "-NonInteractive", "-Command", parse]).env("VANTA_TEST", &script).output()?;
            assert_eq!(String::from_utf8_lossy(&output.stdout).trim(), "0", "{script}");
        }
        for (sddl, aces) in [(sid()?.service_sddl(), "3"), (sid()?.data_sddl(), "4")] {
            let read = "(New-Object Security.AccessControl.RawSecurityDescriptor($env:VANTA_TEST)).DiscretionaryAcl.Count";
            let output = Command::new(elevate::powershell()).args(["-NoProfile", "-NonInteractive", "-Command", read]).env("VANTA_TEST", &sddl).output()?;
            assert_eq!(String::from_utf8_lossy(&output.stdout).trim(), aces, "{sddl}");
        }
        Ok(())
    }
}
