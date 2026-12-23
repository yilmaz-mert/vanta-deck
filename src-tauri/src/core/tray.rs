//! System tray icon and the `tray-widget` mini window.
//!
//! # Interface
//! - [`init`] — call once from `setup`: builds the tray icon, its context menu
//!   and the widget state.
//! - [`toggle_widget`] — hide the widget if visible; otherwise place it in the
//!   bottom-right corner of the work area of the monitor under the mouse
//!   cursor (the "active" monitor), DPI-aware, then show + focus.
//! - The widget is only in memory while it is of use: the first click builds
//!   its window, which is shown once the page has drawn (`tray_widget_ready`,
//!   the widget's own command) or after [`READY_WAIT`]; hidden for
//!   [`UNUSED_AFTER`], the window goes again, with its WebView2 process.
//! - [`work_goes_on`] — told by whoever downloads or installs: while it does,
//!   the widget is kept ready (built hidden if need be), so a look at the
//!   progress is there at once. When the work ends, the wait starts anew.
//! - [`working`] — whether such work runs now (`main_sleep` waits for its end).
//! - [`relabel`] — the context menu in another interface language.
//! - Command `toggle_tray_widget` — the same, for the frontend.
//! - [`on_window_event`] — route every window event here; only the widget's
//!   are handled. The widget hides when it loses focus (including when `main`
//!   is focused) and on close requests.
//!
//! Re-open guard: clicking the tray icon while the widget is open blurs (and
//! hides) the widget before the click completes. The left-button *press*
//! therefore records whether the widget was open — visible, or blur-hidden
//! within [`REOPEN_GUARD`] — and the *release* closes instead of reopening.
//! Measuring at the press keeps this correct however long the button is held.

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use tauri::menu::{Menu, MenuItem, PredefinedMenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Manager, PhysicalPosition, PhysicalSize, WebviewWindow, Window, WindowEvent, Wry};
use tokio::sync::oneshot;

use super::appearance::{self, AppearanceStore, Locale, system_locale};
use super::error::AppResult;
use super::shell;
use super::timing::{self, PageMarks};

pub const WIDGET_WINDOW: &str = "tray-widget";

const TRAY_ID: &str = "vanta-tray";
const MENU_OPEN_MAIN: &str = "open-main";
const MENU_TOGGLE_WIDGET: &str = "toggle-widget";
const MENU_QUIT: &str = "quit";

/// Logical (DIP) size; must match `tray-widget` in `tauri.conf.json`.
const WIDGET_SIZE: (f64, f64) = (360.0, 470.0);
/// Logical gap between the widget and the work-area edges.
const EDGE_MARGIN: f64 = 12.0;
const REOPEN_GUARD: Duration = Duration::from_millis(200);
/// Hidden this long with nothing going on, the widget leaves memory. Short, because
/// while `main` sleeps the widget alone keeps the whole WebView2 group alive.
const UNUSED_AFTER: Duration = Duration::from_secs(5 * 60);
/// Work has to last this long before the widget is built for it; it also keeps
/// downloads resumed at the start out of the way of the main window.
const READY_AFTER: Duration = Duration::from_secs(10);
/// A new widget whose page says nothing is shown as it is after this long.
const READY_WAIT: Duration = Duration::from_secs(3);

/// A click that waits for the window: where the tray icon is (if it was
/// clicked) and where the user was.
struct Asked {
    tray_click: Option<PhysicalPosition<f64>>,
    point: Option<PhysicalPosition<f64>>,
}

#[derive(Default)]
struct WidgetState {
    last_blur_hide: Mutex<Option<Instant>>,
    /// Set on left-button press: the widget was open when the click began.
    press_found_open: AtomicBool,
    /// Its window is being built; when its page has drawn it is shown if
    /// somebody asked for it.
    building: AtomicBool,
    asked: Mutex<Option<Asked>>,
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

    /// Whether nobody used it since `uses` and nothing goes on now.
    fn unused_since(&self, uses: u64) -> bool {
        self.uses.load(Ordering::Relaxed) == uses && !self.working.load(Ordering::Relaxed)
    }

    fn mark_blur_hide(&self) {
        *self.last_blur_hide.lock().unwrap_or_else(PoisonError::into_inner) = Some(Instant::now());
    }

    fn hidden_by_blur_just_now(&self) -> bool {
        self.last_blur_hide
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .is_some_and(|at| at.elapsed() < REOPEN_GUARD)
    }
}

/// The context menu's words (the frontend's dictionaries stay in the webview).
struct MenuText {
    open: &'static str,
    widget: &'static str,
    quit: &'static str,
}

fn menu_text(locale: Locale) -> MenuText {
    match locale {
        Locale::Tr => MenuText { open: "Vanta Deck'i Aç", widget: "Mini Widget", quit: "Çıkış" },
        Locale::En => MenuText { open: "Open Vanta Deck", widget: "Mini Widget", quit: "Quit" },
    }
}

/// The items [`relabel`] changes.
struct TrayMenu {
    open: MenuItem<Wry>,
    widget: MenuItem<Wry>,
    quit: MenuItem<Wry>,
}

/// Puts the context menu into `locale`.
pub fn relabel(app: &AppHandle, locale: Locale) {
    let Some(menu) = app.try_state::<TrayMenu>() else { return };
    let text = menu_text(locale);
    for (item, label) in [(&menu.open, text.open), (&menu.widget, text.widget), (&menu.quit, text.quit)] {
        log_err("translate the tray menu", item.set_text(label));
    }
}

pub fn init(app: &AppHandle) -> tauri::Result<()> {
    app.manage(WidgetState::default());
    let text = menu_text(app.state::<AppearanceStore>().get().locale(system_locale()));

    let open = MenuItem::with_id(app, MENU_OPEN_MAIN, text.open, true, None::<&str>)?;
    let widget = MenuItem::with_id(app, MENU_TOGGLE_WIDGET, text.widget, true, None::<&str>)?;
    let separator = PredefinedMenuItem::separator(app)?;
    let quit = MenuItem::with_id(app, MENU_QUIT, text.quit, true, None::<&str>)?;
    let menu = Menu::with_items(app, &[&open, &widget, &separator, &quit])?;
    app.manage(TrayMenu { open, widget, quit });

    let mut builder = TrayIconBuilder::with_id(TRAY_ID)
        .tooltip("Vanta Deck")
        .menu(&menu)
        .show_menu_on_left_click(false)
        .on_menu_event(|app, event| match event.id().as_ref() {
            MENU_OPEN_MAIN => log_err("show main window", shell::show_main(app)),
            MENU_TOGGLE_WIDGET => log_err("toggle tray widget", toggle_widget(app)),
            MENU_QUIT => shell::request_quit(app),
            _ => {}
        })
        .on_tray_icon_event(|tray, event| {
            let TrayIconEvent::Click { button: MouseButton::Left, button_state, position, .. } = event else {
                return;
            };
            let app = tray.app_handle();
            match button_state {
                MouseButtonState::Down => remember_press(app),
                MouseButtonState::Up => log_err("toggle tray widget", on_tray_release(app, position)),
            }
        });
    if let Some(icon) = app.default_window_icon() {
        builder = builder.icon(icon.clone());
    }
    builder.build(app)?;
    Ok(())
}

pub fn toggle_widget(app: &AppHandle) -> tauri::Result<()> {
    if let Some(widget) = app.get_webview_window(WIDGET_WINDOW)
        && widget.is_visible()?
    {
        return hide_widget(app);
    }
    if app.state::<WidgetState>().hidden_by_blur_just_now() {
        return Ok(());
    }
    show_widget(app, None)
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

fn remember_press(app: &AppHandle) {
    let state = app.state::<WidgetState>();
    let visible = app
        .get_webview_window(WIDGET_WINDOW)
        .is_some_and(|w| w.is_visible().unwrap_or(false));
    state.press_found_open.store(visible || state.hidden_by_blur_just_now(), Ordering::Relaxed);
}

fn on_tray_release(app: &AppHandle, click: PhysicalPosition<f64>) -> tauri::Result<()> {
    if app.state::<WidgetState>().press_found_open.swap(false, Ordering::Relaxed) {
        // The click started on an open widget: it means "close". It may already be blur-hidden.
        return hide_widget(app);
    }
    show_widget(app, Some(click))
}

fn hide_widget(app: &AppHandle) -> tauri::Result<()> {
    match app.get_webview_window(WIDGET_WINDOW) {
        Some(widget) => {
            shell::set_shown(&widget, false)?;
            close_when_unused(app);
            Ok(())
        }
        None => Ok(()),
    }
}

/// Whether a download or an install runs. Called as often as the caller likes;
/// only a change does anything.
pub fn work_goes_on(app: &AppHandle, working: bool) {
    let Some(state) = app.try_state::<WidgetState>() else { return };
    if state.working.swap(working, Ordering::Relaxed) == working {
        return;
    }
    if !working {
        // Nobody looked while it ran either: the wait starts with its end.
        state.uses.fetch_add(1, Ordering::Relaxed);
        return close_when_unused(app);
    }
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(READY_AFTER).await;
        if app.state::<WidgetState>().working.load(Ordering::Relaxed) && app.get_webview_window(WIDGET_WINDOW).is_none() {
            build(&app);
        }
    });
}

/// Whether a download or an install runs now.
pub fn working(app: &AppHandle) -> bool {
    app.try_state::<WidgetState>().is_some_and(|s| s.working.load(Ordering::Relaxed))
}

/// Closes the hidden widget for good unless it is asked for again in time. One
/// that is still shown then was asked for again; work that goes on keeps it.
fn close_when_unused(app: &AppHandle) {
    let uses = app.state::<WidgetState>().uses.load(Ordering::Relaxed);
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(UNUSED_AFTER).await;
        let handle = app.clone();
        // On the thread that also handles the clicks: none can come in between.
        let asked = app.run_on_main_thread(move || {
            if handle.state::<WidgetState>().unused_since(uses)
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
    let state = app.state::<WidgetState>();
    state.uses.fetch_add(1, Ordering::Relaxed);
    // Where the user is now, not where the mouse went while the window was built.
    let point = tray_click.or_else(|| app.cursor_position().ok());
    let asked = Asked { tray_click, point };
    if !state.building.load(Ordering::SeqCst)
        && let Some(widget) = app.get_webview_window(WIDGET_WINDOW)
    {
        return place_and_show(app, &widget, &asked);
    }
    *state.asked() = Some(asked);
    build(app);
    Ok(())
}

/// Builds the window in the background; it is shown if it was asked for, also
/// when that happens meanwhile. One at a time.
fn build(app: &AppHandle) {
    if app.state::<WidgetState>().building.swap(true, Ordering::SeqCst) {
        return;
    }
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        let built = build_hidden(&app).await;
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
            match asked {
                Some(asked) => log_err("show the tray widget", place_and_show(&handle, &widget, &asked)),
                None => {
                    // Its page rests until somebody looks.
                    log_err("rest the tray widget", shell::set_shown(&widget, false));
                    // The work may have ended while it was built.
                    if !state.working.load(Ordering::Relaxed) {
                        close_when_unused(&handle);
                    }
                }
            }
        });
        log_err("finish the tray widget", finished);
    });
}

async fn build_hidden(app: &AppHandle) -> AppResult<WebviewWindow> {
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

/// Places the widget on the monitor the user was on, then shows and focuses it.
fn place_and_show(app: &AppHandle, widget: &WebviewWindow, asked: &Asked) -> tauri::Result<()> {
    let monitor = match asked.point {
        Some(p) => app.monitor_from_point(p.x, p.y)?,
        None => None,
    };
    match monitor.or(app.primary_monitor()?) {
        Some(monitor) => {
            let scale = monitor.scale_factor();
            let area = monitor.work_area();
            let work_area = PxRect {
                x: area.position.x,
                y: area.position.y,
                width: i32::try_from(area.size.width).unwrap_or(i32::MAX),
                height: i32::try_from(area.size.height).unwrap_or(i32::MAX),
            };
            let size = (to_physical(WIDGET_SIZE.0, scale), to_physical(WIDGET_SIZE.1, scale));
            let (x, y) = flyout_position(
                work_area,
                size,
                to_physical(EDGE_MARGIN, scale),
                // Only a tray click says where the taskbar is; the cursor could be anywhere.
                asked.tray_click.map(|p| p.y.round() as i32),
            );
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
    widget.set_focus()
}

pub fn on_window_event(window: &Window, event: &WindowEvent) {
    if window.label() != WIDGET_WINDOW {
        return;
    }
    match event {
        WindowEvent::Focused(false) if window.is_visible().unwrap_or(false) => {
            log_err("hide tray widget on blur", hide_widget(window.app_handle()));
            window.state::<WidgetState>().mark_blur_hide();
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

fn to_physical(logical: f64, scale: f64) -> i32 {
    (logical * scale).round() as i32
}

/// A rectangle in physical pixels (virtual-desktop coordinates; may be negative).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct PxRect {
    x: i32,
    y: i32,
    width: i32,
    height: i32,
}

/// Top-left corner for a `size` flyout inside `work_area`, `margin` away from
/// the right edge and from the taskbar edge.
///
/// The taskbar edge is inferred from `anchor_y` (the tray click): a click in the
/// upper half of the work area means a top taskbar, otherwise bottom. The result
/// is clamped so the flyout stays inside the work area; if it cannot fit, it is
/// pinned to the work area's top-left corner.
fn flyout_position(work_area: PxRect, size: (i32, i32), margin: i32, anchor_y: Option<i32>) -> (i32, i32) {
    let right = work_area.x + work_area.width;
    let bottom = work_area.y + work_area.height;
    let top_taskbar = anchor_y.is_some_and(|y| y < work_area.y + work_area.height / 2);

    let x = right - size.0 - margin;
    let y = if top_taskbar { work_area.y + margin } else { bottom - size.1 - margin };

    // `max` keeps min <= max so `clamp` cannot panic.
    (
        x.clamp(work_area.x, (right - size.0).max(work_area.x)),
        y.clamp(work_area.y, (bottom - size.1).max(work_area.y)),
    )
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
    fn the_widget_leaves_only_when_nobody_used_it_and_nothing_goes_on() {
        let state = WidgetState::default();
        let hidden = state.uses.load(Ordering::Relaxed);
        assert!(state.unused_since(hidden));
        state.working.store(true, Ordering::Relaxed);
        assert!(!state.unused_since(hidden), "a download keeps it ready");
        state.working.store(false, Ordering::Relaxed);
        state.uses.fetch_add(1, Ordering::Relaxed);
        assert!(!state.unused_since(hidden), "opened again, or the work just ended: somebody else waits now");
    }

    #[test]
    fn the_menu_speaks_the_interface_language() {
        assert_eq!((menu_text(Locale::Tr).open, menu_text(Locale::Tr).quit), ("Vanta Deck'i Aç", "Çıkış"));
        assert_eq!((menu_text(Locale::En).open, menu_text(Locale::En).quit), ("Open Vanta Deck", "Quit"));
    }

    const FHD: PxRect = PxRect { x: 0, y: 0, width: 1920, height: 1032 };

    #[test]
    fn bottom_right_above_taskbar_at_100_percent() {
        assert_eq!(flyout_position(FHD, (360, 440), 12, Some(1060)), (1548, 580));
    }

    #[test]
    fn scales_size_and_margin_at_150_percent() {
        let area = PxRect { x: 0, y: 0, width: 2560, height: 1392 };
        let size = (to_physical(360.0, 1.5), to_physical(440.0, 1.5));
        assert_eq!(size, (540, 660));
        assert_eq!(flyout_position(area, size, to_physical(12.0, 1.5), None), (2002, 714));
    }

    #[test]
    fn top_taskbar_places_flyout_under_it() {
        let area = PxRect { x: 0, y: 48, width: 1920, height: 1032 };
        assert_eq!(flyout_position(area, (360, 440), 12, Some(20)), (1548, 60));
    }

    #[test]
    fn secondary_monitor_left_of_primary() {
        let area = PxRect { x: -1920, y: 0, width: 1920, height: 1040 };
        assert_eq!(flyout_position(area, (360, 440), 12, Some(1060)), (-372, 588));
    }

    #[test]
    fn clamps_to_work_area_when_flyout_does_not_fit() {
        let tiny = PxRect { x: 100, y: 50, width: 300, height: 400 };
        assert_eq!(flyout_position(tiny, (360, 440), 12, None), (100, 50));
    }

    #[test]
    fn never_leaves_work_area_with_huge_margin() {
        let (x, y) = flyout_position(FHD, (360, 440), 5000, None);
        assert!((0..=1920 - 360).contains(&x));
        assert!((0..=1032 - 440).contains(&y));
    }
}
