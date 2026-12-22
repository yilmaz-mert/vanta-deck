//! The elevated scripts: what goes into them and what their exit codes mean.
//!
//! `install.ps1` and `uninstall.ps1`, each behind `core/service_setup.ps1`, are
//! fixed text. What is filled in is base64 (file paths, the config), hex
//! (SHA-256), the user's SID after a strict check, and one of two words. They
//! travel as a file whose hash is on the elevated command line
//! (`core::elevate::run_elevated_script_file`).

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;

use vanta_hw_service::config::Config;

use super::model::HardwareError;
use crate::core::setup_files::Checked;
use crate::core::win_service::{StartMode, UserSid};

const INSTALL: &str = concat!(include_str!("../../core/service_setup.ps1"), include_str!("install.ps1"));
pub const UNINSTALL: &str = concat!(include_str!("../../core/service_setup.ps1"), include_str!("uninstall.ps1"));

/// An antivirus took a file.
const EXIT_BLOCKED: i32 = 14;
/// PawnIO's own installer did not succeed.
const EXIT_PAWNIO: i32 = 19;
/// Windows' own "done, restart the computer".
const EXIT_RESTART: i32 = 3010;

/// `files` are already checked and held; the script checks them again at
/// their destination.
pub fn install_script(files: &[&Checked], sid: &UserSid, config: &Config, mode: StartMode) -> Result<String, HardwareError> {
    let mut list = Vec::new();
    for file in files {
        // A path Windows can hold but text cannot: nothing to be done with it here.
        let from = file.path().to_str().map(|text| STANDARD.encode(text)).ok_or(HardwareError::InstallFailed(0))?;
        list.push(format!("  @{{ Name = '{}'; Sha256 = '{}'; From = '{from}' }}", file.name, file.sha256));
    }
    let config = serde_json::to_vec_pretty(config).map_err(|_| HardwareError::ConfigNotWritten)?;
    Ok(INSTALL
        .replace("@FILES@", &list.join("\n"))
        .replace("@CONFIG@", &STANDARD.encode(config))
        .replace("@MODE@", mode.word())
        .replace("@USER@", sid.as_str())
        .replace("@SERVICE_SDDL@", &sid.service_sddl())
        .replace("@DATA_SDDL@", &sid.data_sddl()))
}

pub fn installed(code: i32) -> Result<(), HardwareError> {
    match code {
        0 => Ok(()),
        EXIT_BLOCKED => Err(HardwareError::Antivirus),
        EXIT_PAWNIO => Err(HardwareError::PawnIoFailed),
        step => Err(HardwareError::InstallFailed(step)),
    }
}

/// Whether the computer must be restarted for the BIOS to have its fans back.
pub fn uninstalled(code: i32) -> Result<bool, HardwareError> {
    match code {
        0 => Ok(false),
        EXIT_RESTART => Ok(true),
        step => Err(HardwareError::UninstallFailed(step)),
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::Path;
    use std::process::Command;

    use vanta_hw_service::config::Profile;
    use vanta_hw_service::protocol::{SERVICE_NAME, is_user_sid};

    use super::*;
    use crate::core::elevate;
    use crate::core::error::AppResult;
    use crate::core::setup_files::tests::checked;
    use crate::core::test_support::{junction, scratch};

    const USER: &str = "S-1-5-21-1111111111-2222222222-3333333333-1001";

    fn sid() -> Result<UserSid, HardwareError> {
        UserSid::parse(USER).ok_or(HardwareError::UserUnknown)
    }

    fn sample(config: &Config, mode: StartMode) -> AppResult<String> {
        let dir = scratch("hw ğ 'quote'")?;
        let file = checked(dir.join("vanta-hw-service.exe"))?;
        let script = install_script(&[&file], &sid()?, config, mode)?;
        drop(file);
        fs::remove_dir_all(dir)?;
        Ok(script)
    }

    #[test]
    fn the_install_script_holds_only_checked_values() -> AppResult<()> {
        let evil = Profile { id: "a'; calc; '".into(), fans: Default::default(), others: Default::default() };
        let script = sample(&Config { profiles: vec![evil], ..Config::default() }, StartMode::Demand)?;
        assert!(!script.contains("calc") && !script.contains("'quote'"), "config and paths travel as base64");
        assert!(script.lines().filter(|l| l.contains('@')).all(|l| l.contains("@(") || l.contains("@{") || l.trim_start().starts_with('#')), "every place is filled");
        assert!(script.is_ascii() && !script.contains('`'));
        assert!(script.contains(&sid()?.service_sddl()) && script.contains(&sid()?.data_sddl()));
        assert!(script.contains(&format!("$user = '{USER}'")) && is_user_sid(USER), "the service takes the same form");
        assert!(script.contains("$mode = 'Manual'") && sample(&Config::default(), StartMode::WithWindows)?.contains("$mode = 'Automatic'"));
        Ok(())
    }

    /// The order and the places the whole protection rests on.
    #[test]
    fn programs_lie_where_the_user_cannot_write_and_pawnio_is_never_replaced() -> AppResult<()> {
        let script = sample(&Config::default(), StartMode::Demand)?;
        for line in [
            "$exe = $bin + '\\vanta-hw-service.exe'",
            "$to = $bin + '\\' + $f.Name",
            "$pawnio = $bin + '\\PawnIO_setup.exe'",
            "Set-Folder $bin $binAcl",
            "Set-Folder $data $dataAcl",
            "$dataAcl = $binAcl",
            "if (-not (Test-PawnIo)) {",
            "-StartupType $mode",
            "StartMode = $mode;",
            "restart/1000/restart/10000/restart/60000",
        ] {
            assert!(script.contains(line), "{line}");
        }
        let at = |text: &str| script.find(text).unwrap_or(0);
        assert!(script.contains("if ($got -ne $f.Sha256)") && at("\nCopy-Programs") < at("Start-Process -FilePath $pawnio"), "checked before it is run");
        assert!(at("Set-Folder $settings $closedAcl") < at("WriteAllBytes($config") && at("WriteAllBytes($config") < at("Set-Folder $settings $settingsAcl"));
        assert!(script.contains(&format!("$name = '{SERVICE_NAME}'")) && UNINSTALL.contains(&format!("$name = '{SERVICE_NAME}'")));
        // Shared with other programs: neither script stops, removes or unloads it.
        for text in [script.as_str(), UNINSTALL] {
            assert!(!text.contains("-uninstall") && !text.to_lowercase().contains("delete pawnio") && !text.to_lowercase().contains("stop pawnio"));
        }
        Ok(())
    }

    #[test]
    fn a_service_that_does_not_stop_is_not_removed() {
        let at = |text: &str| UNINSTALL.find(text).unwrap_or(usize::MAX);
        assert!(at("exit 18") < at("& $sc delete") && at("& $sc delete") < at("Remove-Folder $bin"));
        assert!(at("ReadAllText($data + '\\bios-backup.json')") < at("Remove-Folder $settings"), "looked at while it is there");
        assert_eq!(UNINSTALL.matches("[IO.Directory]::Delete($path, $false)").count(), 1, "never a whole tree");
        assert!(!UNINSTALL.contains('@') && UNINSTALL.is_ascii());
    }

    #[test]
    fn exit_codes_say_what_happened() {
        assert_eq!((installed(0), installed(14), installed(19)), (Ok(()), Err(HardwareError::Antivirus), Err(HardwareError::PawnIoFailed)));
        assert_eq!(installed(16), Err(HardwareError::InstallFailed(16)));
        assert_eq!((uninstalled(0), uninstalled(3010), uninstalled(18)), (Ok(false), Ok(true), Err(HardwareError::UninstallFailed(18))));
    }

    /// Runs one part of the install script on folders of this test. `before`
    /// defines everything the part uses: no real service, folder or right.
    fn run_part(before: &str, from: &str, to: &str, root: &Path) -> AppResult<()> {
        let script = sample(&Config::default(), StartMode::Demand)?;
        let part = script.split_once(from).and_then(|(_, rest)| rest.split_once(to)).map(|(part, _)| part).unwrap_or_default();
        assert!(!part.is_empty() && !part.contains("sc.exe"), "{part}");
        let paths = "$ErrorActionPreference = 'Stop'; $root = $env:VANTA_TEST; $name = 'vanta-test'; $files = @(); $sc = { }
$shared = $root + '\\shared'; $data = $shared + '\\hardware'; $settings = $data + '\\config'
$app = $root + '\\app'; $bin = $app + '\\hardware'; $pawnio = $bin + '\\PawnIO_setup.exe'; $config = $settings + '\\config.json'";
        let test_link = script.lines().find(|l| l.starts_with("function Test-Link")).unwrap_or_default();
        let command = format!("{test_link}\n{paths}\n{before}\n{from}{part}\n{}", if from.contains("function") { "Leave 15" } else { "" });
        Command::new(elevate::powershell()).args(["-NoProfile", "-NonInteractive", "-Command", &command]).env("VANTA_TEST", root).output()?;
        Ok(())
    }

    /// Someone else's folder behind a link in the place of ours or its parent.
    #[test]
    fn undoing_an_installation_deletes_nothing_behind_a_link() -> AppResult<()> {
        for link in ["shared", "shared\\hardware", ""] {
            let root = scratch("hw-undo")?;
            let elsewhere = root.join("elsewhere");
            let ours = if link.is_empty() { root.join("shared\\hardware") } else { elsewhere.join(if link == "shared" { "hardware" } else { "" }) };
            fs::create_dir_all(ours.join("config"))?;
            for file in ["a.txt", "config\\b.txt"] {
                fs::write(ours.join(file), "x")?;
            }
            if !link.is_empty() {
                let link = root.join(link);
                fs::create_dir_all(link.parent().unwrap_or(&root))?;
                junction(&link, &elsewhere)?;
            }
            run_part("$old = $null", "function Leave", "function Test-PawnIo", &root)?;
            assert_eq!(ours.join("config\\b.txt").exists() && ours.join("a.txt").exists(), !link.is_empty(), "{link}");
            if link.is_empty() {
                assert!(!root.join("shared").exists(), "ours is undone");
            } else {
                fs::remove_dir(root.join(link))?;
            }
            fs::remove_dir_all(root)?;
        }
        Ok(())
    }

    /// The service would take a planted backup for the BIOS's own values.
    #[test]
    fn a_first_installation_keeps_no_file_that_was_there_before() -> AppResult<()> {
        for (old, kept) in [("$null", false), ("@{ }", true)] {
            let root = scratch("hw-planted")?;
            let data = root.join("shared\\hardware");
            fs::create_dir_all(&data)?;
            fs::write(data.join("bios-backup.json"), "{}")?;
            let before = format!(
                "$old = {old}; $sharedAcl = $dataAcl = $closedAcl = $settingsAcl = ''; $anchorAcl = 'D:P(A;;FA;;;WD)'; $configBytes = [byte[]]@(1)
function Set-Folder($path, $sddl) {{ [void][IO.Directory]::CreateDirectory($path) }}
function Leave($code) {{ exit $code }}"
            );
            run_part(&before, "# 4. ProgramData", "# 5. The service", &root)?;
            assert!(data.join("config\\config.json").exists(), "the part ran");
            assert_eq!(data.join("bios-backup.json").exists(), kept, "a repair keeps the backup, a first installation none");
            fs::remove_dir_all(root)?;
        }
        Ok(())
    }

    /// Parses only: nothing in the scripts runs.
    #[test]
    fn powershell_parses_both_scripts_and_windows_every_descriptor() -> AppResult<()> {
        let install = sample(&Config::default(), StartMode::WithWindows)?;
        for script in [install.as_str(), UNINSTALL] {
            let parse = "$e = $null; [void][Management.Automation.Language.Parser]::ParseInput($env:VANTA_TEST, [ref]$null, [ref]$e); $e.Count; $e";
            let output = Command::new(elevate::powershell()).args(["-NoProfile", "-NonInteractive", "-Command", parse]).env("VANTA_TEST", script).output()?;
            assert_eq!(String::from_utf8_lossy(&output.stdout).trim(), "0", "{script}");
        }
        let descriptors: Vec<&str> = install.lines().filter_map(|l| l.split_once("'O:BAG:SYD:P")).filter_map(|(_, rest)| rest.strip_suffix('\'')).collect();
        assert_eq!(descriptors.len(), 5, "program, shared, closed, settings, anchor");
        for dacl in descriptors {
            let read = "(New-Object Security.AccessControl.RawSecurityDescriptor($env:VANTA_TEST)).DiscretionaryAcl.Count";
            let sddl = format!("O:BAG:SYD:P{dacl}");
            let output = Command::new(elevate::powershell()).args(["-NoProfile", "-NonInteractive", "-Command", read]).env("VANTA_TEST", &sddl).output()?;
            assert_eq!(String::from_utf8_lossy(&output.stdout).trim(), dacl.matches('(').count().to_string(), "{sddl}");
        }
        Ok(())
    }
}
