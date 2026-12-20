//! Windows notifications (0.2.2, `docs/ARCHITECTURE.md` §3.5.13).
//!
//! # Interface
//! - [`show`]: one notification with the app's own text, and what a click on
//!   it does. Only Rust shows one: the webview has no notification permission
//!   and no text of its own goes into one.
//!
//! The notification belongs to the app's identity (`identifier`, which the
//! installer gives its shortcuts); a development build, which has no
//! shortcut, borrows PowerShell's. A failure is logged, never shown: a
//! notification is a courtesy, the title bar says the same.

use tauri::AppHandle;
use tauri_winrt_notification::{Duration, Toast};

pub fn show(app: &AppHandle, title: String, text: String, on_click: fn(&AppHandle)) {
    let app_id = if cfg!(debug_assertions) { Toast::POWERSHELL_APP_ID.to_owned() } else { app.config().identifier.clone() };
    let clicked = app.clone();
    // WinRT wants a thread that COM knows: the main one is.
    let shown = app.run_on_main_thread(move || {
        let toast = Toast::new(&app_id).title(&title).text1(&text).duration(Duration::Short).on_activated(move |_| {
            on_click(&clicked);
            Ok(())
        });
        if let Err(err) = toast.show() {
            tracing::warn!(error = %err, "could not show a Windows notification");
        }
    });
    if let Err(err) = shown {
        tracing::warn!(error = %err, "could not show a Windows notification");
    }
}
