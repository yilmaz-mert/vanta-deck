//! Progress on the main window's Windows taskbar button.
//!
//! # Interface
//! - [`show`] — the work to show now (`None` clears it); called as often as
//!   the caller likes, only a change reaches Windows.
//! - [`fail`] — something the user waited for failed: the button turns red
//!   until `main` is looked at. Nothing while the user is looking already.
//! - [`on_window_event`] — route every window event here. Windows forgets the
//!   state with the button (hiding `main` to the tray removes it), so it is
//!   sent again whenever `main` gets the focus.
//!
//! Uses Tauri's own `set_progress_bar` from Rust: no permission, no `unsafe`.
//! The focus is taken from the events, never asked for: callers may hold a
//! lock the main thread is waiting for.

use std::sync::{Mutex, PoisonError};

use tauri::window::{ProgressBarState, ProgressBarStatus};
use tauri::{AppHandle, Manager, Window, WindowEvent};

use super::shell::MAIN_WINDOW;

/// What the button shows, percentages `0..=100`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Work {
    /// `None` = running, nobody knows how far.
    Running(Option<u8>),
    Paused(u8),
    Failed(u8),
}

/// Managed once (`lib.rs`), before the modules start.
#[derive(Debug, Default)]
pub struct Taskbar(Mutex<State>);

#[derive(Debug, Default)]
struct State {
    work: Option<Work>,
    failed: bool,
    focused: bool,
    /// What Windows was told last.
    sent: Option<Work>,
    /// Windows may have forgotten it.
    stale: bool,
}

impl State {
    /// Work that goes on wins over a failure: it says more.
    fn wanted(&self) -> Option<Work> {
        match self.work {
            Some(Work::Running(_) | Work::Failed(_)) => self.work,
            _ if self.failed => Some(Work::Failed(100)),
            other => other,
        }
    }

    /// What to tell Windows, when it does not know already.
    fn news(&self) -> Option<Option<Work>> {
        let wanted = self.wanted();
        (self.stale || wanted != self.sent).then_some(wanted)
    }

    fn fail(&mut self) {
        self.failed = !self.focused;
    }

    fn focus(&mut self, focused: bool) {
        self.focused = focused;
        if focused {
            self.failed = false;
            self.stale = true;
        }
    }
}

pub fn show(app: &AppHandle, work: Option<Work>) {
    change(app, |state| state.work = work);
}

pub fn fail(app: &AppHandle) {
    change(app, State::fail);
}

pub fn on_window_event(window: &Window, event: &WindowEvent) {
    if window.label() == MAIN_WINDOW
        && let WindowEvent::Focused(focused) = event
    {
        change(window.app_handle(), |state| state.focus(*focused));
    }
}

fn change(app: &AppHandle, with: impl FnOnce(&mut State)) {
    let Some(taskbar) = app.try_state::<Taskbar>() else { return };
    let mut state = taskbar.0.lock().unwrap_or_else(PoisonError::into_inner);
    with(&mut state);
    let Some(next) = state.news() else { return };
    // Not made yet: told once it is there.
    let Some(main) = app.get_webview_window(MAIN_WINDOW) else { return };
    match main.set_progress_bar(progress_bar(next)) {
        Ok(()) => {
            state.sent = next;
            state.stale = false;
        }
        Err(err) => tracing::debug!(error = %err, "could not set the taskbar progress"),
    }
}

/// Windows draws nothing at 0, so a bar starts at 1.
fn progress_bar(work: Option<Work>) -> ProgressBarState {
    let (status, percent) = match work {
        None => (ProgressBarStatus::None, None),
        Some(Work::Running(None)) => (ProgressBarStatus::Indeterminate, None),
        Some(Work::Running(Some(p))) => (ProgressBarStatus::Normal, Some(p)),
        Some(Work::Paused(p)) => (ProgressBarStatus::Paused, Some(p)),
        Some(Work::Failed(p)) => (ProgressBarStatus::Error, Some(p)),
    };
    ProgressBarState { status: Some(status), progress: percent.map(|p| u64::from(p.clamp(1, 100))) }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn told(state: &mut State) -> Option<Option<Work>> {
        let news = state.news();
        if let Some(next) = news {
            state.sent = next;
            state.stale = false;
        }
        news
    }

    #[test]
    fn only_changes_are_sent_and_the_end_clears_the_button() {
        let mut state = State::default();
        assert_eq!(told(&mut state), None, "nothing to clear at the start");
        state.work = Some(Work::Running(Some(40)));
        assert_eq!(told(&mut state), Some(Some(Work::Running(Some(40)))));
        assert_eq!(told(&mut state), None, "the same again");
        state.work = None;
        assert_eq!(told(&mut state), Some(None));
    }

    #[test]
    fn a_new_taskbar_button_is_told_again() {
        let mut state = State { work: Some(Work::Paused(10)), ..State::default() };
        told(&mut state);
        state.focus(true);
        assert_eq!(told(&mut state), Some(Some(Work::Paused(10))));
        state.focus(false);
        assert_eq!(told(&mut state), None);
    }

    #[test]
    fn a_failure_stays_until_the_window_is_looked_at() {
        let mut state = State::default();
        state.fail();
        assert_eq!(told(&mut state), Some(Some(Work::Failed(100))));
        state.work = Some(Work::Running(Some(5)));
        assert_eq!(told(&mut state), Some(Some(Work::Running(Some(5)))), "other work goes on");
        state.work = None;
        assert_eq!(told(&mut state), Some(Some(Work::Failed(100))));
        state.focus(true);
        assert_eq!(told(&mut state), Some(None));
        state.fail();
        assert_eq!(told(&mut state), None, "the user is looking: the app says it");
    }

    #[test]
    fn a_bar_is_never_invisible_or_past_its_end() {
        let shown = |work| progress_bar(Some(work)).progress;
        assert_eq!(shown(Work::Running(Some(0))), Some(1));
        assert_eq!(shown(Work::Failed(200)), Some(100));
        assert_eq!(shown(Work::Running(None)), None);
        assert!(matches!(progress_bar(None).status, Some(ProgressBarStatus::None)));
    }
}
