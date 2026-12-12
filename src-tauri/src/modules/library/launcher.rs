//! Starts games and opens their folders — always as the current, standard
//! user. Nothing here requests elevation: an exe whose manifest demands
//! admin fails with [`AppError::ElevationRequired`] instead.

use std::path::Path;
use std::process::{Command, Stdio};

use crate::core::error::{AppError, AppResult};

/// Win32 `ERROR_ELEVATION_REQUIRED`: CreateProcess refused a
/// `requireAdministrator` manifest.
const ERROR_ELEVATION_REQUIRED: i32 = 740;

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

/// Starts `exe` with `args` in `working_dir`; returns the new process id.
/// The child is detached: closing Vanta Deck never closes the game.
pub fn launch(exe: &Path, working_dir: &Path, args: &[String]) -> AppResult<u32> {
    if !exe.is_file() {
        return Err(AppError::NotFound("Çalıştırılabilir dosya".into()));
    }
    let working_dir = if working_dir.is_dir() { working_dir } else { exe.parent().unwrap_or(working_dir) };
    let child = Command::new(exe)
        .args(args)
        .current_dir(working_dir)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|err| {
            if err.raw_os_error() == Some(ERROR_ELEVATION_REQUIRED) {
                AppError::ElevationRequired
            } else {
                AppError::Io(err)
            }
        })?;
    Ok(child.id())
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
        assert!(matches!(launch(&missing, &std::env::temp_dir(), &[]), Err(AppError::NotFound(_))));
    }
}
