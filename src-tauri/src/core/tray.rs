//! System tray icon and the `tray-widget` mini window.
//!
//! # Interface
//! - [`init`] — call once from `setup`: builds the tray icon, its context menu
//!   (`tray_menu`) and the widget state.
//! - [`toggle_widget`] — hide the widget if visible; otherwise place it on the
//!   monitor under the mouse cursor (the "active" monitor), in the corner of
//!   the taskbar edge that holds the icon (`tray_place`), DPI-aware, then
//!   show + focus.
//! - The widget is only in memory while it is of use: the mouse resting on the
//!   icon ([`HOVER_DWELL`]) or the first click builds its window, which is shown
//!   once it is asked for and the page has drawn (`tray_widget_ready`, the
//!   widget's own command) or after [`READY_WAIT`]; hidden for
//!   [`UNUSED_AFTER`], the window goes again, with its WebView2 process. One
//!   the mouse built and nobody opened goes after [`HOVERED_FOR`].
//! - [`open_widget`] — shows the widget, from any thread.
//! - [`work_goes_on`] — told by whoever downloads or installs: while it does
//!   and `main` is there, the widget is kept ready (built hidden if need be),
//!   so a look at the progress is there at once. When the work ends, the wait
//!   starts anew. Without `main` (asleep, or never built after a quiet start)
//!   the widget alone would hold the whole WebView2 group in memory for as long
//!   as a download takes: then it is neither built ahead nor kept.
//! - [`working`] — whether such work runs now (`main_sleep` waits for its end).
//! - Command `toggle_tray_widget` — the same, for the frontend.
//! - [`on_window_event`] — route every window event here; only the widget's
//!   are handled. The widget hides when it loses focus (including when `main`
//!   is focused) and on close requests.
//!
//! Re-open guard: clicking the tray icon while the widget is open blurs (and
//! hides) the widget before the click completes. The left-button *press*
//! therefore records whether the widget was open — visible, or hidden within
//! [`REOPEN_GUARD`], whatever hid it — and the *release* closes instead of
//! reopening. Measuring at the press keeps this correct however long the button
//! is held. The second press of a double click closes too ([`press_closes`]):
//! the first click opened the widget, or it was open and is to stay closed. Only
//! while the window is still being built for the first click there is nothing to
//! close yet: any further click then just asks again.

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Manager, PhysicalPosition, PhysicalSize, WebviewWindow, Window, WindowEvent};
use tokio::sync::oneshot;

use super::appearance::{self, AppearanceStore, system_locale};
use super::error::AppResult;
use super::event_bus::{DomainEvent, EventBus};
use super::shell::{self, MAIN_WINDOW};
use super::timing::{self, PageMarks};
use super::tray_menu::{self, MENU_OPEN_MAIN, MENU_PLAY, MENU_QUIT, MENU_TOGGLE_WIDGET, Ongoing, TRAY_ID};
use super::tray_place::{self, PxRect, Screen, to_physical};

pub const WIDGET_WINDOW: &str = "tray-widget";

/// Logical (DIP) size; must match `tray-widget` in `tauri.conf.json`.
const WIDGET_SIZE: (f64, f64) = (360.0, 470.0);
/// Logical gap between the widget and the work-area edges.
const EDGE_MARGIN: f64 = 12.0;
const REOPEN_GUARD: Duration = Duration::from_millis(200);
/// Hidden this long with nothing going on, the widget leaves memory. Short, because
/// while `main` sleeps the widget alone keeps the whole WebView2 group alive.
const UNUSED_AFTER: Duration = Duration::from_secs(5 * 60);
/// The mouse stays this long on the icon before the widget is built for it:
/// passing over it costs nothing.
const HOVER_DWELL: Duration = Duration::from_millis(100);
/// Built for the mouse and never opened, the widget leaves after this long.
const HOVERED_FOR: Duration = Duration::from_secs(30);
/// Work has to last this long before the widget is built for it; it also keeps
/// downloads resumed at the start out of the way of the main window.
const READY_AFTER: Duration = Duration::from_secs(10);
/// A new widget whose page says nothing is shown as it is after this long.
const READY_WAIT: Duration = Duration::from_secs(3);

/// Why the widget's window was built.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum BuiltFor {
    Mouse,
    Click,
    Work,
}

impl BuiltFor {
    /// For the log.
    fn word(self) -> &'static str {
        match self {
            Self::Mouse => "mouse",
            Self::Click => "click",
            Self::Work => "work",
        }
    }

    /// How long it stays when nobody opens it.
    fn kept_unopened(self) -> Duration {
        if self == Self::Mouse { HOVERED_FOR } else { UNUSED_AFTER }
    }
}

/// A click that waits for the window: on the tray icon itself or not, where
/// the user was, and where the icon is.
struct Asked {
    tray_click: Option<PhysicalPosition<f64>>,
    point: Option<PhysicalPosition<f64>>,
    icon: Option<PxRect>,
    at: Instant,
}

#[derive(Default)]
struct WidgetState {
    hidden_at: Mutex<Option<Instant>>,
    /// Set on left-button press: letting go closes the widget.
    release_closes: AtomicBool,
    /// Its window is being built; when its page has drawn it is shown if
    /// somebody asked for it.
    building: AtomicBool,
    asked: Mutex<Option<Asked>>,
    /// The window there is has not been shown yet, and why it was built.
    unopened: Mutex<Option<BuiltFor>>,
    /// The mouse came to the icon; whether it stays is looked at soon.
    hovering: AtomicBool,
    /// A download or an install runs.
    working: AtomicBool,
    /// Where the page of the window being built says that it has drawn.
    drawn: Mutex<Option<oneshot::Sender<PageMarks>>>,
    /// Grows each time the widget is asked for and when work ends: whoever
    /// waited to close it finds another number and leaves it to the next one.
    uses: AtomicU64,
}

impl WidgetState {
    fn asked(&self) -> MutexGuard<'_, Option<Asked>> {
        self.asked.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn unopened(&self) -> MutexGuard<'_, Option<BuiltFor>> {
        self.unopened.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Whether it is kept ready without being used: for work, but only beside
    /// `main`, whose WebView2 processes it shares then.
    fn kept_ready(&self, main_there: bool) -> bool {
        main_there && self.working.load(Ordering::Relaxed)
    }

    /// Whether nobody used it since `uses` and nothing keeps it ready.
    fn unused_since(&self, uses: u64, main_there: bool) -> bool {
        self.uses.load(Ordering::Relaxed) == uses && !self.kept_ready(main_there)
    }

    fn mark_hidden(&self) {
        *self.hidden_at.lock().unwrap_or_else(PoisonError::into_inner) = Some(Instant::now());
    }

    fn hidden_for(&self) -> Option<Duration> {
        self.hidden_at.lock().unwrap_or_else(PoisonError::into_inner).map(|at| at.elapsed())
    }
}

/// Whether it was hidden only now: whoever asks for it means the widget they
/// still saw.
fn just_hidden(hidden_for: Option<Duration>) -> bool {
    hidden_for.is_some_and(|time| time < REOPEN_GUARD)
}

/// Whether letting go of this press closes the widget instead of opening it.
/// `double`: Windows calls it the second press of a double click. `awaited`: an
/// earlier click still waits for the window, so the user has seen nothing yet.
fn press_closes(double: bool, awaited: bool, visible: bool, hidden_for: Option<Duration>) -> bool {
    !awaited && (double || visible || just_hidden(hidden_for))
}

pub fn init(app: &AppHandle) -> tauri::Result<()> {
    app.manage(WidgetState::default());
    let locale = app.state::<AppearanceStore>().get().locale(system_locale());
    let menu = tray_menu::build(app, locale)?;

    let mut builder = TrayIconBuilder::with_id(TRAY_ID)
        // Kept by the icon, also when there is no taskbar yet to show it on.
        .tooltip(tray_menu::APP)
        .menu(&menu)
        .show_menu_on_left_click(false)
        .on_menu_event(|app, event| match event.id().as_ref() {
            MENU_PLAY => {
                if let Some(game_id) = tray_menu::last_game_id(app) {
                    app.state::<EventBus>().publish(DomainEvent::GameLaunchRequested { game_id });
                }
            }
            MENU_OPEN_MAIN => log_err("show main window", shell::show_main(app)),
            MENU_TOGGLE_WIDGET => log_err("toggle tray widget", toggle_widget(app)),
            MENU_QUIT => shell::request_quit(app),
            _ => {}
        })
        .on_tray_icon_event(|tray, event| {
            let app = tray.app_handle();
            match event {
                // Not `Leave`: Windows tells nothing of a mouse that only passed, and the next visit then begins with `Move`.
                TrayIconEvent::Enter { rect, .. } | TrayIconEvent::Move { rect, .. } => mouse_on_icon(app, rect_px(rect)),
                TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Down, .. } => remember_press(app, false),
                // Windows sends this in place of the second press; its release is an ordinary one.
                TrayIconEvent::DoubleClick { button: MouseButton::Left, .. } => remember_press(app, true),
                TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, position, .. } => {
                    log_err("toggle tray widget", on_tray_release(app, position));
                }
                _ => {}
            }
        });
    if let Some(icon) = app.default_window_icon() {
        builder = builder.icon(icon.clone());
    }
    builder.build(app)?;
    // The tooltip, and what the modules had to say before the icon was there.
    tray_menu::relabel(app, locale);
    Ok(())
}

pub fn toggle_widget(app: &AppHandle) -> tauri::Result<()> {
    if let Some(widget) = app.get_webview_window(WIDGET_WINDOW)
        && widget.is_visible()?
    {
        return hide_widget(app);
    }
    // A held Esc asks again after the first one has hidden it.
    if just_hidden(app.state::<WidgetState>().hidden_for()) {
        return Ok(());
    }
    show_widget(app, None)
}

pub fn open_widget(app: &AppHandle) {
    let handle = app.clone();
    let asked = app.run_on_main_thread(move || log_err("open the tray widget", show_widget(&handle, None)));
    log_err("open the tray widget", asked);
}

#[tauri::command]
pub fn toggle_tray_widget(app: AppHandle) -> AppResult<()> {
    Ok(toggle_widget(&app)?)
}

/// The widget's page has drawn what it shows: no empty window is seen.
/// `marks`: when it got where, for the log.
#[tauri::command]
pub fn tray_widget_ready(app: AppHandle, marks: Option<PageMarks>) {
    let marks = marks.unwrap_or_default();
    let waiting = app.state::<WidgetState>().drawn.lock().unwrap_or_else(PoisonError::into_inner).take();
    if let Some(drawn) = waiting
        && let Err(PageMarks { script, commit, data, sent }) = drawn.send(marks)
    {
        // Nobody waits any more: the window was shown without the answer.
        tracing::info!(script_ms = script, commit_ms = commit, data_ms = data, sent_ms = sent, "tray widget's page drawn late");
    }
}

fn main_there(app: &AppHandle) -> bool {
    app.get_webview_window(MAIN_WINDOW).is_some()
}

/// The mouse is on the icon: when it is still there after [`HOVER_DWELL`], the
/// widget is built out of sight, so that a click finds it ready.
fn mouse_on_icon(app: &AppHandle, icon: PxRect) {
    let state = app.state::<WidgetState>();
    let there = |app: &AppHandle| app.get_webview_window(WIDGET_WINDOW).is_some();
    if state.building.load(Ordering::SeqCst) || there(app) || state.hovering.swap(true, Ordering::SeqCst) {
        return;
    }
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(HOVER_DWELL).await;
        let handle = app.clone();
        let looked = app.run_on_main_thread(move || {
            handle.state::<WidgetState>().hovering.store(false, Ordering::SeqCst);
            let resting = handle.cursor_position().is_ok_and(|p| icon.contains(p.x, p.y));
            if resting && !there(&handle) {
                build(&handle, BuiltFor::Mouse);
            }
        });
        if looked.is_err() {
            app.state::<WidgetState>().hovering.store(false, Ordering::SeqCst);
        }
        log_err("look whether the mouse stays on the tray icon", looked);
    });
}

fn remember_press(app: &AppHandle, double: bool) {
    let state = app.state::<WidgetState>();
    let visible = app
        .get_webview_window(WIDGET_WINDOW)
        .is_some_and(|w| w.is_visible().unwrap_or(false));
    let awaited = state.asked().is_some();
    state.release_closes.store(press_closes(double, awaited, visible, state.hidden_for()), Ordering::Relaxed);
}

fn on_tray_release(app: &AppHandle, click: PhysicalPosition<f64>) -> tauri::Result<()> {
    if app.state::<WidgetState>().release_closes.swap(false, Ordering::Relaxed) {
        // It may already be hidden: the press itself took the focus from it.
        return hide_widget(app);
    }
    show_widget(app, Some(click))
}

fn hide_widget(app: &AppHandle) -> tauri::Result<()> {
    let Some(widget) = app.get_webview_window(WIDGET_WINDOW) else { return Ok(()) };
    // Hidden already, or not drawn yet: putting that page to rest would keep it from drawing.
    if !widget.is_visible().unwrap_or(true) {
        return Ok(());
    }
    app.state::<WidgetState>().mark_hidden();
    shell::set_shown(&widget, false)?;
    close_when_unused(app, UNUSED_AFTER);
    Ok(())
}

/// The download or install that runs now, for the tooltip and for keeping the
/// widget ready. Called as often as the caller likes; only a change does anything.
pub fn work_goes_on(app: &AppHandle, work: Option<Ongoing>) {
    tray_menu::work(app, work);
    let Some(state) = app.try_state::<WidgetState>() else { return };
    let working = work.is_some();
    if state.working.swap(working, Ordering::Relaxed) == working {
        return;
    }
    if !working {
        // Nobody looked while it ran either: the wait starts with its end.
        state.uses.fetch_add(1, Ordering::Relaxed);
        return close_when_unused(app, UNUSED_AFTER);
    }
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(READY_AFTER).await;
        if app.state::<WidgetState>().kept_ready(main_there(&app)) && app.get_webview_window(WIDGET_WINDOW).is_none() {
            build(&app, BuiltFor::Work);
        }
    });
}

/// Whether a download or an install runs now.
pub fn working(app: &AppHandle) -> bool {
    app.try_state::<WidgetState>().is_some_and(|s| s.working.load(Ordering::Relaxed))
}

/// Closes the hidden widget for good unless it is asked for again within
/// `after`. One that is still shown then was asked for again; work that goes on
/// keeps it, as long as `main` is there.
fn close_when_unused(app: &AppHandle, after: Duration) {
    let uses = app.state::<WidgetState>().uses.load(Ordering::Relaxed);
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(after).await;
        let handle = app.clone();
        // On the thread that also handles the clicks: none can come in between.
        let asked = app.run_on_main_thread(move || {
            if handle.state::<WidgetState>().unused_since(uses, main_there(&handle))
                && let Some(widget) = handle.get_webview_window(WIDGET_WINDOW)
                && !widget.is_visible().unwrap_or(false)
            {
                tracing::debug!("the tray widget was not used: closing its window");
                log_err("close the unused tray widget", widget.destroy());
            }
        });
        log_err("close the unused tray widget", asked);
    });
}

/// Shows the widget, building it first when it is not in memory.
fn show_widget(app: &AppHandle, tray_click: Option<PhysicalPosition<f64>>) -> tauri::Result<()> {
    let at = Instant::now();
    let state = app.state::<WidgetState>();
    state.uses.fetch_add(1, Ordering::Relaxed);
    // Where the user is now, not where the mouse went while the window was built.
    let point = tray_click.or_else(|| app.cursor_position().ok());
    let asked = Asked { tray_click, point, icon: icon_rect(app), at };
    if !state.building.load(Ordering::SeqCst)
        && let Some(widget) = app.get_webview_window(WIDGET_WINDOW)
    {
        return place_and_show(app, &widget, &asked);
    }
    *state.asked() = Some(asked);
    build(app, BuiltFor::Click);
    Ok(())
}

/// Builds the window in the background; it is shown if it was asked for, also
/// when that happens meanwhile. One at a time.
fn build(app: &AppHandle, why: BuiltFor) {
    if app.state::<WidgetState>().building.swap(true, Ordering::SeqCst) {
        return;
    }
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        let built = build_hidden(&app, why).await;
        if let Err(err) = &built {
            tracing::warn!(error = %err, "could not build the tray widget");
        }
        let handle = app.clone();
        // On the thread that also handles the clicks: none is lost in between.
        let finished = app.run_on_main_thread(move || {
            let state = handle.state::<WidgetState>();
            state.building.store(false, Ordering::SeqCst);
            let asked = state.asked().take();
            let Ok(widget) = built else { return };
            *state.unopened() = Some(why);
            match asked {
                Some(asked) => log_err("show the tray widget", place_and_show(&handle, &widget, &asked)),
                None => {
                    // Its page rests until somebody looks.
                    log_err("rest the tray widget", shell::set_shown(&widget, false));
                    close_when_unused(&handle, why.kept_unopened());
                }
            }
        });
        log_err("finish the tray widget", finished);
    });
}

async fn build_hidden(app: &AppHandle, why: BuiltFor) -> AppResult<WebviewWindow> {
    let started = Instant::now();
    let (drawn, seen) = oneshot::channel();
    *app.state::<WidgetState>().drawn.lock().unwrap_or_else(PoisonError::into_inner) = Some(drawn);
    let handle = app.clone();
    let widget = tauri::async_runtime::spawn_blocking(move || appearance::create_widget(&handle)).await??;
    let built = started.elapsed();
    let marks = tokio::time::timeout(READY_WAIT, seen).await;
    if marks.is_err() {
        tracing::warn!("the tray widget's page did not answer in time; taking it as it is");
    }
    let PageMarks { script, commit, data, sent } = marks.ok().and_then(Result::ok).unwrap_or_default();
    tracing::info!(
        built_for = why.word(),
        window_ms = timing::ms(built),
        drawn_ms = timing::ms(started.elapsed()),
        script_ms = script,
        commit_ms = commit,
        data_ms = data,
        sent_ms = sent,
        "tray widget built"
    );
    Ok(widget)
}

fn px_rect(position: PhysicalPosition<i32>, size: PhysicalSize<u32>) -> PxRect {
    let px = |length: u32| i32::try_from(length).unwrap_or(i32::MAX);
    PxRect { x: position.x, y: position.y, width: px(size.width), height: px(size.height) }
}

/// The icon's rectangle is in physical pixels already: the scale changes nothing.
fn rect_px(rect: tauri::Rect) -> PxRect {
    px_rect(rect.position.to_physical(1.0), rect.size.to_physical(1.0))
}

/// Where the tray icon is; `None`: Windows does not say.
fn icon_rect(app: &AppHandle) -> Option<PxRect> {
    let rect = rect_px(app.tray_by_id(TRAY_ID)?.rect().ok().flatten()?);
    (rect.width > 0 && rect.height > 0).then_some(rect)
}

/// Places the widget on the monitor the user was on, then shows and focuses it.
fn place_and_show(app: &AppHandle, widget: &WebviewWindow, asked: &Asked) -> tauri::Result<()> {
    let monitor = match asked.point {
        Some(p) => app.monitor_from_point(p.x, p.y)?,
        None => None,
    };
    match monitor.or(app.primary_monitor()?) {
        Some(monitor) => {
            let scale = monitor.scale_factor();
            let screen = Screen {
                bounds: px_rect(*monitor.position(), *monitor.size()),
                work: px_rect(monitor.work_area().position, monitor.work_area().size),
                taskbar: to_physical(tray_place::TASKBAR, scale),
            };
            let size = (to_physical(WIDGET_SIZE.0, scale), to_physical(WIDGET_SIZE.1, scale));
            // Only a click on the icon says anything about the taskbar; the cursor could be anywhere.
            let click_y = asked.tray_click.map(|p| p.y.round() as i32);
            let (x, y) = tray_place::panel_position(screen, size, to_physical(EDGE_MARGIN, scale), asked.icon, click_y);
            // Position first so a DPI change on monitor switch happens before sizing,
            // then pin the physical size for the target monitor and re-assert the position.
            let position = PhysicalPosition::new(x, y);
            widget.set_position(position)?;
            widget.set_size(PhysicalSize::new(size.0.max(1) as u32, size.1.max(1) as u32))?;
            widget.set_position(position)?;
        }
        None => widget.center()?,
    }

    shell::set_shown(widget, true)?;
    if let Some(built_for) = app.state::<WidgetState>().unopened().take() {
        tracing::info!(built_for = built_for.word(), click_to_show_ms = timing::ms(asked.at.elapsed()), "tray widget opened for the first time");
    }
    widget.set_focus()
}

pub fn on_window_event(window: &Window, event: &WindowEvent) {
    if window.label() != WIDGET_WINDOW {
        return;
    }
    match event {
        WindowEvent::Focused(false) if window.is_visible().unwrap_or(false) => {
            log_err("hide tray widget on blur", hide_widget(window.app_handle()));
        }
        WindowEvent::CloseRequested { api, .. } => {
            api.prevent_close();
            log_err("hide tray widget on close", hide_widget(window.app_handle()));
        }
        _ => {}
    }
}

fn log_err(action: &str, result: tauri::Result<()>) {
    if let Err(err) = result {
        tracing::warn!(error = %err, action, "tray action failed");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The widget's torrent permissions are exactly: read the list and the
    /// install running now (its window is built on the first click, so the
    /// events before that are lost on it), pause or resume everything. Nothing
    /// that adds, removes, inspects, installs or configures.
    #[test]
    fn the_tray_widget_gets_only_the_read_only_and_bulk_torrent_permissions() -> Result<(), serde_json::Error> {
        let capability: serde_json::Value = serde_json::from_str(include_str!("../../capabilities/tray-widget.json"))?;
        let permissions: Vec<&str> =
            capability["permissions"].as_array().map(|p| p.iter().filter_map(serde_json::Value::as_str).collect()).unwrap_or_default();
        let torrent: Vec<&str> = permissions.iter().copied().filter(|p| p.contains("torrent")).collect();
        assert_eq!(torrent, ["allow-torrent-list", "allow-torrent-install-status", "allow-torrent-pause-all", "allow-torrent-resume-all"]);
        assert!(!permissions.iter().any(|p| p.contains("catalog")), "no catalog command either");
        assert!(!permissions.iter().any(|p| p.starts_with("allow-library-")), "no game extras, links, screenshots or moving games");
        let network: Vec<&str> = permissions.iter().copied().filter(|p| p.starts_with("allow-network-")).collect();
        assert_eq!(network, ["allow-network-service-status"], "one read-only word: no DNS, and nothing that starts, stops or sets up the DPI engine");
        assert!(!permissions.iter().any(|p| p.starts_with("allow-hardware-")), "no fan control and no service installation");
        let automation: Vec<&str> = permissions.iter().copied().filter(|p| p.starts_with("allow-automation-")).collect();
        assert_eq!(automation, ["allow-automation-game-mode", "allow-automation-set-game-mode"], "game mode on or off (Step 16.16): no settings, no rules");
        assert!(!permissions.iter().any(|p| p.contains("quit")), "quitting is the tray menu's, in Rust");
        for unused in ["allow-app-info", "allow-core-status", "allow-steamgriddb-key-status"] {
            assert!(!permissions.contains(&unused), "{unused}: the widget shows nothing of it");
        }
        assert_eq!(capability["windows"], serde_json::json!(["tray-widget"]));
        Ok(())
    }

    #[test]
    fn the_widget_leaves_only_when_nobody_used_it_and_no_work_keeps_it_beside_main() {
        let state = WidgetState::default();
        let hidden = state.uses.load(Ordering::Relaxed);
        assert!(state.unused_since(hidden, true) && state.unused_since(hidden, false));
        assert!(!state.kept_ready(true), "nothing goes on");
        state.working.store(true, Ordering::Relaxed);
        assert!(state.kept_ready(true) && !state.unused_since(hidden, true), "a download keeps it ready");
        assert!(!state.kept_ready(false) && state.unused_since(hidden, false), "without main it is neither built ahead nor kept");
        state.working.store(false, Ordering::Relaxed);
        state.uses.fetch_add(1, Ordering::Relaxed);
        for main_there in [true, false] {
            assert!(!state.unused_since(hidden, main_there), "opened again, or the work just ended: somebody else waits now");
        }
    }

    #[test]
    fn a_widget_only_the_mouse_asked_for_leaves_soon() {
        assert_eq!(BuiltFor::Mouse.kept_unopened(), HOVERED_FOR);
        for why in [BuiltFor::Click, BuiltFor::Work] {
            assert_eq!(why.kept_unopened(), UNUSED_AFTER, "{why:?}");
        }
    }

    /// The widget as clicks on the icon see it, on a clock of milliseconds.
    #[derive(Default)]
    struct Clicked {
        /// Its window is not there yet, and whether a click waits for it.
        building: bool,
        asked: bool,
        open: bool,
        hidden_at: Option<u64>,
        closes: bool,
    }

    impl Clicked {
        fn hide(&mut self, now: u64) {
            if std::mem::take(&mut self.open) {
                self.hidden_at = Some(now);
            }
        }

        fn since_hidden(&self, now: u64) -> Option<Duration> {
            self.hidden_at.map(|at| Duration::from_millis(now - at))
        }

        /// `blurs`: the press reaches the widget as a lost focus first.
        fn press(&mut self, now: u64, double: bool, blurs: bool) {
            if blurs {
                self.hide(now);
            }
            self.closes = press_closes(double, self.asked, self.open, self.since_hidden(now));
        }

        fn release(&mut self, now: u64) -> bool {
            if std::mem::take(&mut self.closes) {
                self.hide(now);
            } else if self.building {
                self.asked = true;
            } else {
                self.open = true;
            }
            self.open
        }

        fn built(&mut self) -> bool {
            self.building = false;
            self.open = std::mem::take(&mut self.asked);
            self.open
        }
    }

    #[test]
    fn clicking_again_while_the_window_is_built_does_not_call_it_off() {
        for double in [false, true] {
            let mut widget = Clicked { building: true, ..Clicked::default() };
            widget.press(0, false, false);
            assert!(!widget.release(80), "nothing to see yet");
            widget.press(300, double, false);
            assert!(!widget.release(380));
            assert!(widget.built(), "double: {double}");
            widget.press(5_000, false, true);
            assert!(!widget.release(5_080), "closes as ever");
        }
        // The window comes while the second press is held: it stays.
        let mut widget = Clicked { building: true, ..Clicked::default() };
        widget.press(0, false, false);
        widget.release(80);
        widget.press(300, true, false);
        assert!(widget.built() && widget.release(380));
        // It came before that press: the double click closes what it opened.
        let mut widget = Clicked { building: true, ..Clicked::default() };
        widget.press(0, false, false);
        widget.release(80);
        assert!(widget.built());
        widget.press(300, true, true);
        assert!(!widget.release(380));
    }

    #[test]
    fn one_click_opens_the_next_closes_however_quick_it_is() {
        for blurs in [false, true] {
            let mut widget = Clicked::default();
            widget.press(0, false, blurs);
            assert!(widget.release(80));
            // Within Windows' double-click time (500 ms) the second press is a double click.
            widget.press(200, true, blurs);
            assert!(!widget.release(280), "a quick second click");
            widget.press(2_000, false, blurs);
            assert!(widget.release(2_080));
            widget.press(9_000, false, blurs);
            assert!(!widget.release(11_000), "a slow one, held long");
        }
    }

    #[test]
    fn a_double_click_on_an_open_widget_leaves_it_closed() {
        for blurs in [false, true] {
            let mut widget = Clicked { open: true, ..Clicked::default() };
            widget.press(0, false, blurs);
            assert!(!widget.release(60));
            widget.press(450, true, blurs);
            assert!(!widget.release(500), "even long after the guard");
        }
    }

    #[test]
    fn whatever_hid_it_only_now_it_is_not_opened_again_at_once() {
        assert!(just_hidden(Some(Duration::from_millis(30))), "a held Esc");
        assert!(!just_hidden(Some(REOPEN_GUARD)));
        assert!(!just_hidden(None), "never hidden yet");
    }
}
