//! Starting a program elevated, through Windows' own UAC prompt — never by
//! elevating Vanta Deck itself.
//!
//! # Interface
//! - [`run_elevated`] (blocking) shows the UAC prompt for `exe` and waits for
//!   the answer. `powershell.exe` (System32 copy, no profile, no window) runs
//!   a fixed script that reads the exe, working folder and arguments from the
//!   `VANTA_EXE` / `VANTA_DIR` / `VANTA_ARGS` environment variables — never
//!   from a command line we build — and reports the new process id.
//! - A declined prompt is [`AppError::ElevationCancelled`]; nothing runs.
//! - [`needs_elevation`] recognises CreateProcess refusing an exe whose
//!   manifest demands admin (Win32 740): the caller's cue to come here.
//!
//! Used by the library (games that need admin) and the torrent installer
//! assistant (repack `setup.exe`), always after an explicit user action.

use std::io;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use super::error::{AppError, AppResult};

/// Win32 `ERROR_ELEVATION_REQUIRED`: CreateProcess refused a
/// `requireAdministrator` manifest.
const ERROR_ELEVATION_REQUIRED: i32 = 740;
/// Win32 `ERROR_CANCELLED`: the user answered "No" on the UAC prompt.
const ERROR_CANCELLED: i32 = 1223;
/// `CREATE_NO_WINDOW`: PowerShell gets no console of its own.
pub const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// Asks Windows to start `$env:VANTA_EXE` elevated. Exit code 0 = started
/// (stdout: its pid, when known); otherwise the Win32 error of the attempt.
/// Fixed text: every variable part arrives through the environment.
const ELEVATE_SCRIPT: &str = "$ErrorActionPreference = 'Stop'; \
$s = New-Object System.Diagnostics.ProcessStartInfo; \
$s.FileName = $env:VANTA_EXE; \
$s.WorkingDirectory = $env:VANTA_DIR; \
if ($env:VANTA_ARGS) { $s.Arguments = $env:VANTA_ARGS }; \
$s.UseShellExecute = $true; \
$s.Verb = 'runas'; \
try { $p = [System.Diagnostics.Process]::Start($s) } catch { \
$e = $_.Exception; \
while ($e -and -not ($e -is [System.ComponentModel.Win32Exception])) { $e = $e.InnerException }; \
if ($e) { exit $e.NativeErrorCode }; exit 1 }; \
try { if ($p) { [Console]::Out.Write($p.Id) } } catch { }; \
exit 0";

/// `true` when CreateProcess refused because the exe's manifest demands admin.
pub fn needs_elevation(err: &io::Error) -> bool {
    err.raw_os_error() == Some(ERROR_ELEVATION_REQUIRED)
}

/// Windows PowerShell's system copy, not whatever the PATH finds first.
fn powershell() -> PathBuf {
    let system_root = std::env::var_os("SystemRoot").unwrap_or_else(|| "C:\\Windows".into());
    Path::new(&system_root).join(r"System32\WindowsPowerShell\v1.0\powershell.exe")
}

/// Shows the UAC prompt for `exe` (in `working_dir`, with the raw argument
/// string `args`) and waits for the answer. `Ok(pid)` once it started; the
/// pid is `None` when PowerShell could not report it.
pub fn run_elevated(exe: &Path, working_dir: &Path, args: &str) -> AppResult<Option<u32>> {
    use std::os::windows::process::CommandExt;
    let mut command = Command::new(powershell());
    command
        .args(["-NoProfile", "-NonInteractive", "-WindowStyle", "Hidden", "-Command", ELEVATE_SCRIPT])
        .env("VANTA_EXE", exe)
        .env("VANTA_DIR", working_dir)
        .env_remove("VANTA_ARGS")
        .creation_flags(CREATE_NO_WINDOW)
        .stdin(Stdio::null())
        .stderr(Stdio::null());
    let args = args.trim();
    if !args.is_empty() {
        command.env("VANTA_ARGS", args);
    }
    let output = command.output().map_err(|err| {
        tracing::warn!(error = %err, "could not run PowerShell for the UAC prompt");
        AppError::Remote("Windows PowerShell çalıştırılamadı; yönetici olarak başlatılamadı".into())
    })?;
    elevated_outcome(output.status.code(), &String::from_utf8_lossy(&output.stdout))
}

/// Reads the elevation script's answer: exit code and stdout.
fn elevated_outcome(code: Option<i32>, stdout: &str) -> AppResult<Option<u32>> {
    match code {
        Some(0) => Ok(stdout.trim().parse::<u32>().ok().filter(|pid| *pid != 0)),
        Some(ERROR_CANCELLED) => Err(AppError::ElevationCancelled),
        Some(code) => {
            tracing::warn!(code, "elevated start failed");
            Err(AppError::Remote(format!("Yönetici olarak başlatılamadı (Windows hata kodu {code})")))
        }
        None => Err(AppError::Remote("Yönetici başlatıcısı beklenmedik biçimde kapandı".into())),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_elevation_script_answer_is_read_safely() {
        assert_eq!(elevated_outcome(Some(0), "4242").ok(), Some(Some(4242)));
        assert_eq!(elevated_outcome(Some(0), "").ok(), Some(None), "started, pid unknown");
        assert_eq!(elevated_outcome(Some(0), "0").ok(), Some(None));
        assert!(matches!(elevated_outcome(Some(1223), ""), Err(AppError::ElevationCancelled)));
        assert!(matches!(elevated_outcome(Some(2), ""), Err(AppError::Remote(m)) if m.contains('2')));
        assert!(matches!(elevated_outcome(None, ""), Err(AppError::Remote(_))));
    }

    #[test]
    fn the_elevation_script_takes_nothing_from_a_command_line() {
        // Paths and arguments only ever arrive through the environment.
        assert!(ELEVATE_SCRIPT.contains("$env:VANTA_EXE") && ELEVATE_SCRIPT.contains("$env:VANTA_DIR"));
        assert!(ELEVATE_SCRIPT.contains("$env:VANTA_ARGS"));
        assert!(!ELEVATE_SCRIPT.contains("$args"));
        assert!(powershell().ends_with(r"WindowsPowerShell\v1.0\powershell.exe"));
    }

    #[test]
    fn only_error_740_asks_for_elevation() {
        assert!(needs_elevation(&io::Error::from_raw_os_error(740)));
        assert!(!needs_elevation(&io::Error::from_raw_os_error(5)));
        assert!(!needs_elevation(&io::Error::other("x")));
    }
}
