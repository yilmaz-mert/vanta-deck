//! Starting a program elevated, through Windows' own UAC prompt — never by
//! elevating Vanta Deck itself.
//!
//! # Interface
//! - [`run_elevated`] (blocking) shows the UAC prompt for `exe` and waits for
//!   the answer. `powershell.exe` (System32 copy, no profile, no window) runs
//!   a fixed script that reads the exe, working folder and arguments from the
//!   `VANTA_EXE` / `VANTA_DIR` / `VANTA_ARGS` environment variables — never
//!   from a command line we build — and reports the new process id.
//! - [`spawn_elevated_waiting`] (blocking until the prompt is answered) is
//!   the same start, but PowerShell stays — hidden and **not** elevated — to
//!   hold the handle Windows gave it and report the program's exit code:
//!   [`ElevatedProcess::wait`] returns as soon as that `exited <code>` line
//!   arrives (never waiting on the pipe's end), then gives PowerShell 5 s to
//!   close before ending it (it is our own, non-elevated child). Nothing of
//!   ours runs elevated.
//! - [`spawn_elevated_engine`] is [`spawn_elevated_waiting`] for the install
//!   engine sidecar (Step 4.6c): `VANTA_PARENT_PID` makes the script append
//!   `--parent-pid <pid> --parent-start-time <FILETIME>`, the start time read
//!   by PowerShell itself (`Get-Process … .StartTime.ToFileTimeUtc()`, the
//!   same value `GetProcessTimes` gives), so the engine stops when Vanta
//!   Deck is gone and a reused pid cannot stand in for it.
//! - [`StartPriority::BelowNormal`] (Step 7.1) makes the waiting script lower
//!   **its own** priority before it asks Windows for the start: a process
//!   started by a below-normal one is below normal too, and so is everything
//!   it starts — also through UAC, where Windows names PowerShell as the
//!   parent (measured). No race: the program never runs at normal priority.
//!   The install engine starts its codecs *above* normal explicitly, which no
//!   inheritance undoes; for it the script also gives up the first processor
//!   core ([`SPARE_A_CORE`]): affinity is inherited whatever the priority, so
//!   Windows always keeps a core for the desktop.
//! - [`run_elevated_script`] (Step 8.1) is for a Windows setting only an
//!   administrator may change: System32's `powershell.exe` runs **one** short
//!   script behind one UAC prompt, hidden, and its exit code comes back.
//!   UAC hands no environment over, so the script travels on the command
//!   line: the caller builds it from fixed text and values that went through
//!   a strict parser (numbers, IP addresses, GUIDs, checked URLs), and
//!   anything that could end the argument early is refused here.
//! - [`run_elevated_script_file`] (Step 8.2b) is the same for a script too long
//!   for a command line: it goes to a file, and the command line carries only
//!   that file's path and SHA-256. The elevated PowerShell reads the file
//!   once, compares the hash of the bytes it holds and runs those bytes, so
//!   changing the file meanwhile only makes it refuse ([`SCRIPT_CHANGED`]).
//! - A declined prompt is [`AppError::ElevationCancelled`]; nothing runs.
//! - [`needs_elevation`] recognises CreateProcess refusing an exe whose
//!   manifest demands admin (Win32 740): the caller's cue to come here.
//!
//! Used by the library (games that need admin), the torrent installer
//! assistant (repack `setup.exe`, and the install engine sidecar) and the
//! network module (DNS servers, the DPI service) and the hardware module (its
//! service and the PawnIO driver), always after an explicit user action.

use std::io::{self, BufRead, BufReader, Read};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdout, Command, Stdio};
use std::time::{Duration, Instant};

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use sha2::{Digest, Sha256};

use super::error::{AppError, AppResult};

/// Win32 `ERROR_ELEVATION_REQUIRED`: CreateProcess refused a
/// `requireAdministrator` manifest.
const ERROR_ELEVATION_REQUIRED: i32 = 740;
/// Win32 `ERROR_CANCELLED`: the user answered "No" on the UAC prompt.
const ERROR_CANCELLED: i32 = 1223;
/// `CREATE_NO_WINDOW`: PowerShell gets no console of its own.
pub const CREATE_NO_WINDOW: u32 = 0x0800_0000;
/// The waiter writes a handful of short lines; anything longer is not ours.
const MAX_LINE_BYTES: u64 = 256;
/// …and never more than a few of them.
const MAX_LINES: usize = 64;
/// How long PowerShell may take to close after reporting the exit code.
const REAP_TIMEOUT: Duration = Duration::from_secs(5);

/// The start both scripts share: asks Windows to start `$env:VANTA_EXE`
/// elevated into `$p`, or exits with the Win32 error of the attempt.
/// Fixed text: every variable part arrives through the environment.
macro_rules! start_elevated {
    () => {
        "$ErrorActionPreference = 'Stop'; \
$s = New-Object System.Diagnostics.ProcessStartInfo; \
$s.FileName = $env:VANTA_EXE; \
$s.WorkingDirectory = $env:VANTA_DIR; \
if ($env:VANTA_ARGS) { $s.Arguments = $env:VANTA_ARGS }; \
if ($env:VANTA_PARENT_PID) { \
$pp = [uint32]$env:VANTA_PARENT_PID; \
$pst = (Get-Process -Id $pp).StartTime.ToFileTimeUtc(); \
$s.Arguments = ($s.Arguments + ' --parent-pid ' + $pp + ' --parent-start-time ' + $pst).Trim() }; \
$s.UseShellExecute = $true; \
$s.Verb = 'runas'; \
if ($env:VANTA_HIDE) { $s.WindowStyle = 'Hidden' }; \
try { $p = [System.Diagnostics.Process]::Start($s) } catch { \
$e = $_.Exception; \
while ($e -and -not ($e -is [System.ComponentModel.Win32Exception])) { $e = $e.InnerException }; \
if ($e) { exit $e.NativeErrorCode }; exit 1 }; "
    };
}

/// Exit code 0 = started (stdout: its pid, when known).
const ELEVATE_SCRIPT: &str = concat!(start_elevated!(), "try { if ($p) { [Console]::Out.Write($p.Id) } } catch { }; exit 0");

/// Exit code 0 = started; stdout `started [pid]`, then — once the program
/// closed — `exited <code>` (missing when Windows gave no handle to wait on).
const ELEVATE_WAIT_SCRIPT: &str = concat!(
    start_elevated!(),
    "$ErrorActionPreference = 'Continue'; \
if (-not $p) { [Console]::Out.WriteLine('started'); exit 0 }; \
$id = 0; try { $id = $p.Id } catch { }; \
[Console]::Out.WriteLine('started ' + $id); [Console]::Out.Flush(); \
try { $p.WaitForExit(); [Console]::Out.WriteLine('exited ' + $p.ExitCode); [Console]::Out.Flush() } catch { }; \
exit 0"
);

/// How a program (and everything it starts) competes with the desktop.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum StartPriority {
    /// Whatever Windows gives it.
    #[default]
    Normal,
    /// Yields to every normal program; near full speed on an idle computer.
    BelowNormal,
}

/// Run by the script on itself before the start, which inherits it. A refusal
/// only costs the comfort: the start goes on.
const LOWER_PRIORITY: &str = "try { [System.Diagnostics.Process]::GetCurrentProcess().PriorityClass = \
[System.Diagnostics.ProcessPriorityClass]::BelowNormal } catch { }; ";

/// Leaves the first core (two logical processors; one when there are only
/// 4–7, none below that) out of the script's affinity, which every process
/// started from it inherits.
const SPARE_A_CORE: &str = "try { $n = [Environment]::ProcessorCount; \
$spare = if ($n -ge 8) { 3 } elseif ($n -ge 4) { 1 } else { 0 }; \
$me = [System.Diagnostics.Process]::GetCurrentProcess(); \
$mask = $me.ProcessorAffinity.ToInt64() -band (-bnot [int64]$spare); \
if ($mask -ne 0) { $me.ProcessorAffinity = [IntPtr]$mask } } catch { }; ";

/// The waiting script for a start at `priority`; `spare_core` also keeps the
/// first core free (below normal only).
fn wait_script(priority: StartPriority, spare_core: bool) -> String {
    let prefix = match priority {
        StartPriority::Normal => String::new(),
        StartPriority::BelowNormal if spare_core => format!("{LOWER_PRIORITY}{SPARE_A_CORE}"),
        StartPriority::BelowNormal => LOWER_PRIORITY.to_owned(),
    };
    format!("{prefix}{ELEVATE_WAIT_SCRIPT}")
}

/// `true` when CreateProcess refused because the exe's manifest demands admin.
pub fn needs_elevation(err: &io::Error) -> bool {
    err.raw_os_error() == Some(ERROR_ELEVATION_REQUIRED)
}

/// Windows PowerShell's system copy, not whatever the PATH finds first.
pub fn powershell() -> PathBuf {
    let system_root = std::env::var_os("SystemRoot").unwrap_or_else(|| "C:\\Windows".into());
    Path::new(&system_root).join(r"System32\WindowsPowerShell\v1.0\powershell.exe")
}

/// PowerShell running `script` for `exe` in `working_dir` with the raw
/// argument string `args`, all handed over through the environment.
fn elevation_command(script: &str, exe: &Path, working_dir: &Path, args: &str) -> Command {
    use std::os::windows::process::CommandExt;
    let mut command = Command::new(powershell());
    command
        .args(["-NoProfile", "-NonInteractive", "-WindowStyle", "Hidden", "-Command", script])
        .env("VANTA_EXE", exe)
        .env("VANTA_DIR", working_dir)
        .env_remove("VANTA_ARGS")
        .env_remove("VANTA_PARENT_PID")
        .env_remove("VANTA_HIDE")
        .creation_flags(CREATE_NO_WINDOW)
        .stdin(Stdio::null())
        .stderr(Stdio::null());
    let args = args.trim();
    if !args.is_empty() {
        command.env("VANTA_ARGS", args);
    }
    command
}

fn powershell_failed(err: &io::Error) -> AppError {
    tracing::warn!(error = %err, "could not run PowerShell for the UAC prompt");
    AppError::Remote("Windows PowerShell çalıştırılamadı; yönetici olarak başlatılamadı".into())
}

/// Shows the UAC prompt for `exe` (in `working_dir`, with the raw argument
/// string `args`) and waits for the answer. `Ok(pid)` once it started; the
/// pid is `None` when PowerShell could not report it.
pub fn run_elevated(exe: &Path, working_dir: &Path, args: &str) -> AppResult<Option<u32>> {
    let output = elevation_command(ELEVATE_SCRIPT, exe, working_dir, args).output().map_err(|e| powershell_failed(&e))?;
    elevated_outcome(output.status.code(), &String::from_utf8_lossy(&output.stdout))
}

/// A program started elevated whose end can be awaited.
pub struct ElevatedProcess {
    /// The (non-elevated) PowerShell holding the program's handle.
    waiter: Child,
    lines: BufReader<ChildStdout>,
    pid: Option<u32>,
}

impl ElevatedProcess {
    /// The elevated program's process id, when Windows reported one.
    pub fn pid(&self) -> Option<u32> {
        self.pid
    }

    /// Blocks until the program closed. Its exit code, or `None` when it
    /// could not be read (no handle from Windows, or the waiter died).
    /// Returns on the `exited` line itself, not on the pipe's end: a pipe
    /// held open elsewhere cannot keep the result back.
    pub fn wait(mut self) -> Option<i32> {
        let code = read_until_exited(&mut self.lines);
        match code {
            Some(code) => tracing::debug!(code, pid = ?self.pid, "elevated program exited"),
            None => tracing::debug!(pid = ?self.pid, "elevation waiter closed without an exit code"),
        }
        reap(&mut self.waiter);
        code
    }
}

/// Reads the waiter's lines until `exited <code>`; `None` at the end of the
/// stream, on a read error or after [`MAX_LINES`] lines without it. Lines
/// are read [`MAX_LINE_BYTES`] at most.
fn read_until_exited(lines: &mut impl BufRead) -> Option<i32> {
    let mut line = String::new();
    for _ in 0..MAX_LINES {
        line.clear();
        match lines.by_ref().take(MAX_LINE_BYTES).read_line(&mut line) {
            Ok(0) | Err(_) => return None,
            Ok(_) => {
                if let Some(code) = parse_exited(&line) {
                    return Some(code);
                }
            }
        }
    }
    None
}

/// Lets the (non-elevated) waiter close on its own for up to
/// [`REAP_TIMEOUT`], then ends it: it is our own child, never the program.
fn reap(waiter: &mut Child) {
    let deadline = Instant::now() + REAP_TIMEOUT;
    loop {
        match waiter.try_wait() {
            Ok(Some(status)) => {
                tracing::debug!(code = ?status.code(), "elevation waiter closed");
                return;
            }
            Ok(None) if Instant::now() < deadline => std::thread::sleep(Duration::from_millis(100)),
            Ok(None) => break,
            Err(err) => {
                tracing::debug!(error = %err, "could not check the elevation waiter");
                break;
            }
        }
    }
    tracing::warn!("the elevation waiter did not close; ending it");
    if let Err(err) = waiter.kill() {
        tracing::debug!(error = %err, "could not end the elevation waiter");
    }
    if let Err(err) = waiter.wait() {
        tracing::debug!(error = %err, "could not reap the elevation waiter");
    }
}

/// Shows the UAC prompt for `exe` like [`run_elevated`], then keeps a hidden,
/// non-elevated PowerShell waiting on it. Returns once the program started.
pub fn spawn_elevated_waiting(exe: &Path, working_dir: &Path, args: &str, priority: StartPriority) -> AppResult<ElevatedProcess> {
    wait_for_start(elevation_command(&wait_script(priority, false), exe, working_dir, args))
}

/// [`spawn_elevated_waiting`] for the install engine: the script appends
/// `--parent-pid <parent_pid> --parent-start-time <its FILETIME>` to `args`.
/// Below normal it also leaves a core free (see the module docs).
pub fn spawn_elevated_engine(
    exe: &Path,
    working_dir: &Path,
    args: &str,
    parent_pid: u32,
    priority: StartPriority,
) -> AppResult<ElevatedProcess> {
    let mut command = elevation_command(&wait_script(priority, true), exe, working_dir, args);
    command.env("VANTA_PARENT_PID", parent_pid.to_string());
    wait_for_start(command)
}

/// The arguments that make PowerShell run `script`, which must not be able to
/// leave its quotes: printable ASCII, no `"`, no backslash before the end.
fn script_args(script: &str) -> AppResult<String> {
    let plain = script.bytes().all(|b| (b' '..=b'~').contains(&b) && b != b'"');
    if !plain || script.is_empty() || script.ends_with('\\') {
        tracing::error!("refused to run an elevated script with unsafe characters");
        return Err(AppError::InvalidInput("Yönetici betiği güvenli değil; çalıştırılmadı".into()));
    }
    Ok(format!("-NoProfile -NonInteractive -WindowStyle Hidden -Command \"{script}\""))
}

/// Runs `script` in an elevated, hidden Windows PowerShell after one UAC
/// prompt and waits for its exit code. See the module docs for what may be in
/// a script. Blocking.
pub fn run_elevated_script(script: &str) -> AppResult<i32> {
    let args = script_args(script)?;
    let exe = powershell();
    let dir = exe.parent().unwrap_or(Path::new("C:\\")).to_path_buf();
    let mut command = elevation_command(&wait_script(StartPriority::Normal, false), &exe, &dir, &args);
    command.env("VANTA_HIDE", "1");
    wait_for_start(command)?
        .wait()
        .ok_or_else(|| AppError::Remote("Yönetici işleminin sonucu okunamadı".into()))
}

/// The elevated script file could not be read.
const SCRIPT_UNREADABLE: i32 = 190;
/// The elevated script file was not the one its SHA-256 was taken from.
const SCRIPT_CHANGED: i32 = 191;

/// Runs the bytes of the file at `path` if they have the SHA-256 of `script`.
/// `exit` in the script is PowerShell's exit code.
fn script_file_loader(script: &str, path: &Path) -> AppResult<String> {
    let path = path.to_str().ok_or_else(|| AppError::InvalidInput("Klasör adı okunamadı".into()))?;
    let sha256: String = Sha256::digest(script.as_bytes()).iter().map(|b| format!("{b:02X}")).collect();
    Ok(format!(
        "$ErrorActionPreference='Stop';$u=[Text.Encoding]::UTF8;\
         try{{$b=[IO.File]::ReadAllBytes($u.GetString([Convert]::FromBase64String('{}')))}}catch{{exit {SCRIPT_UNREADABLE}}};\
         $h=[BitConverter]::ToString([Security.Cryptography.SHA256]::Create().ComputeHash($b)).Replace('-','');\
         if($h -ne '{sha256}'){{exit {SCRIPT_CHANGED}}};\
         & ([ScriptBlock]::Create($u.GetString($b)));exit 0",
        STANDARD.encode(path)
    ))
}

/// [`run_elevated_script`] for a long script: written to the new file `path`
/// (the caller removes it), which is checked before anything in it runs.
/// Blocking.
pub fn run_elevated_script_file(script: &str, path: &Path) -> AppResult<i32> {
    let loader = script_file_loader(script, path)?;
    io::Write::write_all(&mut std::fs::OpenOptions::new().write(true).create_new(true).open(path)?, script.as_bytes())?;
    match run_elevated_script(&loader)? {
        code @ (SCRIPT_UNREADABLE | SCRIPT_CHANGED) => {
            tracing::warn!(code, "the elevated script file was not usable; nothing ran");
            Err(AppError::Integrity("Yönetici betiği doğrulanamadı; hiçbir şey değiştirilmedi".into()))
        }
        code => Ok(code),
    }
}

/// Runs the waiting script and reads up to its `started` line.
fn wait_for_start(mut command: Command) -> AppResult<ElevatedProcess> {
    let mut waiter = command.stdout(Stdio::piped()).spawn().map_err(|e| powershell_failed(&e))?;
    let Some(stdout) = waiter.stdout.take() else {
        return Err(AppError::Remote("Yönetici başlatıcısı beklenmedik biçimde kapandı".into()));
    };
    let mut lines = BufReader::new(stdout);
    let mut line = String::new();
    for _ in 0..MAX_LINES {
        line.clear();
        match lines.by_ref().take(MAX_LINE_BYTES).read_line(&mut line) {
            Ok(0) | Err(_) => break,
            Ok(_) => {
                if let Some(pid) = parse_started(&line) {
                    tracing::debug!(?pid, "elevated program started");
                    return Ok(ElevatedProcess { waiter, lines, pid });
                }
            }
        }
    }
    // The script ended without starting anything: its exit code says why.
    let status = waiter.wait()?;
    tracing::debug!(code = ?status.code(), "elevation script ended before starting anything");
    match elevated_outcome(status.code(), "") {
        Ok(_) => Err(AppError::Remote("Yönetici başlatıcısı beklenmedik biçimde kapandı".into())),
        Err(err) => Err(err),
    }
}

/// `started [pid]` → `Some(pid)` (`None` inside when unknown or 0).
fn parse_started(line: &str) -> Option<Option<u32>> {
    let rest = line.trim().strip_prefix("started")?;
    if !rest.is_empty() && !rest.starts_with(' ') {
        return None;
    }
    Some(rest.trim().parse::<u32>().ok().filter(|pid| *pid != 0))
}

/// `exited <code>` → the code (negative for NTSTATUS-style codes).
fn parse_exited(line: &str) -> Option<i32> {
    line.trim().strip_prefix("exited ")?.trim().parse::<i32>().ok()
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
    fn the_elevation_scripts_take_nothing_from_a_command_line() {
        // Paths and arguments only ever arrive through the environment.
        for script in [ELEVATE_SCRIPT, ELEVATE_WAIT_SCRIPT] {
            assert!(script.contains("$env:VANTA_EXE") && script.contains("$env:VANTA_DIR"));
            assert!(script.contains("$env:VANTA_ARGS"));
            assert!(script.contains("$s.Verb = 'runas'"));
            assert!(!script.contains("$args"));
            // The engine's parent check: pid from the environment, start time read by PowerShell.
            assert!(script.contains("$env:VANTA_PARENT_PID") && script.contains(".StartTime.ToFileTimeUtc()"));
            assert!(script.contains("' --parent-pid '") && script.contains("' --parent-start-time '"));
        }
        assert!(ELEVATE_WAIT_SCRIPT.contains("WaitForExit()") && ELEVATE_WAIT_SCRIPT.contains("'exited '"));
        assert!(!ELEVATE_SCRIPT.contains("WaitForExit"), "a game start does not keep PowerShell around");
        assert!(powershell().ends_with(r"WindowsPowerShell\v1.0\powershell.exe"));
    }

    #[test]
    fn an_elevated_script_cannot_leave_its_quotes() -> AppResult<()> {
        assert_eq!(script_args("exit 0")?, "-NoProfile -NonInteractive -WindowStyle Hidden -Command \"exit 0\"");
        for bad in ["", "exit 0\" & calc \"", "exit 0\n", "a\r\nb", "x\0", "x\t", "'İ'", "\u{2018}x\u{2019}", "$PSHOME\\"] {
            assert!(matches!(script_args(bad), Err(AppError::InvalidInput(_))), "{bad:?}");
        }
        Ok(())
    }

    /// The loader itself, in an ordinary PowerShell: no UAC prompt here.
    #[test]
    fn a_script_file_runs_only_as_the_bytes_that_were_hashed() -> AppResult<()> {
        let dir = crate::core::test_support::scratch("script ğ file")?;
        let path = dir.join("setup.ps1");
        let script = "function Leave($code) { exit $code }\n# \"quotes\" and `backticks` are fine here\nif ('İ'.Length -eq 1) { Leave 37 }\n";
        let loader = script_file_loader(script, &path)?;
        script_args(&loader)?;
        let run = || -> AppResult<Option<i32>> { Ok(Command::new(powershell()).args(["-NoProfile", "-NonInteractive", "-Command", &loader]).output()?.status.code()) };
        assert_eq!(run()?, Some(SCRIPT_UNREADABLE), "not there yet");
        std::fs::write(&path, script)?;
        assert_eq!(run()?, Some(37));
        std::fs::write(&path, script.replace("37", "38"))?;
        assert_eq!(run()?, Some(SCRIPT_CHANGED));
        std::fs::remove_dir_all(dir)?;
        Ok(())
    }

    #[test]
    fn a_balanced_start_lowers_the_script_before_it_starts_anything() {
        const BELOW: &str = "[System.Diagnostics.Process]::GetCurrentProcess().PriorityClass = [System.Diagnostics.ProcessPriorityClass]::BelowNormal";
        for spare_core in [false, true] {
            let balanced = wait_script(StartPriority::BelowNormal, spare_core);
            assert!(balanced.contains(BELOW), "{balanced}");
            let start = balanced.find("[System.Diagnostics.Process]::Start($s)");
            assert!(balanced.find("BelowNormal") < start, "inherited, so it must come first");
            assert!(balanced.find("ProcessorAffinity") < start);
            assert_eq!(balanced.contains("ProcessorAffinity"), spare_core, "only the engine gives up a core");
            assert!(balanced.ends_with(ELEVATE_WAIT_SCRIPT), "the rest is the same script");

            let full = wait_script(StartPriority::Normal, spare_core);
            assert_eq!(full, ELEVATE_WAIT_SCRIPT, "full power starts exactly as before");
            assert!(!full.contains("PriorityClass") && !full.contains("ProcessorAffinity"));
        }
        assert!(!ELEVATE_SCRIPT.contains("PriorityClass"), "games always start at normal priority");
    }

    /// The real UAC path (a prompt may appear): `cargo test -- --ignored uac`.
    /// A `cmd` started below normal reports what its own child got.
    #[test]
    #[ignore = "starts a program through the real UAC path"]
    fn uac_start_inherits_the_lowered_priority_and_the_spared_core() -> AppResult<()> {
        let dir = crate::core::test_support::scratch("uac-priority")?;
        let report = |script: String| -> AppResult<String> {
            let out = dir.join("report.txt");
            let probe = format!(
                "$p = [Diagnostics.Process]::GetCurrentProcess(); [IO.File]::WriteAllText('{}', '' + $p.PriorityClass + ' ' + ($p.ProcessorAffinity.ToInt64() -band 1))",
                out.display()
            );
            let args = format!("/c powershell -NoProfile -Command \"{probe}\"");
            let started = wait_for_start(elevation_command(&script, Path::new(r"C:\Windows\System32\cmd.exe"), &dir, &args))?;
            assert_eq!(started.wait(), Some(0));
            Ok(std::fs::read_to_string(out)?)
        };
        assert_eq!(report(wait_script(StartPriority::BelowNormal, true))?, "BelowNormal 0");
        assert_eq!(report(wait_script(StartPriority::BelowNormal, false))?, "BelowNormal 1");
        assert_eq!(report(wait_script(StartPriority::Normal, true))?, "Normal 1");
        std::fs::remove_dir_all(dir)?;
        Ok(())
    }

    #[test]
    fn the_waiter_reports_start_and_exit_lines() {
        assert_eq!(parse_started("started 4242\r\n"), Some(Some(4242)));
        assert_eq!(parse_started("started 0"), Some(None), "no pid");
        assert_eq!(parse_started("started\n"), Some(None), "no handle");
        assert_eq!(parse_started("startedx 1"), None);
        assert_eq!(parse_started("exited 0"), None);
        assert_eq!(parse_exited("exited 0\r\n"), Some(0));
        assert_eq!(parse_exited("exited 5"), Some(5));
        assert_eq!(parse_exited("exited -1073741510"), Some(-1_073_741_510), "NTSTATUS as a signed code");
        assert_eq!(parse_exited("exited "), None);
        assert_eq!(parse_exited("exited x"), None);
        assert_eq!(parse_exited("started 5"), None);
    }

    #[test]
    fn the_exit_code_is_taken_from_its_line_not_the_end_of_the_pipe() {
        // Whatever follows the `exited` line is never read: a pipe someone
        // else keeps open cannot hold the result back.
        let text = "started 4242\r\nexited 2\r\nnever read";
        let mut reader = io::Cursor::new(text.as_bytes());
        assert_eq!(read_until_exited(&mut reader), Some(2));
        assert_eq!(reader.position(), "started 4242\r\nexited 2\r\n".len() as u64);

        assert_eq!(read_until_exited(&mut io::Cursor::new("started 1\nexited -1073741510\n")), Some(-1_073_741_510));
        assert_eq!(read_until_exited(&mut io::Cursor::new("started 1\n")), None, "the waiter died");
        assert_eq!(read_until_exited(&mut io::Cursor::new("")), None);
    }

    #[test]
    fn junk_from_the_waiter_is_bounded() {
        // An endless line is read in short pieces; none of them is an exit.
        let long = format!("{}exited 3\n", "x".repeat(10_000));
        assert_eq!(read_until_exited(&mut io::Cursor::new(long)), None);
        // Too many lines without an exit code end the reading.
        let many = "noise\n".repeat(MAX_LINES + 1) + "exited 0\n";
        assert_eq!(read_until_exited(&mut io::Cursor::new(many)), None);
        let few = "noise\n".repeat(MAX_LINES - 1) + "exited 0\n";
        assert_eq!(read_until_exited(&mut io::Cursor::new(few)), Some(0));
    }

    #[test]
    fn only_error_740_asks_for_elevation() {
        assert!(needs_elevation(&io::Error::from_raw_os_error(740)));
        assert!(!needs_elevation(&io::Error::from_raw_os_error(5)));
        assert!(!needs_elevation(&io::Error::other("x")));
    }
}
