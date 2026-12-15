//! Starts games and opens their folders.
//!
//! # Interface
//! - [`launch`] starts a game as the current, standard user. Only when its
//!   exe demands admin rights (Win32 error 740) or the user chose
//!   "Yönetici olarak başlat" is it handed to Windows' own UAC prompt
//!   through [`crate::core::elevate`]. Vanta Deck itself never runs elevated.
//! - A declined UAC prompt is [`AppError::ElevationCancelled`]; nothing runs.

use std::io;
use std::path::Path;
use std::process::{Command, Stdio};

use crate::core::elevate::{self, needs_elevation};
use crate::core::error::{AppError, AppResult};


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

/// Shows the UAC prompt and waits for the answer (blocking).
fn spawn_elevated(target: &Target<'_>) -> AppResult<Option<u32>> {
    elevate::run_elevated(target.exe, working_dir(target), target.args)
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

}
