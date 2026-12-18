//! Settings → "Tanı" (Step 16 F5): what the user may copy when something went
//! wrong, and the log folder. The log lines are masked here
//! (`core::redact`); the page puts the text together.

use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

use serde::Serialize;
use tauri::{AppHandle, Manager};

use super::error::{AppError, AppResult};
use super::logging::{self, KEEP_DAYS, LogFile};
use super::redact::{Known, redact_line};

/// The most lines one report carries.
const MAX_LINES: u16 = 500;
/// How much of a file's end is read for its last lines.
const TAIL_BYTES: u64 = 512 * 1024;
/// A longer line is cut (a dumped value, say).
const LINE_CHARS: usize = 1000;

/// Mirrored by `DiagnosticsReport` in `src/lib/tauri.ts`.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DiagnosticsReport {
    pub version: String,
    /// `Windows 11 Pro 25H2 (26100.2605)`; `None` when the registry would not say.
    pub windows: Option<String>,
    /// The log's last lines, oldest first, already masked.
    pub log_tail: Vec<String>,
    pub log_files: u32,
    pub log_bytes: u64,
    pub keep_days: u32,
}

#[tauri::command]
pub async fn diagnostics_report(app: AppHandle, lines: u16) -> AppResult<DiagnosticsReport> {
    let version = app.package_info().version.to_string();
    let dir = app.path().app_log_dir()?;
    let lines = usize::from(lines.min(MAX_LINES));
    tauri::async_runtime::spawn_blocking(move || report(&dir, lines, version)).await?
}

/// Opens the log folder in Explorer. Takes no path from the webview.
#[tauri::command]
pub async fn diagnostics_open_log_dir(app: AppHandle) -> AppResult<()> {
    let dir = app.path().app_log_dir()?;
    tauri_plugin_opener::open_path(dir, None::<&str>).map_err(|e| AppError::InvalidInput(format!("Klasör açılamadı: {e}")))
}

fn report(dir: &Path, lines: usize, version: String) -> AppResult<DiagnosticsReport> {
    let files = logging::log_files(dir)?;
    let known = Known::from_env();
    let log_tail = tail(&files, lines)?.iter().map(|line| redact_line(line, &known)).collect();
    Ok(DiagnosticsReport {
        version,
        windows: windows_version(),
        log_tail,
        log_files: u32::try_from(files.len()).unwrap_or(u32::MAX),
        log_bytes: files.iter().map(|f| f.bytes).sum(),
        keep_days: KEEP_DAYS,
    })
}

/// The last `n` lines over the files (newest first), oldest first; empty
/// lines left out, long ones cut.
fn tail(files: &[LogFile], n: usize) -> AppResult<Vec<String>> {
    let mut taken: Vec<Vec<String>> = Vec::new();
    let mut have = 0;
    for file in files {
        if have >= n {
            break;
        }
        let lines = last_lines(&file.path, n - have)?;
        have += lines.len();
        taken.push(lines);
    }
    Ok(taken.into_iter().rev().flatten().collect())
}

fn last_lines(path: &Path, n: usize) -> AppResult<Vec<String>> {
    if n == 0 {
        return Ok(Vec::new());
    }
    let mut file = match File::open(path) {
        Ok(file) => file,
        // Deleted since it was listed (the day turned): nothing from it.
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(err) => return Err(err.into()),
    };
    let len = file.metadata()?.len();
    let from = len.saturating_sub(TAIL_BYTES);
    file.seek(SeekFrom::Start(from))?;
    let mut bytes = Vec::new();
    file.take(TAIL_BYTES).read_to_end(&mut bytes)?;
    let text = String::from_utf8_lossy(&bytes);
    let mut lines: Vec<&str> = text.lines().collect();
    // Begun in the middle of a line: that one is not whole.
    if from > 0 && !lines.is_empty() {
        lines.remove(0);
    }
    let lines: Vec<String> = lines.into_iter().map(str::trim_end).filter(|l| !l.is_empty()).map(cut).collect();
    let skip = lines.len().saturating_sub(n);
    Ok(lines.into_iter().skip(skip).collect())
}

fn cut(line: &str) -> String {
    match line.char_indices().nth(LINE_CHARS) {
        Some((at, _)) => format!("{}…", &line[..at]),
        None => line.to_owned(),
    }
}

/// `HKLM\SOFTWARE\Microsoft\Windows NT\CurrentVersion`, read-only.
fn windows_version() -> Option<String> {
    use winreg::RegKey;
    use winreg::enums::{HKEY_LOCAL_MACHINE, KEY_READ};
    let key = RegKey::predef(HKEY_LOCAL_MACHINE).open_subkey_with_flags(r"SOFTWARE\Microsoft\Windows NT\CurrentVersion", KEY_READ).ok()?;
    let product: String = key.get_value("ProductName").ok()?;
    let build: Option<String> = key.get_value("CurrentBuild").ok();
    let display: Option<String> = key.get_value("DisplayVersion").ok();
    let ubr: Option<u32> = key.get_value("UBR").ok();
    Some(describe_windows(&product, display.as_deref(), build.as_deref(), ubr))
}

/// `Windows 11 Pro 25H2 (26100.2605)`. Windows 11 still calls itself
/// "Windows 10" in `ProductName`: build 22000 and later is 11.
fn describe_windows(product: &str, display: Option<&str>, build: Option<&str>, ubr: Option<u32>) -> String {
    let build = build.map(str::trim).filter(|b| !b.is_empty());
    let eleven = build.and_then(|b| b.parse::<u32>().ok()).is_some_and(|b| b >= 22_000);
    let mut text = match product.trim().strip_prefix("Windows 10") {
        Some(rest) if eleven => format!("Windows 11{rest}"),
        _ => product.trim().to_owned(),
    };
    if let Some(display) = display.map(str::trim).filter(|d| !d.is_empty()) {
        text.push(' ');
        text.push_str(display);
    }
    match (build, ubr) {
        (Some(build), Some(ubr)) => text.push_str(&format!(" ({build}.{ubr})")),
        (Some(build), None) => text.push_str(&format!(" ({build})")),
        _ => {}
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::test_support::scratch;

    #[test]
    fn windows_11_is_called_so() {
        assert_eq!(describe_windows("Windows 10 Pro", Some("25H2"), Some("26300"), Some(7462)), "Windows 11 Pro 25H2 (26300.7462)");
        assert_eq!(describe_windows("Windows 10 Home", Some("22H2"), Some("19045"), Some(5737)), "Windows 10 Home 22H2 (19045.5737)");
        assert_eq!(describe_windows("Windows 10 Pro", None, None, None), "Windows 10 Pro");
        assert_eq!(describe_windows("Windows 11 Pro", Some(" "), Some("22631"), None), "Windows 11 Pro (22631)");
    }

    fn log(dir: &Path, name: &str, lines: std::ops::Range<u32>) -> AppResult<()> {
        let text: String = lines.map(|i| format!("line {i}\n")).collect();
        std::fs::write(dir.join(name), text)?;
        Ok(())
    }

    #[test]
    fn the_tail_runs_over_files_oldest_first() -> AppResult<()> {
        let dir = scratch("diag-tail")?;
        log(&dir, "vanta.2026-12-17.log", 0..5)?;
        log(&dir, "vanta.2026-12-18.log", 5..8)?;
        let files = logging::log_files(&dir)?;
        assert_eq!(tail(&files, 2)?, ["line 6", "line 7"]);
        assert_eq!(tail(&files, 5)?, ["line 3", "line 4", "line 5", "line 6", "line 7"]);
        assert_eq!(tail(&files, 50)?.len(), 8);
        assert!(tail(&files, 0)?.is_empty());
        std::fs::remove_dir_all(&dir)?;
        Ok(())
    }

    #[test]
    fn a_big_file_is_read_from_its_end_with_whole_lines() -> AppResult<()> {
        let dir = scratch("diag-big")?;
        let mut text = "x".repeat(usize::try_from(TAIL_BYTES).unwrap_or(0) + 10);
        text.push_str("\r\nlast but one\r\n\r\nlast\r\n");
        std::fs::write(dir.join("vanta.2026-12-18.log"), &text)?;
        let files = logging::log_files(&dir)?;
        assert_eq!(tail(&files, 10)?, ["last but one", "last"]);
        std::fs::remove_dir_all(&dir)?;
        Ok(())
    }

    #[test]
    fn long_lines_are_cut() {
        assert_eq!(cut("abc"), "abc");
        let long = "ç".repeat(LINE_CHARS + 5);
        assert_eq!(cut(&long).chars().count(), LINE_CHARS + 1);
    }

    #[test]
    fn a_missing_folder_has_an_empty_report() -> AppResult<()> {
        let dir = scratch("diag-none")?;
        let got = report(&dir.join("logs"), 100, "0.1.1".into())?;
        assert_eq!((got.log_files, got.log_bytes, got.log_tail.len(), got.keep_days), (0, 0, 0, KEEP_DAYS));
        std::fs::remove_dir_all(&dir)?;
        Ok(())
    }
}
