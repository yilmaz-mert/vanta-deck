//! The elevated scripts: what goes into them and what their exit codes mean.
//!
//! `install.ps1` and `uninstall.ps1`, each behind `core/service_setup.ps1`, are
//! fixed text. What is filled in is base64 (file paths, the config), hex
//! (SHA-256), the user's SID after a strict check, and one of two words. They
//! travel as a file whose hash is on the elevated command line
//! (`core::elevate::run_elevated_script_file`).

use std::path::Path;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;

use vanta_dpi_service::config::Config;

use super::model::DpiSetupError;
use crate::core::setup_files::Checked;
use crate::core::win_service::{StartMode, UserSid};

const INSTALL: &str = concat!(include_str!("../../../core/service_setup.ps1"), include_str!("install.ps1"));
const UNINSTALL: &str = concat!(include_str!("../../../core/service_setup.ps1"), include_str!("uninstall.ps1"));

/// Exit codes of `install.ps1` that mean an antivirus took a file.
const EXIT_BLOCKED: i32 = 14;
/// `uninstall.ps1`: everything is gone but the driver file others still use.
const EXIT_DRIVER_LEFT: i32 = 40;

/// Programs known to change packets the same way (process names without
/// `.exe`, lower case). Two of them at once undo each other's work, and they
/// share the WinDivert driver.
pub const OTHER_TOOLS: &[&str] =
    &["breeze-flow", "goodbyedpi", "winws", "winws2", "zapret", "ciadpi", "byedpi", "spoofdpi", "greentunnel", "powertunnel"];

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
    Ok(INSTALL
        .replace("@FILES@", &list.join("\n"))
        .replace("@CONFIG@", &STANDARD.encode(config))
        .replace("@MODE@", mode.word())
        .replace("@SERVICE_SDDL@", &sid.service_sddl())
        .replace("@DATA_SDDL@", &sid.data_sddl()))
}

pub fn uninstall_script() -> String {
    let tools: Vec<String> = OTHER_TOOLS.iter().map(|name| format!("'{name}'")).collect();
    UNINSTALL.replace("@TOOLS@", &tools.join(", "))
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

    use super::super::machine::SERVICE;
    use super::*;
    use crate::core::elevate;
    use crate::core::error::AppResult;
    use crate::core::setup_files::tests::checked;
    use crate::core::test_support::{junction, scratch};

    const USER: &str = "S-1-5-21-1111111111-2222222222-3333333333-1001";

    fn sid() -> Result<UserSid, DpiSetupError> {
        UserSid::parse(USER).ok_or(DpiSetupError::UserUnknown)
    }

    fn sample(config: &Config, mode: StartMode) -> AppResult<String> {
        let dir = scratch("dpi ğ 'quote'")?;
        let file = checked(dir.join("vanta-dpi-service.exe"))?;
        let script = install_script(&[&file], &sid()?, config, mode)?;
        drop(file);
        fs::remove_dir_all(dir)?;
        Ok(script)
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

    /// Someone else's folder behind a link in the place of our parent folder.
    /// Runs only the undoing, on folders of this test: no real service or right.
    #[test]
    fn undoing_an_installation_deletes_nothing_behind_a_link() -> AppResult<()> {
        let script = sample(&Config::default(), StartMode::Demand)?;
        let leave = script.split_once("function Leave").and_then(|(_, rest)| rest.split_once("# 1. A running")).map(|(part, _)| part).unwrap_or_default();
        assert!(!leave.is_empty() && !leave.contains("sc.exe"), "{leave}");
        let test_link = script.lines().find(|l| l.starts_with("function Test-Link")).unwrap_or_default();
        let command = format!(
            "{test_link}
$ErrorActionPreference = 'Stop'; $root = $env:VANTA_TEST; $name = 'vanta-test'; $files = @(); $sc = {{ }}; $old = $null
$shared = $root + '\\shared'; $data = $shared + '\\dpi'; $app = $root + '\\app'; $bin = $app + '\\dpi'
function Leave{leave}
Leave 15"
        );
        for linked in [true, false] {
            let root = scratch("dpi-undo")?;
            let shared = root.join("shared");
            let real = if linked { root.join("elsewhere") } else { shared.clone() };
            fs::create_dir_all(real.join("dpi"))?;
            fs::write(real.join("dpi\\a.txt"), "x")?;
            if linked {
                junction(&shared, &real)?;
            }
            Command::new(elevate::powershell()).args(["-NoProfile", "-NonInteractive", "-Command", &command]).env("VANTA_TEST", &root).output()?;
            assert_eq!(real.join("dpi\\a.txt").exists(), linked);
            if linked {
                fs::remove_dir(&shared)?;
            } else {
                assert!(!shared.exists(), "ours is undone");
            }
            fs::remove_dir_all(root)?;
        }
        Ok(())
    }

    /// The shared copying, on folders of this test: `Set-Folder` gives no rights.
    #[test]
    fn programs_are_copied_and_a_changed_one_is_taken_back() -> AppResult<()> {
        let root = scratch("dpi ğ 'copy'")?;
        let file = checked(root.join("vanta-dpi-service.exe"))?;
        let script = install_script(&[&file], &sid()?, &Config::default(), StartMode::Demand)?;
        let (shared, own) = script.split_once("# Installs (or").unwrap_or_default();
        let files = own.split_once("$files = @(").and_then(|(_, rest)| rest.split_once("\n)")).map(|(part, _)| part).unwrap_or_default();
        let to = root.join("app\\dpi").join(&file.name);
        for (sha256, code) in [(file.sha256.as_str(), 0), (&"0".repeat(64), 13)] {
            let files = files.replace(&file.sha256, sha256);
            let command = format!(
                "{shared}
$app = $env:VANTA_TEST + '\\app'; $bin = $app + '\\dpi'; $files = @({files}
)
function Set-Folder($path, $sddl) {{ [void][IO.Directory]::CreateDirectory($path) }}
function Leave($code) {{ exit $code }}
Copy-Programs
exit 0"
            );
            let script = root.join("test.ps1");
            fs::write(&script, command)?;
            let run = "& ([ScriptBlock]::Create([IO.File]::ReadAllText($env:VANTA_TEST + '\\test.ps1')))";
            let status = Command::new(elevate::powershell()).args(["-NoProfile", "-NonInteractive", "-Command", run]).env("VANTA_TEST", &root).status()?;
            assert_eq!((status.code(), fs::read(&to).ok()), (Some(code), (code == 0).then(|| fs::read(file.path())).transpose()?));
        }
        drop(file);
        fs::remove_dir_all(root)?;
        Ok(())
    }

    /// Parses only: nothing in the scripts runs.
    #[test]
    fn powershell_parses_every_script_and_windows_every_descriptor() -> AppResult<()> {
        let scripts = [
            sample(&Config::default(), StartMode::Demand)?,
            uninstall_script(),
            SERVICE.start_mode_script(StartMode::Demand),
            SERVICE.start_mode_script(StartMode::WithWindows),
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
