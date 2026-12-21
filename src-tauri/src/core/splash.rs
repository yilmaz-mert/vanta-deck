//! The opening animation: a small transparent window that plays once per
//! start of the process, while `main` loads hidden behind it.
//!
//! # Interface
//! - [`begin`] — `appearance::create_windows` calls it before it builds the
//!   windows; from then on `main` waits. It also starts the failsafe: `main`
//!   is on screen after [`LONGEST`] whatever the splash does.
//! - [`dismiss`] — the splash makes way: called by `shell::show_main`, so a
//!   second start, the global shortcut or the tray end it at once. Coming back
//!   from the tray never plays it: the window is gone by then.
//! - [`on_window_event`] — Alt+F4 on the splash shows `main`, it does not quit.
//! - Commands: `splash_show` and `splash_done` (the splash window only: its
//!   first frame is ready; the animation has played), `main_ready` (`main` only).
//!
//! `main` is shown once the animation has played *and* its page is ready. With
//! reduced motion the splash page reports `splash_done` without ever being shown.

use std::sync::{Mutex, PoisonError};
use std::time::Duration;

use tauri::{AppHandle, Emitter, Manager, Window, WindowEvent};

use super::error::AppResult;
use super::shell;

pub const SPLASH_WINDOW: &str = "splash";
/// To both windows: the splash fades away, `main` fades in. Mirrored in `src/lib/tauri.ts`.
pub const SPLASH_OVER_EVENT: &str = "vanta://splash-over";
/// `main` waits no longer than this.
const LONGEST: Duration = Duration::from_secs(5);
/// The fade of the splash page (180 ms) and a frame or two.
const FADE: Duration = Duration::from_millis(260);

#[derive(Debug, Default)]
struct Progress {
    /// The animation has played.
    played: bool,
    /// `main` has rendered.
    main_ready: bool,
    over: bool,
}

impl Progress {
    fn may_end(&self) -> bool {
        self.played && self.main_ready && !self.over
    }
}

#[derive(Default)]
struct Splash(Mutex<Progress>);

impl Splash {
    fn with<T>(&self, change: impl FnOnce(&mut Progress) -> T) -> T {
        change(&mut self.0.lock().unwrap_or_else(PoisonError::into_inner))
    }
}

pub fn begin(app: &AppHandle) {
    app.manage(Splash::default());
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(LONGEST).await;
        if waiting(&app) {
            tracing::warn!("the opening animation did not end in time; showing the main window");
            show_main(&app);
        }
    });
}

/// Whether `main` is still held back by the splash.
fn waiting(app: &AppHandle) -> bool {
    app.try_state::<Splash>().is_some_and(|s| s.with(|p| !p.over))
}

fn show_main(app: &AppHandle) {
    if let Err(err) = shell::show_main(app) {
        tracing::warn!(error = %err, "could not show the main window after the opening animation");
    }
}

/// Records what happened and shows `main` when nothing is left to wait for.
fn report(app: &AppHandle, change: impl FnOnce(&mut Progress)) {
    let Some(splash) = app.try_state::<Splash>() else { return };
    let end = splash.with(|p| {
        change(p);
        p.may_end()
    });
    if end {
        show_main(app);
    }
}

pub fn dismiss(app: &AppHandle) {
    let Some(splash) = app.try_state::<Splash>() else { return };
    if splash.with(|p| std::mem::replace(&mut p.over, true)) {
        return;
    }
    if let Err(err) = app.emit(SPLASH_OVER_EVENT, ()) {
        tracing::warn!(error = %err, "could not announce the end of the opening animation");
    }
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(FADE).await;
        if let Some(window) = app.get_webview_window(SPLASH_WINDOW)
            && let Err(err) = window.destroy()
        {
            tracing::warn!(error = %err, "could not close the opening animation");
        }
    });
}

pub fn on_window_event(window: &Window, event: &WindowEvent) {
    if window.label() == SPLASH_WINDOW
        && let WindowEvent::CloseRequested { api, .. } = event
    {
        api.prevent_close();
        show_main(window.app_handle());
    }
}

/// The splash page has drawn its first frame: no white or empty window is ever seen.
#[tauri::command]
pub fn splash_show(app: AppHandle) -> AppResult<()> {
    if waiting(&app)
        && let Some(window) = app.get_webview_window(SPLASH_WINDOW)
    {
        window.show()?;
    }
    Ok(())
}

/// The animation has played to its end (or is not wanted: reduced motion).
#[tauri::command]
pub fn splash_done(app: AppHandle) -> AppResult<()> {
    report(&app, |p| p.played = true);
    Ok(())
}

/// `main` has rendered. `true`: the splash is still up, so `main` keeps its
/// content back until [`SPLASH_OVER_EVENT`]. A `main` built later (not at
/// start) is shown by `shell` now.
#[tauri::command]
pub fn main_ready(app: AppHandle) -> AppResult<bool> {
    shell::main_drawn(&app);
    report(&app, |p| p.main_ready = true);
    Ok(waiting(&app))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn main_waits_for_the_animation_and_for_its_own_page() {
        let mut p = Progress::default();
        assert!(!p.may_end());
        p.main_ready = true;
        assert!(!p.may_end(), "a fast start does not cut the animation short");
        p.played = true;
        assert!(p.may_end());
        p.over = true;
        assert!(!p.may_end(), "it ends once");
    }
}
