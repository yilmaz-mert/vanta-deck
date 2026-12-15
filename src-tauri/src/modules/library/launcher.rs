//! Starts games and opens their folders.
//!
//! # Interface
//! - [`launch`] starts a game as the current, standard user. Only when its
//!   exe demands admin rights (Win32 error 740) or the user chose
//!   "Yönetici olarak başlat" is it handed to Windows' own UAC prompt
//!   through [`crate::core::elevate`]. Vanta Deck itself never runs elevated.
//! - [`parse_launch_args`] turns the user's launch arguments into the list
//!   both ways of starting receive: no shell ever sees them.
//! - A declined UAC prompt is [`AppError::ElevationCancelled`]; nothing runs.

use std::io;
use std::path::Path;
use std::process::{Command, Stdio};

use crate::core::elevate::{self, needs_elevation};
use crate::core::error::{AppError, AppResult, ErrorCode};

/// Longest launch-argument text that is stored.
pub const MAX_LAUNCH_ARGS_CHARS: usize = 2_000;

fn refused(message: &str, code: ErrorCode) -> AppError {
    AppError::InvalidCoded { message: message.to_owned(), code }
}

/// Splits launch arguments as typed: whitespace separates, double quotes
/// group (`""` inside quotes is a literal quote). Refuses control characters
/// (`\0`, `\r`, `\n`…; a tab only separates) and a quote that never closes.
pub fn parse_launch_args(raw: &str) -> AppResult<Vec<String>> {
    if raw.chars().count() > MAX_LAUNCH_ARGS_CHARS {
        let code = ErrorCode::with("launchArgs.tooLong", "max", MAX_LAUNCH_ARGS_CHARS as u64);
        return Err(refused("Başlatma argümanları çok uzun", code));
    }
    if raw.chars().any(|c| c.is_control() && c != '\t') {
        return Err(refused("Başlatma argümanları satır sonu ya da denetim karakteri içeremez", ErrorCode::new("launchArgs.control")));
    }
    let mut args = Vec::new();
    let mut current = String::new();
    let mut in_quotes = false;
    let mut has_token = false;
    let mut chars = raw.chars().peekable();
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
    if in_quotes {
        return Err(refused("Başlatma argümanlarında kapanmamış tırnak var", ErrorCode::new("launchArgs.unclosedQuote")));
    }
    if has_token {
        args.push(current);
    }
    Ok(args)
}

/// The command line that yields exactly `args` on the other side (the rules
/// of `CommandLineToArgvW`, which `Command` follows for a direct start). The
/// elevated start hands Windows one string, so it gets this one.
fn command_line(args: &[String]) -> String {
    args.iter().map(|arg| quoted(arg)).collect::<Vec<_>>().join(" ")
}

fn quoted(arg: &str) -> String {
    let wrap = arg.is_empty() || arg.contains([' ', '\t']);
    let mut out = String::with_capacity(arg.len() + 2);
    if wrap {
        out.push('"');
    }
    let mut backslashes = 0;
    for c in arg.chars() {
        if c == '"' {
            // Backslashes before a quote are doubled, the quote escaped.
            out.extend(std::iter::repeat_n('\\', backslashes + 1));
        }
        backslashes = if c == '\\' { backslashes + 1 } else { 0 };
        out.push(c);
    }
    if wrap {
        out.extend(std::iter::repeat_n('\\', backslashes));
        out.push('"');
    }
    out
}

/// What to start.
pub struct Target<'a> {
    pub exe: &'a Path,
    /// Used when it is a folder; otherwise the exe's own folder.
    pub working_dir: &'a Path,
    /// One entry per argument (see [`parse_launch_args`]).
    pub args: &'a [String],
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

fn working_dir<'a>(target: &Target<'a>) -> &'a Path {
    if target.working_dir.is_dir() {
        target.working_dir
    } else {
        target.exe.parent().unwrap_or(target.working_dir)
    }
}

fn spawn_direct(target: &Target<'_>) -> io::Result<u32> {
    let child = Command::new(target.exe)
        .args(target.args)
        .current_dir(working_dir(target))
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()?;
    Ok(child.id())
}

/// Shows the UAC prompt and waits for the answer (blocking).
fn spawn_elevated(target: &Target<'_>) -> AppResult<Option<u32>> {
    elevate::run_elevated(target.exe, working_dir(target), &command_line(target.args))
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

    /// The code of a refusal, `None` when the arguments were accepted.
    fn refusal(raw: &str) -> Option<String> {
        parse_launch_args(raw).err().and_then(|e| e.code()).map(|c| c.code)
    }

    #[test]
    fn splits_on_whitespace() -> AppResult<()> {
        assert_eq!(parse_launch_args("  -windowed \t  -dx12 ")?, ["-windowed", "-dx12"]);
        assert!(parse_launch_args("   ")?.is_empty());
        Ok(())
    }

    #[test]
    fn quotes_group_and_can_be_empty() -> AppResult<()> {
        assert_eq!(parse_launch_args(r#"-config "C:\My Games\cfg.ini" """#)?, ["-config", r"C:\My Games\cfg.ini", ""]);
        assert_eq!(parse_launch_args(r#"--name="Player One""#)?, ["--name=Player One"]);
        assert_eq!(parse_launch_args(r#""say ""hi"" now""#)?, [r#"say "hi" now"#]);
        Ok(())
    }

    #[test]
    fn shell_syntax_is_only_text() -> AppResult<()> {
        assert_eq!(parse_launch_args("-a & calc.exe | %PATH%")?, ["-a", "&", "calc.exe", "|", "%PATH%"]);
        Ok(())
    }

    #[test]
    fn control_characters_and_open_quotes_are_refused() {
        for bad in ["-a\0-b", "-a\r\n-b", "-a\n", "\"x\ny\"", "\u{1b}[0m"] {
            assert_eq!(refusal(bad).as_deref(), Some("launchArgs.control"), "{bad:?}");
        }
        for bad in [r#"-a "b c"#, r#"""#, r#""a"" b"#] {
            assert_eq!(refusal(bad).as_deref(), Some("launchArgs.unclosedQuote"), "{bad:?}");
        }
        assert_eq!(refusal(&"x".repeat(MAX_LAUNCH_ARGS_CHARS + 1)).as_deref(), Some("launchArgs.tooLong"));
        assert_eq!(refusal(&"x".repeat(MAX_LAUNCH_ARGS_CHARS)), None);
    }

    #[test]
    fn the_elevated_command_line_keeps_each_argument_whole() {
        let line = |args: &[&str]| command_line(&args.iter().map(|a| (*a).to_owned()).collect::<Vec<_>>());
        assert_eq!(line(&["-dx11", "-windowed"]), "-dx11 -windowed");
        assert_eq!(line(&["-config", r"C:\My Games\", ""]), r#"-config "C:\My Games\\" """#);
        assert_eq!(line(&[r#"say "hi""#, r#"a\"b"#, r"C:\x\"]), r#""say \"hi\"" a\\\"b C:\x\"#);
        assert_eq!(line(&[]), "");
    }

    #[test]
    fn launching_a_missing_exe_is_not_found() {
        let missing = std::env::temp_dir().join("vanta-definitely-missing.exe");
        let dir = std::env::temp_dir();
        let target = Target { exe: &missing, working_dir: &dir, args: &[] };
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
        let args = ["-windowed".to_owned()];
        let target = Target { exe: &exe, working_dir: &dir, args: &args };
        let calls = std::cell::RefCell::new(Vec::new());
        let result = launch_with(
            &target,
            run_as_admin,
            |_| {
                calls.borrow_mut().push("direct");
                direct
            },
            |t| {
                assert_eq!(t.args, ["-windowed"], "the elevated start gets the same arguments");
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

}
