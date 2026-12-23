//! Main-window lifecycle, the global palette shortcut and window IPC commands.
//!
//! # Interface
//! - [`init`] — call once from `setup`: registers `Alt+Shift+V`. If another
//!   program owns the combination, it logs a warning and carries on; the
//!   result is reported by `core_status`.
//! - [`show_main`] — used by the tray, by commands and by a second start of
//!   the app (`tauri-plugin-single-instance`, wired in `lib.rs`). `main` is
//!   not always there (`--tray` starts without it): then it is built out of
//!   sight first and shown once its page has drawn (`main_ready`, see
//!   [`main_drawn`]) or after [`READY_WAIT`]. Asked again meanwhile, it is
//!   still built once. While the app itself still builds its windows, a request
//!   is only remembered; [`windows_built`] answers it.
//! - [`emit_to_main`] — an event for `main`'s page. Until that page listens
//!   (it says `main_ready`), events wait here, in order: one sent just after
//!   [`show_main`] is not lost while the window is still being built.
//! - [`on_window_event`] — closing `main` hides it to the tray instead of
//!   exiting; real exit is only [`request_quit`] (tray menu, palette).
//!   Minimizing it puts its page to rest.
//! - [`set_shown`] — the only way a window is shown or hidden: its page has to
//!   know too.
//! - [`request_quit`] — quits at once, unless that would cut something short
//!   (`core::busy`: an engine install, a game being moved, a restore): then
//!   `main` comes forward (built if need be) and asks. Only its answer
//!   (`confirm_quit`, a command no other window may call) quits anyway.
//! - [`shown_windows`] — the windows somebody can see right now.
//! - Commands: `show_main_window`, `hide_main_window`, `quit_app`,
//!   `confirm_quit`.
//!
//! `shell` does not know about the tray widget: focusing `main` blurs the
//! widget, which hides itself (see `tray`).

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use serde::Serialize;
use serde_json::Value;
use tauri::{AppHandle, Emitter, Manager, PhysicalSize, Webview, WebviewWindow, Window, WindowEvent};
use tauri_plugin_global_shortcut::{Code, GlobalShortcutExt, Modifiers, Shortcut, ShortcutState};
use tokio::sync::oneshot;

use super::appearance;
use super::busy::Busy;
use super::error::{AppError, AppResult};
use super::main_sleep;
use super::splash;
use super::timing::{self, PageMarks};

pub const MAIN_WINDOW: &str = "main";
/// Emitted to `main` when the global shortcut fires. Mirrored in `src/lib/tauri.ts`.
pub const OPEN_PALETTE_EVENT: &str = "vanta://open-command-palette";
/// Asks `main` to open a page (payload: its id); only [`NAVIGABLE_PAGES`].
pub const NAVIGATE_EVENT: &str = "vanta://navigate";
/// Asks `main` to confirm quitting; payload: the [`BusyItem`](super::busy::BusyItem)s
/// it would cut short.
pub const QUIT_BLOCKED_EVENT: &str = "vanta://quit-blocked";
/// Pages another window may ask `main` to open: the ones the tray widget's own
/// buttons lead to, each a click away in `main`. Opening one starts nothing.
const NAVIGABLE_PAGES: [&str; 3] = ["downloads", "library", "cloud-save"];
pub const PALETTE_SHORTCUT_LABEL: &str = "Alt+Shift+V";
/// A new `main` whose page says nothing is shown as it is after this long.
const READY_WAIT: Duration = Duration::from_secs(3);
/// Events kept for a page that does not listen yet; the oldest go first.
const MAILBOX_LIMIT: usize = 32;

/// The start of the app, until its first windows are there. WebView2 handles
/// other messages while it is being created, so a second start can ask for
/// `main` in the middle of it: building one then would leave two.
#[derive(Debug, Default)]
struct Start {
    over: bool,
    main_wanted: bool,
}

impl Start {
    /// Whether `main` may be shown (or built) now; otherwise that is remembered.
    fn may_show(&mut self) -> bool {
        self.main_wanted |= !self.over;
        self.over
    }

    /// The windows are there. `true`: somebody wanted `main` meanwhile.
    fn end(&mut self) -> bool {
        self.over = true;
        std::mem::take(&mut self.main_wanted)
    }
}

/// Managed before `setup` runs (`lib.rs`): a second start may ask for `main` at once.
#[derive(Default)]
pub struct ShellState {
    start: Mutex<Start>,
    palette_shortcut_registered: AtomicBool,
    main_minimized: AtomicBool,
    /// `main` is being built; it is shown when its page has drawn.
    building: AtomicBool,
    /// Where the page of the `main` being built says that it has drawn.
    drawn: Mutex<Option<oneshot::Sender<PageMarks>>>,
    mailbox: Mutex<Mailbox>,
}

impl ShellState {
    pub fn palette_shortcut_registered(&self) -> bool {
        self.palette_shortcut_registered.load(Ordering::Relaxed)
    }

    fn start(&self) -> MutexGuard<'_, Start> {
        self.start.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn mailbox(&self) -> MutexGuard<'_, Mailbox> {
        self.mailbox.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// `main` got another size: whether that minimized it (`true`) or brought
    /// it back (`false`). Windows gives a minimized window no size at all.
    fn minimize_changed(&self, size: PhysicalSize<u32>) -> Option<bool> {
        let minimized = size.width == 0 && size.height == 0;
        (self.main_minimized.swap(minimized, Ordering::Relaxed) != minimized).then_some(minimized)
    }
}

/// An event for `main`'s page and what it carries.
type Letter = (&'static str, Value);

/// What [`emit_to_main`] sends, and what waits for a page that does not listen yet.
#[derive(Debug, Default)]
struct Mailbox {
    /// The page has said `main_ready` and `main` has not gone since.
    listening: bool,
    waiting: Vec<Letter>,
}

impl Mailbox {
    /// The letter to send now, or `None`: it waits.
    fn post(&mut self, letter: Letter) -> Option<Letter> {
        if self.listening {
            return Some(letter);
        }
        if self.waiting.len() == MAILBOX_LIMIT {
            self.waiting.remove(0);
        }
        self.waiting.push(letter);
        None
    }

    /// The page listens: what waited, in the order it came.
    fn open(&mut self) -> Vec<Letter> {
        self.listening = true;
        std::mem::take(&mut self.waiting)
    }

    /// `main` is gone: its next page has to say that it listens.
    fn close(&mut self) {
        self.listening = false;
    }
}

pub fn init(app: &AppHandle) {
    let shortcut = Shortcut::new(Some(Modifiers::ALT | Modifiers::SHIFT), Code::KeyV);
    let registered = app.global_shortcut().on_shortcut(shortcut, |app, _shortcut, event| {
        if event.state == ShortcutState::Pressed {
            open_command_palette(app);
        }
    });
    match registered {
        Ok(()) => {
            app.state::<ShellState>().palette_shortcut_registered.store(true, Ordering::Relaxed);
            tracing::info!(shortcut = PALETTE_SHORTCUT_LABEL, "global shortcut registered");
        }
        Err(err) => {
            tracing::warn!(shortcut = PALETTE_SHORTCUT_LABEL, error = %err, "global shortcut unavailable; continuing without it");
        }
    }
}

fn open_command_palette(app: &AppHandle) {
    if let Err(err) = show_main(app) {
        tracing::warn!(error = %err, "could not show main window for palette");
    }
    emit_to_main(app, OPEN_PALETTE_EVENT, ());
}

/// Sends `event` to `main`'s page, or keeps it until that page listens (see
/// the module docs). Failures are logged: the caller has nobody to tell.
pub fn emit_to_main(app: &AppHandle, event: &'static str, payload: impl Serialize) {
    let payload = match serde_json::to_value(payload) {
        Ok(payload) => payload,
        Err(err) => return tracing::warn!(error = %err, event, "could not write an event for the main window"),
    };
    let Some(shell) = app.try_state::<ShellState>() else { return };
    // Taken out before it is sent: a listener in Rust must not find the box locked.
    let now = shell.mailbox().post((event, payload));
    if let Some(letter) = now {
        send(app, letter);
    }
}

fn send(app: &AppHandle, (event, payload): Letter) {
    if let Err(err) = app.emit_to(MAIN_WINDOW, event, payload) {
        tracing::warn!(error = %err, event, "could not send an event to the main window");
    }
}

/// Whether `main`'s page has said that it listens (and `main` has not gone since).
pub fn main_listens(app: &AppHandle) -> bool {
    app.try_state::<ShellState>().is_some_and(|s| s.mailbox().listening)
}

/// `main`'s page has drawn and listens (`main_ready`): a `main` being built
/// may be shown, and the events that waited for it go now. `marks` go into
/// the line of that build; the `main` of the start, and a page that answered
/// too late, get a line of their own.
pub fn main_drawn(app: &AppHandle, marks: PageMarks) {
    let Some(shell) = app.try_state::<ShellState>() else { return };
    let waiting = shell.drawn.lock().unwrap_or_else(PoisonError::into_inner).take();
    let unread = match waiting {
        Some(drawn) => drawn.send(marks).err(),
        None => Some(marks),
    };
    if let Some(PageMarks { script, commit, data, sent }) = unread {
        tracing::info!(script_ms = script, commit_ms = commit, data_ms = data, sent_ms = sent, "main window's page drawn");
    }
    let waited = shell.mailbox().open();
    for letter in waited {
        send(app, letter);
    }
}

/// Shows or hides a window together with its page. Windows tells a WebView2
/// nothing about the window around it: without this the page of a hidden
/// window counts as visible (`document.hidden`) and goes on drawing and
/// counting. The page wakes before the window shows and rests after it is gone,
/// so no empty window is seen. `main`'s page also keeps less memory while it
/// rests ([`keep_less`]).
pub fn set_shown(window: &WebviewWindow, shown: bool) -> tauri::Result<()> {
    let page: &Webview = window.as_ref();
    let main = window.label() == MAIN_WINDOW;
    if shown {
        if main {
            main_sleep::shown(window.app_handle());
            keep_less(page, false);
        }
        page.show()?;
        window.show()
    } else {
        window.hide()?;
        page.hide()?;
        if main {
            keep_less(page, true);
            main_sleep::hidden(window.app_handle());
        }
        Ok(())
    }
}

/// Asks WebView2 to keep less memory while nobody sees the page (`low`), or
/// what it needs again. Best effort (`vanta-webview-memory`): scripts go on,
/// a runtime without the setting only misses the saving. Runs on WebView2's
/// thread, after what was asked of the page before it.
fn keep_less(page: &Webview, low: bool) {
    let asked = page.with_webview(move |platform| {
        if let Err(err) = vanta_webview_memory::set_low(&platform.controller(), low) {
            tracing::debug!(error = %err, low, "WebView2 kept its memory level");
        }
    });
    if let Err(err) = asked {
        tracing::debug!(error = %err, low, "could not reach WebView2 for its memory level");
    }
}

/// `main` is on the screen: shown and not minimized.
pub fn main_in_view(app: &AppHandle) -> bool {
    app.get_webview_window(MAIN_WINDOW).is_some_and(|main| main.is_visible().unwrap_or(false) && !main.is_minimized().unwrap_or(false))
}

/// Restores, shows and focuses `main`; the opening animation makes way. A
/// `main` that is not there is built first and shown when its page has drawn.
/// Before [`windows_built`] it is only remembered.
pub fn show_main(app: &AppHandle) -> tauri::Result<()> {
    if app.try_state::<ShellState>().is_some_and(|s| !s.start().may_show()) {
        tracing::info!("the main window was asked for while the app starts; it comes when the windows are built");
        return Ok(());
    }
    splash::dismiss(app);
    let building = app.try_state::<ShellState>().is_some_and(|s| s.building.load(Ordering::SeqCst));
    match app.get_webview_window(MAIN_WINDOW) {
        Some(main) if !building => bring_forward(&main),
        _ => {
            build_main(app);
            Ok(())
        }
    }
}

/// `setup` has built the windows of the start: whoever asked for `main` meanwhile gets it now.
pub fn windows_built(app: &AppHandle) {
    let wanted = app.state::<ShellState>().start().end();
    if wanted && let Err(err) = show_main(app) {
        tracing::warn!(error = %err, "could not show the main window that was asked for during the start");
    }
}

fn bring_forward(main: &WebviewWindow) -> tauri::Result<()> {
    main.unminimize()?;
    set_shown(main, true)?;
    main.set_focus()
}

/// Builds `main` in the background and shows it. One at a time: whoever asks
/// meanwhile gets the same window.
fn build_main(app: &AppHandle) {
    let Some(shell) = app.try_state::<ShellState>() else { return };
    if shell.building.swap(true, Ordering::SeqCst) {
        return;
    }
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        let built = build_unseen(&app).await;
        if let Err(err) = &built {
            tracing::warn!(error = %err, "could not build the main window");
        }
        let handle = app.clone();
        // On the thread that also handles the clicks: none comes in between.
        let finished = app.run_on_main_thread(move || {
            handle.state::<ShellState>().building.store(false, Ordering::SeqCst);
            if let Ok(main) = built
                && let Err(err) = bring_forward(&main)
            {
                tracing::warn!(error = %err, "could not show the main window it built");
            }
        });
        if let Err(err) = finished {
            tracing::warn!(error = %err, "could not finish the main window");
        }
    });
}

/// `main`, built out of sight, once its page has drawn (or [`READY_WAIT`] is over).
async fn build_unseen(app: &AppHandle) -> AppResult<WebviewWindow> {
    let started = Instant::now();
    let (drawn, seen) = oneshot::channel();
    *app.state::<ShellState>().drawn.lock().unwrap_or_else(PoisonError::into_inner) = Some(drawn);
    let handle = app.clone();
    // What a `main` that slept left: the new one opens where it was, on its page.
    let left = main_sleep::waking(app);
    // Never on the main thread: that thread creates the webview, so it must not be the one waiting.
    let main = tauri::async_runtime::spawn_blocking(move || {
        let main = appearance::create_main(&handle, left.as_ref().map(main_sleep::Left::page))?;
        if let Some(left) = &left {
            main_sleep::put_back(&main, left);
        }
        AppResult::Ok(main)
    })
    .await??;
    let built = started.elapsed();
    let marks = tokio::time::timeout(READY_WAIT, seen).await;
    if marks.is_err() {
        tracing::warn!("the main window's page did not answer in time; taking it as it is");
    }
    let PageMarks { script, commit, data, sent } = marks.ok().and_then(Result::ok).unwrap_or_default();
    tracing::info!(
        window_ms = timing::ms(built),
        drawn_ms = timing::ms(started.elapsed()),
        script_ms = script,
        commit_ms = commit,
        data_ms = data,
        sent_ms = sent,
        "main window built"
    );
    Ok(main)
}

/// Shows `main` on the Downloads page: a notification about a download was clicked.
pub fn open_downloads(app: &AppHandle) {
    open_page(app, "downloads");
}

/// Shows `main` on the library: a notification about a game was clicked.
pub fn open_library(app: &AppHandle) {
    open_page(app, "library");
}

fn open_page(app: &AppHandle, page: &'static str) {
    if let Err(err) = show_main(app) {
        tracing::warn!(error = %err, "could not show the window for a notification");
    }
    emit_to_main(app, NAVIGATE_EVENT, page);
}

fn hide_main(app: &AppHandle) -> tauri::Result<()> {
    match app.get_webview_window(MAIN_WINDOW) {
        Some(main) => set_shown(&main, false),
        None => Ok(()),
    }
}

/// Quits, or asks first when something would be cut short (see the module docs).
pub fn request_quit(app: &AppHandle) {
    let cut_short = app.state::<Busy>().ends_with_app();
    if cut_short.is_empty() {
        return quit(app);
    }
    tracing::info!(count = cut_short.len(), "quitting needs the user's confirmation");
    // A `main` that is not there is built for the question.
    if let Err(err) = show_main(app) {
        tracing::warn!(error = %err, "could not show the window to ask before quitting");
    }
    emit_to_main(app, QUIT_BLOCKED_EVENT, cut_short);
}

fn quit(app: &AppHandle) {
    tracing::info!("quitting");
    app.exit(0);
}

/// The labels of the windows that can be seen now: neither hidden to the
/// tray nor minimized. Asks the main thread, so never call it from there or
/// from an async worker. What cannot be told counts as shown.
pub fn shown_windows(app: &AppHandle) -> Vec<String> {
    app.webview_windows()
        .into_iter()
        .filter(|(_, w)| w.is_visible().unwrap_or(true) && !w.is_minimized().unwrap_or(false))
        .map(|(label, _)| label)
        .collect()
}

pub fn on_window_event(window: &Window, event: &WindowEvent) {
    if window.label() != MAIN_WINDOW {
        return;
    }
    match event {
        WindowEvent::CloseRequested { api, .. } => {
            api.prevent_close();
            if let Err(err) = hide_main(window.app_handle()) {
                tracing::warn!(error = %err, "could not hide main window on close");
            }
        }
        WindowEvent::Resized(size) => {
            let changed = window.try_state::<ShellState>().and_then(|state| state.minimize_changed(*size));
            if let Some(minimized) = changed
                && let Err(err) = rest_while_minimized(window, minimized)
            {
                tracing::warn!(error = %err, minimized, "could not tell the page about its window");
            }
        }
        WindowEvent::Destroyed => {
            if let Some(shell) = window.try_state::<ShellState>() {
                shell.mailbox().close();
                // The next `main` starts as any window does: not minimized.
                shell.main_minimized.store(false, Ordering::Relaxed);
            }
        }
        _ => {}
    }
}

/// The page of a minimized `main` rests; it is awake again with the window.
fn rest_while_minimized(window: &Window, minimized: bool) -> tauri::Result<()> {
    let Some(main) = window.app_handle().get_webview_window(MAIN_WINDOW) else { return Ok(()) };
    let page: &Webview = main.as_ref();
    if minimized {
        page.hide()?;
        keep_less(page, true);
        return Ok(());
    }
    keep_less(page, false);
    page.show()?;
    // The window may have got the keyboard while the page could not take it.
    if window.is_focused()? { page.set_focus() } else { Ok(()) }
}

/// The page id if another window may ask for it.
fn navigable(page: &str) -> AppResult<&'static str> {
    NAVIGABLE_PAGES.iter().copied().find(|p| *p == page).ok_or_else(|| AppError::InvalidInput("Bu sayfa açılamaz".into()))
}

/// Shows `main`, and (for the tray widget's shortcuts) opens `page` in it.
#[tauri::command]
pub fn show_main_window(app: AppHandle, page: Option<String>) -> AppResult<()> {
    let page = page.as_deref().map(navigable).transpose()?;
    show_main(&app)?;
    if let Some(page) = page {
        emit_to_main(&app, NAVIGATE_EVENT, page);
    }
    Ok(())
}

#[tauri::command]
pub fn hide_main_window(app: AppHandle) -> AppResult<()> {
    Ok(hide_main(&app)?)
}

/// Quits unless something would be cut short: then `main` asks.
#[tauri::command]
pub fn quit_app(app: AppHandle) -> AppResult<()> {
    request_quit(&app);
    Ok(())
}

/// The user was told what quitting cuts short, and quits anyway (`main` only).
#[tauri::command]
pub fn confirm_quit(app: AppHandle) -> AppResult<()> {
    quit(&app);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_minimizing_and_coming_back_change_whether_the_page_rests() {
        let state = ShellState::default();
        let (none, some) = (PhysicalSize::new(0, 0), PhysicalSize::new(1280, 800));
        assert_eq!(state.minimize_changed(some), None, "an ordinary resize");
        assert_eq!(state.minimize_changed(none), Some(true));
        assert_eq!(state.minimize_changed(none), None, "told once");
        assert_eq!(state.minimize_changed(some), Some(false));
        assert_eq!(state.minimize_changed(PhysicalSize::new(1281, 800)), None);
    }

    #[test]
    fn a_request_for_main_during_the_start_waits_for_the_windows() {
        let mut start = Start::default();
        assert!(!start.may_show(), "nothing is built beside the windows of the start");
        assert!(!start.may_show());
        assert!(start.end(), "and it is answered once they are there");
        assert!(start.may_show());
        assert!(!start.end(), "answered once");

        let mut quiet = Start::default();
        assert!(!quiet.end(), "nobody asked");
        assert!(quiet.may_show());
    }

    fn letter(n: usize) -> Letter {
        (NAVIGATE_EVENT, Value::from(n))
    }

    #[test]
    fn events_wait_for_a_page_that_listens_and_keep_their_order() {
        let mut mailbox = Mailbox::default();
        assert_eq!(mailbox.post(letter(1)), None, "no page listens yet");
        assert_eq!(mailbox.post(letter(2)), None);
        assert_eq!(mailbox.open(), vec![letter(1), letter(2)]);
        assert_eq!(mailbox.post(letter(3)), Some(letter(3)), "sent at once while it listens");
        assert!(mailbox.open().is_empty(), "nothing is sent twice");
        mailbox.close();
        assert_eq!(mailbox.post(letter(4)), None, "main went: the next page has to listen first");
        assert_eq!(mailbox.open(), vec![letter(4)]);
    }

    #[test]
    fn a_page_that_never_listens_keeps_only_the_newest_events() {
        let mut mailbox = Mailbox::default();
        for n in 0..=MAILBOX_LIMIT {
            assert_eq!(mailbox.post(letter(n)), None);
        }
        let kept = mailbox.open();
        assert_eq!(kept.len(), MAILBOX_LIMIT);
        assert_eq!(kept.first(), Some(&letter(1)), "the oldest went");
        assert_eq!(kept.last(), Some(&letter(MAILBOX_LIMIT)));
    }

    #[test]
    fn another_window_may_only_ask_main_for_the_pages_its_buttons_lead_to() {
        for page in ["downloads", "library", "cloud-save"] {
            assert_eq!(navigable(page).ok(), Some(page));
        }
        for refused in ["", "settings", "network", "cloud", "Downloads", "downloads ", "../downloads"] {
            assert!(navigable(refused).is_err(), "{refused:?}");
        }
    }
}
