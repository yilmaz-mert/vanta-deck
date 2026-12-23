//! Windows power plans through `powercfg` (no admin rights needed to switch
//! between existing plans) and the system sleep call. Parsing is pure; the
//! runner passes only GUIDs that passed [`is_guid`] — never text from the
//! webview. Shared by `automation` (switches the plan, sleeps) and
//! `maintenance` (shows the active plan, read-only).

use std::process::{Command, ExitStatus, Stdio};

use serde::Serialize;

use crate::core::elevate::{CREATE_NO_WINDOW, powershell};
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
pub(super) fn system_tool(exe: &str) -> std::path::PathBuf {
    let system_root = std::env::var_os("SystemRoot").unwrap_or_else(|| "C:\\Windows".into());
    std::path::Path::new(&system_root).join("System32").join(exe)
}

fn powercfg(args: &[&str]) -> AppResult<String> {
    use std::os::windows::process::CommandExt;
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

/// How this PC sleeps.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Sleep {
    /// S1–S3: the memory stays powered, everything else is off.
    Standby,
    /// S0 low power idle ("Modern Standby"): the PC sleeps when its screen goes off.
    Modern,
}

/// The sleep Windows offers in `powercfg /a` output; `None` when it has none
/// (a PC that could only hibernate). The text is localized, so only the names
/// of the states count (`Standby (S3)`, `Bekleme (S3)`) and the shape: what is
/// available comes first, up to an empty line; what is not has its reason
/// under it, behind a tab.
fn parse_sleep(output: &str) -> Option<Sleep> {
    let mut lines = output.lines().skip_while(|l| l.trim().is_empty());
    let available: Vec<&str> = lines.by_ref().take_while(|l| !l.trim().is_empty()).collect();
    if available.iter().any(|l| l.starts_with('\t')) {
        return None;
    }
    let has = |state: &str| available.iter().any(|l| l.split(|c: char| !c.is_ascii_alphanumeric()).any(|word| word == state));
    if ["S1", "S2", "S3"].into_iter().any(has) {
        Some(Sleep::Standby)
    } else {
        has("S0").then_some(Sleep::Modern)
    }
}

/// Sleep, not hibernate; no app is overruled, wake events stay on. Windows'
/// own answer becomes the exit code. It is one byte (`BOOLEAN`), and so are
/// the arguments: .NET's own `Application.SetSuspendState` reads four, three of
/// them left over from something else, and takes a refusal for a yes.
/// (`rundll32 powrprof.dll,SetSuspendState` cannot do it: it hands the
/// function no arguments, and the PC hibernates.)
const STANDBY_SCRIPT: &str = "$ErrorActionPreference = 'Stop'; \
Add-Type -Namespace Vanta -Name Power -MemberDefinition '[DllImport(\"powrprof.dll\")] public static extern byte SetSuspendState(byte hibernate, byte force, byte noWakeEvents);'; \
if ([Vanta.Power]::SetSuspendState(0, 0, 0) -eq 0) { exit 1 }";

/// Turns the screen off the way Windows does it (`WM_SYSCOMMAND`,
/// `SC_MONITORPOWER`, 2 = off), through a window of its own. On Modern Standby
/// `SetSuspendState` may hibernate; the screen going off is what starts sleep there.
const MODERN_SCRIPT: &str = "$ErrorActionPreference = 'Stop'; \
Add-Type -AssemblyName System.Windows.Forms; \
$w = New-Object System.Windows.Forms.NativeWindow; \
$w.CreateHandle((New-Object System.Windows.Forms.CreateParams)); \
$m = [System.Windows.Forms.Message]::Create($w.Handle, 0x112, [IntPtr]0xF170, [IntPtr]2); \
$w.DefWndProc([ref]$m); \
$w.DestroyHandle()";

/// Runs a fixed script in System32's PowerShell, without a window, to its end.
pub(super) fn run_hidden(script: &str) -> std::io::Result<ExitStatus> {
    use std::os::windows::process::CommandExt;
    Command::new(powershell())
        .args(["-NoProfile", "-NonInteractive", "-Command", script])
        .creation_flags(CREATE_NO_WINDOW)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
}

/// Puts the PC to sleep now, never into hibernation: a PC without sleep, or
/// Windows refusing, is an error. No window flashes. Blocking; returns once
/// the call was made, which on a PC that really sleeps is after it wakes.
/// Without `unsafe`: fixed text for System32's PowerShell.
pub fn suspend() -> AppResult<()> {
    let failed = |err: AppError| {
        tracing::warn!(error = %err, "could not ask Windows for sleep");
        AppError::Remote("Sistem uyutulamadı".into())
    };
    let script = match parse_sleep(&powercfg(&["/a"]).map_err(failed)?) {
        Some(Sleep::Standby) => STANDBY_SCRIPT,
        Some(Sleep::Modern) => MODERN_SCRIPT,
        None => return Err(AppError::Remote("Sistem uyutulamadı: bu bilgisayarda uyku kapalı".into())),
    };
    let status = run_hidden(script).map_err(|err| failed(err.into()))?;
    if status.success() { Ok(()) } else { Err(AppError::Remote("Windows uyku isteğini reddetti; sistem uyutulamadı".into())) }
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
    fn sleep_is_what_windows_lists_as_available() {
        let desktop = "The following sleep states are available on this system:\r\n    Standby (S3)\r\n    Hibernate\r\n    Fast Startup\r\n\r\n\
            The following sleep states are not available on this system:\r\n    Standby (S1)\r\n\tThe system firmware does not support this standby state.\r\n\r\n\
            \x20   Standby (S0 Low Power Idle)\r\n\tThe system firmware does not support this standby state.\r\n";
        assert_eq!(parse_sleep(desktop), Some(Sleep::Standby));
        let laptop = "\r\nBu sistemde şu uyku durumları kullanılabilir:\r\n    Bekleme (S0 Düşük Güç Boşta) Ağ Bağlı\r\n    Hazırda Beklet\r\n\r\n\
            Bu sistemde şu uyku durumları kullanılamaz:\r\n    Bekleme (S3)\r\n\tSistem üretici yazılımı bu bekleme durumunu desteklemiyor.\r\n";
        assert_eq!(parse_sleep(laptop), Some(Sleep::Modern));
        let hibernate_only = "The following sleep states are available on this system:\r\n    Hibernate\r\n\r\n\
            The following sleep states are not available on this system:\r\n    Standby (S3)\r\n\tThis standby state is disabled by policy.\r\n";
        assert_eq!(parse_sleep(hibernate_only), None, "it would hibernate instead");
        let nothing = "The following sleep states are not available on this system:\r\n    Standby (S3)\r\n\tThe hypervisor does not support this standby state.\r\n";
        assert_eq!(parse_sleep(nothing), None);
        assert_eq!(parse_sleep(""), None);
    }

    /// The commands themselves are never run here: they would put the PC to sleep.
    #[test]
    fn sleeping_asks_for_sleep_and_reports_a_refusal() {
        assert!(STANDBY_SCRIPT.contains("::SetSuspendState(0, 0, 0) -eq 0) { exit 1 }"), "sleep, not hibernate");
        for script in [STANDBY_SCRIPT, MODERN_SCRIPT] {
            assert!(script.starts_with("$ErrorActionPreference = 'Stop'; ") && !script.contains('\n'), "{script}");
        }
    }

    /// The same script around a harmless function of the same shape:
    /// `MulDiv(a, b, c)` is `a * b / c`, and -1 for a division by zero. 256 has
    /// an empty lowest byte below a full one, as Windows' refusal does.
    #[test]
    fn the_answer_to_the_sleep_request_is_read_as_one_byte() -> AppResult<()> {
        let harmless = STANDBY_SCRIPT.replace("powrprof.dll", "kernel32.dll").replace("SetSuspendState", "MulDiv");
        assert!(!harmless.contains("powrprof") && !harmless.contains("Suspend"), "never run: it would put the PC to sleep");
        assert_eq!(run_hidden(&harmless)?.code(), Some(0), "agreed");
        let refused = harmless.replace("(0, 0, 0)", "(16, 16, 1)");
        assert_ne!(refused, harmless);
        assert_eq!(run_hidden(&refused)?.code(), Some(1), "refused");
        Ok(())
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
