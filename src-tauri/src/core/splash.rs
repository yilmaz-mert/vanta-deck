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
//!
//! When it is over, one log line says when each of these came and what ended it.

use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

use tauri::{AppHandle, Emitter, Manager, Window, WindowEvent};

use super::error::AppResult;
use super::shell;
use super::timing::{self, PageMarks};

pub const SPLASH_WINDOW: &str = "splash";
/// To both windows: the splash fades away, `main` fades in. Mirrored in `src/lib/tauri.ts`.
pub const SPLASH_OVER_EVENT: &str = "vanta://splash-over";
/// `main` waits no longer than this.
const LONGEST: Duration = Duration::from_secs(5);
/// The fade of the splash page (180 ms) and a frame or two.
const FADE: Duration = Duration::from_millis(260);

/// What has come so far, and when (counted from [`begin`]).
#[derive(Debug, Default)]
struct Progress {
    /// The splash was seen (never with reduced motion).
    shown: Option<Duration>,
    /// The animation has played.
    played: Option<Duration>,
    /// `main` has rendered.
    main_ready: Option<Duration>,
    over: bool,
}

impl Progress {
    fn may_end(&self) -> bool {
        self.complete() && !self.over
    }

    fn complete(&self) -> bool {
        self.played.is_some() && self.main_ready.is_some()
    }

    /// What ended it `after` that long, for the log: it was complete, it ran
    /// into [`LONGEST`], or somebody asked for `main` before.
    fn ended_by(&self, after: Duration) -> &'static str {
        if self.complete() {
            "complete"
        } else if after >= LONGEST {
            "limit"
        } else {
            "asked"
        }
    }
}

struct Splash {
    began: Instant,
    progress: Mutex<Progress>,
}

impl Splash {
    fn with<T>(&self, change: impl FnOnce(&mut Progress) -> T) -> T {
        change(&mut self.progress.lock().unwrap_or_else(PoisonError::into_inner))
    }
}

pub fn begin(app: &AppHandle) {
    app.manage(Splash { began: Instant::now(), progress: Mutex::default() });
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
/// `which`: what came; only its first time counts.
fn report(app: &AppHandle, which: impl FnOnce(&mut Progress) -> &mut Option<Duration>) {
    let Some(splash) = app.try_state::<Splash>() else { return };
    let after = splash.began.elapsed();
    let end = splash.with(|p| {
        which(p).get_or_insert(after);
        p.may_end()
    });
    if end {
        show_main(app);
    }
}

pub fn dismiss(app: &AppHandle) {
    let Some(splash) = app.try_state::<Splash>() else { return };
    let after = splash.began.elapsed();
    let first = splash.with(|p| {
        if std::mem::replace(&mut p.over, true) {
            return None;
        }
        Some((p.shown.map(timing::ms), p.played.map(timing::ms), p.main_ready.map(timing::ms), p.ended_by(after)))
    });
    let Some((shown_ms, played_ms, main_ready_ms, ended_by)) = first else { return };
    tracing::info!(shown_ms, played_ms, main_ready_ms, over_ms = timing::ms(after), ended_by, "opening animation over");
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
        report(&app, |p| &mut p.shown);
    }
    Ok(())
}

/// The animation has played to its end (or is not wanted: reduced motion).
#[tauri::command]
pub fn splash_done(app: AppHandle) -> AppResult<()> {
    report(&app, |p| &mut p.played);
    Ok(())
}

/// `main` has rendered. `true`: the splash is still up, so `main` keeps its
/// content back until [`SPLASH_OVER_EVENT`]. A `main` built later (not at
/// start) is shown by `shell` now. `marks`: when its page got where, for the log.
#[tauri::command]
pub fn main_ready(app: AppHandle, marks: Option<PageMarks>) -> AppResult<bool> {
    shell::main_drawn(&app, marks.unwrap_or_default());
    report(&app, |p| &mut p.main_ready);
    Ok(waiting(&app))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn main_waits_for_the_animation_and_for_its_own_page() {
        let mut p = Progress::default();
        assert!(!p.may_end());
        p.main_ready = Some(Duration::from_millis(900));
        assert!(!p.may_end(), "a fast start does not cut the animation short");
        p.played = Some(Duration::from_millis(2400));
        assert!(p.may_end());
        p.over = true;
        assert!(!p.may_end(), "it ends once");
    }

    #[test]
    fn the_log_says_what_ended_it() {
        let mut p = Progress { played: Some(Duration::from_millis(2400)), ..Progress::default() };
        assert_eq!(p.ended_by(Duration::from_millis(2500)), "asked", "the tray, the shortcut or a second start");
        assert_eq!(p.ended_by(LONGEST), "limit", "main never answered: its time is missing in the line");
        p.main_ready = Some(LONGEST);
        assert_eq!(p.ended_by(LONGEST), "complete");
    }
}
