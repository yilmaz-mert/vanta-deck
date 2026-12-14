//! Windows power plans through `powercfg` (no admin rights needed to switch
//! between existing plans). Parsing is pure; the runner passes only GUIDs
//! that passed [`is_guid`] — never text from the webview.

use std::process::Command;

use crate::core::error::{AppError, AppResult};

/// `xxxxxxxx-xxxx-xxxx-xxxx-xxxxxxxxxxxx`, hex digits only.
pub fn is_guid(text: &str) -> bool {
    let groups: Vec<&str> = text.split('-').collect();
    groups.len() == 5
        && groups.iter().zip([8, 4, 4, 4, 12]).all(|(g, len)| g.len() == len && g.chars().all(|c| c.is_ascii_hexdigit()))
}

/// Every GUID in `output`, lowercased, in order. `powercfg` text is localized
/// ("Power Scheme GUID: … (Balanced)", "Güç Düzeni GUID'si: … (Dengeli)"), so
/// only the GUID shape is trusted.
pub fn guids(output: &str) -> Vec<String> {
    output
        .split(|c: char| !(c.is_ascii_hexdigit() || c == '-'))
        .filter(|word| is_guid(word))
        .map(str::to_ascii_lowercase)
        .collect()
}

/// The active plan in `powercfg /getactivescheme` output.
pub fn parse_active(output: &str) -> Option<String> {
    guids(output).into_iter().next()
}

fn powercfg(args: &[&str]) -> AppResult<String> {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    // The system copy, not whatever `powercfg` the PATH finds first.
    let system_root = std::env::var_os("SystemRoot").unwrap_or_else(|| "C:\\Windows".into());
    let exe = std::path::Path::new(&system_root).join("System32").join("powercfg.exe");
    let output = Command::new(exe).args(args).creation_flags(CREATE_NO_WINDOW).output()?;
    if !output.status.success() {
        return Err(AppError::Remote("Güç planı değiştirilemedi (powercfg hata verdi)".into()));
    }
    Ok(String::from_utf8_lossy(&output.stdout).into_owned())
}

/// The active plan's GUID. Blocking.
pub fn active() -> AppResult<String> {
    parse_active(&powercfg(&["/getactivescheme"])?).ok_or_else(|| AppError::Remote("Etkin güç planı okunamadı".into()))
}

/// Whether the plan exists on this PC (Modern Standby PCs often lack High Performance). Blocking.
pub fn exists(guid: &str) -> AppResult<bool> {
    Ok(guids(&powercfg(&["/list"])?).iter().any(|g| g.eq_ignore_ascii_case(guid)))
}

/// Makes `guid` the active plan. Blocking.
pub fn set_active(guid: &str) -> AppResult<()> {
    if !is_guid(guid) {
        return Err(AppError::InvalidInput("Geçersiz güç planı kimliği".into()));
    }
    powercfg(&["/setactive", guid]).map(|_| ())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_active_plan_is_read_from_localized_output() {
        let english = "Power Scheme GUID: 381b4222-f694-41f0-9685-ff5bb260df2e  (Balanced)\r\n";
        let turkish = "Güç Düzeni GUID'si: 8C5E7FDA-E8BF-4A96-9A85-A6E23A8C635C  (Yüksek performans)";
        assert_eq!(parse_active(english).as_deref(), Some("381b4222-f694-41f0-9685-ff5bb260df2e"));
        assert_eq!(parse_active(turkish).as_deref(), Some("8c5e7fda-e8bf-4a96-9a85-a6e23a8c635c"), "lowercased");
        assert_eq!(parse_active("Erişim engellendi."), None);
    }

    #[test]
    fn the_plan_list_yields_every_guid() {
        let list = "Existing Power Schemes (* Active)\n-----------------------------------\n\
            Power Scheme GUID: 381b4222-f694-41f0-9685-ff5bb260df2e  (Balanced) *\n\
            Power Scheme GUID: a1841308-3541-4fab-bc81-f71556f20b4a  (Power saver)\n";
        assert_eq!(guids(list), ["381b4222-f694-41f0-9685-ff5bb260df2e", "a1841308-3541-4fab-bc81-f71556f20b4a"]);
    }

    #[test]
    fn only_well_formed_guids_pass() {
        assert!(is_guid("381b4222-f694-41f0-9685-ff5bb260df2e"));
        for bad in ["", "381b4222", "381b4222-f694-41f0-9685-ff5bb260df2g", "381b4222-f694-41f0-9685-ff5bb260df2e0", "/setactive x", "381b4222-f694-41f0-9685ff5bb260df2e"] {
            assert!(!is_guid(bad), "{bad}");
        }
        assert!(matches!(set_active("SCHEME_MAX & calc"), Err(AppError::InvalidInput(_))), "never reaches powercfg");
    }
}
