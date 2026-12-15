//! Starts games and opens their folders.
//!
//! # Interface
//! - [`launch`] starts a game as the current, standard user. Only when its
//!   exe demands admin rights (Win32 error 740) or the user chose
//!   "Yönetici olarak başlat" is it handed to Windows' own UAC prompt:
//!   `powershell.exe` (System32 copy, no profile, no window) runs a fixed
//!   script that reads the exe, folder and arguments from `VANTA_*`
//!   environment variables — never from a command line we build — and
//!   reports the new process id. Vanta Deck itself never runs elevated.
//! - A declined UAC prompt is [`AppError::ElevationCancelled`]; nothing runs.

use std::io;
use std::path::Path;
use std::process::{Command, Stdio};

use crate::core::error::{AppError, AppResult};

/// Win32 `ERROR_ELEVATION_REQUIRED`: CreateProcess refused a
/// `requireAdministrator` manifest.
const ERROR_ELEVATION_REQUIRED: i32 = 740;
/// Win32 `ERROR_CANCELLED`: the user answered "No" on the UAC prompt.
const ERROR_CANCELLED: i32 = 1223;
/// `CREATE_NO_WINDOW`: PowerShell gets no console of its own.
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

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

/// Splits a launch-argument string the way a Windows command line reads:
/// whitespace separates, double quotes group, `""` inside quotes is a literal
/// quote. Unbalanced quotes run to the end of the string.
pub fn split_args(input: &str) -> Vec<String> {
    let mut args = Vec::new();
    let mut current = String::new();
    let mut in_quotes = false;
    let mut has_token = false;
    let mut chars = input.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '"' if in_quotes && chars.peek() == Some(&'"') => {
                chars.next();
                current.push('"');
            }
            '"' => {
                in_quotes = !in_quotes;
                has_token = true;
            }
            c if c.is_whitespace() && !in_quotes => {
                if has_token {
                    args.push(std::mem::take(&mut current));
                    has_token = false;
                }
            }
            c => {
                current.push(c);
                has_token = true;
            }
        }
    }
    if has_token {
        args.push(current);
    }
    args
}

/// What to start.
pub struct Target<'a> {
    pub exe: &'a Path,
    /// Used when it is a folder; otherwise the exe's own folder.
    pub working_dir: &'a Path,
    /// The user's launch arguments, as typed (see [`split_args`]).
    pub args: &'a str,
}

/// How a game was started.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Started {
    /// Our own (detached) child process.
    Direct { pid: u32 },
    /// Started elevated by Windows after the user consented; `pid` when
    /// PowerShell could report it.
    Elevated { pid: Option<u32> },
}

/// Starts the game; closing Vanta Deck never closes it. Elevates through
/// the UAC prompt when `run_as_admin` is set or the exe demands it.
pub fn launch(target: &Target<'_>, run_as_admin: bool) -> AppResult<Started> {
    launch_with(target, run_as_admin, spawn_direct, spawn_elevated)
}

/// [`launch`] over the two ways to start a process (tests pass fakes).
fn launch_with(
    target: &Target<'_>,
    run_as_admin: bool,
    direct: impl FnOnce(&Target<'_>) -> io::Result<u32>,
    elevated: impl FnOnce(&Target<'_>) -> AppResult<Option<u32>>,
) -> AppResult<Started> {
    if !target.exe.is_file() {
        return Err(AppError::NotFound("Çalıştırılabilir dosya".into()));
    }
    if run_as_admin {
        return elevated(target).map(|pid| Started::Elevated { pid });
    }
    match direct(target) {
        Ok(pid) => Ok(Started::Direct { pid }),
        Err(err) if needs_elevation(&err) => {
            tracing::info!("the exe demands admin rights; asking Windows (UAC)");
            elevated(target).map(|pid| Started::Elevated { pid })
        }
        Err(err) => Err(AppError::Io(err)),
    }
}

/// `true` when CreateProcess refused because the exe's manifest demands admin.
fn needs_elevation(err: &io::Error) -> bool {
    err.raw_os_error() == Some(ERROR_ELEVATION_REQUIRED)
}

fn working_dir<'a>(target: &Target<'a>) -> &'a Path {
    if target.working_dir.is_dir() {
        target.working_dir
    } else {
        target.exe.parent().unwrap_or(target.working_dir)
    }
}

fn spawn_direct(target: &Target<'_>) -> io::Result<u32> {
    let child = Command::new(target.exe)
        .args(split_args(target.args))
        .current_dir(working_dir(target))
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()?;
    Ok(child.id())
}

/// Windows PowerShell's system copy, not whatever the PATH finds first.
fn powershell() -> std::path::PathBuf {
    let system_root = std::env::var_os("SystemRoot").unwrap_or_else(|| "C:\\Windows".into());
    Path::new(&system_root).join(r"System32\WindowsPowerShell\v1.0\powershell.exe")
}

/// Shows the UAC prompt and waits for the answer (blocking).
fn spawn_elevated(target: &Target<'_>) -> AppResult<Option<u32>> {
    use std::os::windows::process::CommandExt;
    let mut command = Command::new(powershell());
    command
        .args(["-NoProfile", "-NonInteractive", "-WindowStyle", "Hidden", "-Command", ELEVATE_SCRIPT])
        .env("VANTA_EXE", target.exe)
        .env("VANTA_DIR", working_dir(target))
        .env_remove("VANTA_ARGS")
        .creation_flags(CREATE_NO_WINDOW)
        .stdin(Stdio::null())
        .stderr(Stdio::null());
    let args = target.args.trim();
    if !args.is_empty() {
        command.env("VANTA_ARGS", args);
    }
    let output = command.output().map_err(|err| {
        tracing::warn!(error = %err, "could not run PowerShell for the UAC prompt");
        AppError::Remote("Windows PowerShell çalıştırılamadı; oyun yönetici olarak başlatılamadı".into())
    })?;
    elevated_outcome(output.status.code(), &String::from_utf8_lossy(&output.stdout))
}

/// Reads the elevation script's answer: exit code and stdout.
fn elevated_outcome(code: Option<i32>, stdout: &str) -> AppResult<Option<u32>> {
    match code {
        Some(0) => Ok(stdout.trim().parse::<u32>().ok().filter(|pid| *pid != 0)),
        Some(ERROR_CANCELLED) => Err(AppError::ElevationCancelled),
        Some(code) => {
            tracing::warn!(code, "elevated launch failed");
            Err(AppError::Remote(format!("Oyun yönetici olarak başlatılamadı (Windows hata kodu {code})")))
        }
        None => Err(AppError::Remote("Yönetici başlatıcısı beklenmedik biçimde kapandı".into())),
    }
}

/// Opens `dir` in File Explorer.
pub fn open_folder(dir: &Path) -> AppResult<()> {
    if !dir.is_dir() {
        return Err(AppError::NotFound("Oyun klasörü".into()));
    }
    // Explorer exits with 1 even on success, so the status is not awaited.
    Command::new("explorer.exe").arg(dir).spawn()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splits_on_whitespace() {
        assert_eq!(split_args("  -windowed   -dx12 "), ["-windowed", "-dx12"]);
        assert!(split_args("   ").is_empty());
    }

    #[test]
    fn quotes_group_and_can_be_empty() {
        assert_eq!(split_args(r#"-config "C:\My Games\cfg.ini" """#), ["-config", r"C:\My Games\cfg.ini", ""]);
        assert_eq!(split_args(r#"--name="Player One""#), ["--name=Player One"]);
    }

    #[test]
    fn doubled_quotes_inside_quotes_are_literal() {
        assert_eq!(split_args(r#""say ""hi"" now""#), [r#"say "hi" now"#]);
    }

    #[test]
    fn unbalanced_quote_runs_to_the_end() {
        assert_eq!(split_args(r#"-a "b c"#), ["-a", "b c"]);
    }

    #[test]
    fn launching_a_missing_exe_is_not_found() {
        let missing = std::env::temp_dir().join("vanta-definitely-missing.exe");
        let dir = std::env::temp_dir();
        let target = Target { exe: &missing, working_dir: &dir, args: "" };
        assert!(matches!(launch(&target, false), Err(AppError::NotFound(_))));
    }

    /// Runs [`launch_with`] on an exe that exists (this test binary) and
    /// records which way it tried to start it.
    fn run(
        run_as_admin: bool,
        direct: io::Result<u32>,
        elevated: AppResult<Option<u32>>,
    ) -> Result<(AppResult<Started>, Vec<&'static str>), io::Error> {
        let exe = std::env::current_exe()?;
        let dir = std::env::temp_dir();
        let target = Target { exe: &exe, working_dir: &dir, args: "-windowed" };
        let calls = std::cell::RefCell::new(Vec::new());
        let result = launch_with(
            &target,
            run_as_admin,
            |_| {
                calls.borrow_mut().push("direct");
                direct
            },
            |t| {
                assert_eq!(t.args, "-windowed", "the elevated start gets the same arguments");
                calls.borrow_mut().push("elevated");
                elevated
            },
        );
        Ok((result, calls.into_inner()))
    }

    #[test]
    fn error_740_falls_back_to_the_uac_prompt() -> Result<(), io::Error> {
        let (result, calls) = run(false, Err(io::Error::from_raw_os_error(740)), Ok(Some(4242)))?;
        assert_eq!(result.ok(), Some(Started::Elevated { pid: Some(4242) }));
        assert_eq!(calls, ["direct", "elevated"]);
        Ok(())
    }

    #[test]
    fn a_normal_start_never_touches_uac() -> Result<(), io::Error> {
        let (result, calls) = run(false, Ok(7), Ok(None))?;
        assert_eq!(result.ok(), Some(Started::Direct { pid: 7 }));
        assert_eq!(calls, ["direct"]);
        Ok(())
    }

    #[test]
    fn other_spawn_errors_do_not_elevate() -> Result<(), io::Error> {
        let (result, calls) = run(false, Err(io::Error::from_raw_os_error(5)), Ok(None))?;
        assert!(matches!(result, Err(AppError::Io(_))));
        assert_eq!(calls, ["direct"]);
        Ok(())
    }

    #[test]
    fn run_as_admin_goes_straight_to_uac() -> Result<(), io::Error> {
        let (result, calls) = run(true, Ok(7), Ok(None))?;
        assert_eq!(result.ok(), Some(Started::Elevated { pid: None }));
        assert_eq!(calls, ["elevated"]);
        Ok(())
    }

    #[test]
    fn a_declined_prompt_is_reported_not_retried() -> Result<(), io::Error> {
        let (result, calls) = run(false, Err(io::Error::from_raw_os_error(740)), Err(AppError::ElevationCancelled))?;
        assert!(matches!(result, Err(AppError::ElevationCancelled)));
        assert_eq!(calls, ["direct", "elevated"]);
        Ok(())
    }

    #[test]
    fn the_elevation_script_answer_is_read_safely() {
        assert_eq!(elevated_outcome(Some(0), "4242").ok(), Some(Some(4242)));
        assert_eq!(elevated_outcome(Some(0), "").ok(), Some(None), "started, pid unknown");
        assert_eq!(elevated_outcome(Some(0), "0").ok(), Some(None));
        assert!(matches!(elevated_outcome(Some(1223), ""), Err(AppError::ElevationCancelled)));
        assert!(matches!(elevated_outcome(Some(2), ""), Err(AppError::Remote(m)) if m.contains("2")));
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
}
