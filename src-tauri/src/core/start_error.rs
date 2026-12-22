//! A start that failed: what the user sees when there is no window to say it
//! in. `setup` (`lib.rs`) logs the reason, calls [`tell`] and ends the process.

use std::path::Path;

use tauri::{AppHandle, Manager};
use tauri_plugin_dialog::{DialogExt, MessageDialogKind};

use super::appearance::{AppearanceStore, Locale, system_locale};
use super::error::AppError;

/// Shows Windows' own message box with the reason and the log folder, and
/// waits until it is closed. For `setup` only: on the main thread the dialog
/// plugin opens the box at once, on a thread of its own, so it needs neither
/// the event loop nor a window of ours.
pub fn tell(app: &AppHandle, err: &AppError, log_dir: Option<&Path>) {
    // The state may not be there yet: that is what failed, or what comes after it.
    let chosen = app.path().app_data_dir().map(|dir| AppearanceStore::open(&dir).get()).unwrap_or_default();
    let (title, text) = message(chosen.locale(system_locale()), &err.to_string(), log_dir);
    let (closed, wait) = std::sync::mpsc::channel();
    app.dialog().message(text).title(title).kind(MessageDialogKind::Error).show(move |_| {
        // Nobody waits any more only if the process is going.
        let _ = closed.send(());
    });
    // An error means that the box could not be shown: then the log has to do.
    if wait.recv().is_err() {
        tracing::warn!("could not show why the start failed");
    }
}

fn message(locale: Locale, reason: &str, log_dir: Option<&Path>) -> (&'static str, String) {
    let (title, why, logs) = match locale {
        Locale::Tr => ("Vanta Deck açılamadı", "Neden", "Günlük klasörü"),
        Locale::En => ("Vanta Deck could not start", "Reason", "Log folder"),
    };
    let mut text = format!("{why}: {reason}");
    if let Some(dir) = log_dir {
        text.push_str(&format!("\n\n{logs}: {}", dir.display()));
    }
    (title, text)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_message_names_the_reason_and_where_the_log_is() {
        let dir = Path::new(r"C:\Users\Ana\AppData\Local\dev.vantadeck.app\logs");
        let (title, text) = message(Locale::Tr, "Database error: file is not a database", Some(dir));
        assert_eq!(title, "Vanta Deck açılamadı");
        assert_eq!(text, "Neden: Database error: file is not a database\n\nGünlük klasörü: C:\\Users\\Ana\\AppData\\Local\\dev.vantadeck.app\\logs");
        let (title, text) = message(Locale::En, "disk full", None);
        assert_eq!((title, text.as_str()), ("Vanta Deck could not start", "Reason: disk full"));
    }
}
