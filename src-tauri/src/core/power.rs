//! Windows power plans through `powercfg` (no admin rights needed to switch
//! between existing plans) and the system sleep call. Parsing is pure; the
//! runner passes only GUIDs that passed [`is_guid`] — never text from the
//! webview. Shared by `automation` (switches the plan, sleeps) and
//! `maintenance` (shows the active plan, read-only).

use std::process::Command;

use serde::Serialize;

use crate::core::error::{AppError, AppResult};

/// The active plan, for display. Windows words `name` in its own language, so
/// the frontend names the plans it knows by `guid` and shows `name` for others.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ActivePlan {
    /// Lowercase.
    pub guid: String,
    /// `None` when Windows gave none.
    pub name: Option<String>,
}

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

/// The plan's name in `powercfg /getactivescheme` output: the last
/// parenthesised text after the GUID (`… 381b4222-…  (Balanced)` → `Balanced`).
/// Localized by Windows, so it is for display only.
pub fn parse_active_name(output: &str) -> Option<String> {
    let line = output.lines().find(|l| !guids(l).is_empty())?;
    let open = line.rfind('(')?;
    let close = line[open..].find(')')? + open;
    let name = line[open + 1..close].trim();
    (!name.is_empty()).then(|| name.to_owned())
}

/// A System32 tool's path: the system copy, not whatever the PATH finds first.
fn system_tool(exe: &str) -> std::path::PathBuf {
    let system_root = std::env::var_os("SystemRoot").unwrap_or_else(|| "C:\\Windows".into());
    std::path::Path::new(&system_root).join("System32").join(exe)
}

fn powercfg(args: &[&str]) -> AppResult<String> {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let output = Command::new(system_tool("powercfg.exe")).args(args).creation_flags(CREATE_NO_WINDOW).output()?;
    if !output.status.success() {
        return Err(AppError::Remote("Güç planı değiştirilemedi (powercfg hata verdi)".into()));
    }
    Ok(String::from_utf8_lossy(&output.stdout).into_owned())
}

/// The active plan's GUID. Blocking.
pub fn active() -> AppResult<String> {
    parse_active(&powercfg(&["/getactivescheme"])?).ok_or_else(|| AppError::Remote("Etkin güç planı okunamadı".into()))
}

/// The active plan's GUID and name. Blocking.
pub fn active_plan() -> AppResult<ActivePlan> {
    let output = powercfg(&["/getactivescheme"])?;
    let guid = parse_active(&output).ok_or_else(|| AppError::Remote("Etkin güç planı okunamadı".into()))?;
    Ok(ActivePlan { guid, name: parse_active_name(&output) })
}

/// The fixed command that puts the PC to sleep without any `unsafe` Win32
/// call: `rundll32 powrprof.dll,SetSuspendState Sleep` (`0,1,0` = sleep not hibernate,
/// forced so no app can veto it after the user's own 60 s countdown, wake events allowed). Exposed so a test can pin it.
pub const SUSPEND_ARGS: [&str; 2] = ["powrprof.dll,SetSuspendState", "0,1,0"];

/// Puts the PC to sleep now (it hibernates instead if Windows has sleep
/// disabled and hibernation on). No window flashes. Blocking; returns once
/// the call was made, which on a PC that really sleeps is after it wakes.
pub fn suspend() -> AppResult<()> {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let status = Command::new(system_tool("rundll32.exe")).args(SUSPEND_ARGS).creation_flags(CREATE_NO_WINDOW).status()?;
    if status.success() { Ok(()) } else { Err(AppError::Remote("Sistem uyutulamadı".into())) }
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
    fn the_plan_name_is_the_last_parenthesised_text_of_the_guid_line() {
        let english = "Power Scheme GUID: 381b4222-f694-41f0-9685-ff5bb260df2e  (Balanced)\r\n";
        let turkish = "Güç Düzeni GUID'si: 8c5e7fda-e8bf-4a96-9a85-a6e23a8c635c  (Yüksek performans)";
        let custom = "Power Scheme GUID: a1841308-3541-4fab-bc81-f71556f20b4a  (My plan (work))";
        assert_eq!(parse_active_name(english).as_deref(), Some("Balanced"));
        assert_eq!(parse_active_name(turkish).as_deref(), Some("Yüksek performans"));
        assert_eq!(parse_active_name(custom).as_deref(), Some("work"), "only the last group");
        assert_eq!(parse_active_name("Power Scheme GUID: 381b4222-f694-41f0-9685-ff5bb260df2e  ()"), None);
        assert_eq!(parse_active_name("no guid (here)"), None);
    }

    #[test]
    fn sleeping_uses_one_fixed_command_without_user_text() {
        assert_eq!(SUSPEND_ARGS, ["powrprof.dll,SetSuspendState", "0,1,0"]);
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
