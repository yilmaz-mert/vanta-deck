//! Deep sleep (0.2.4): `main` hidden in the tray for long, or hidden when a
//! game starts, is closed, and its WebView2 processes with it. The next
//! `shell::show_main` builds it again where it was, on the page it was on.
//!
//! # Interface
//! - [`init`] — call once from `setup`, after the bus: follows game starts.
//! - [`hidden`] / [`shown`] — `shell::set_shown` says when `main` goes to the
//!   tray and when it comes back. Minimizing is neither: the taskbar button
//!   stays, so does the window.
//! - [`on_window_event`] — remembers `main`'s place while it is neither
//!   maximized nor minimized: a maximized window comes back maximized, and
//!   its old size is there when it is restored.
//! - [`waking`] — `shell` asks it when it builds `main`: what the sleeping
//!   one left (`None`: none slept).
//! - [`put_back`] — puts a new `main` where the old one was, before it shows.
//! - What happens while it sleeps is kept by `away_log`, opened here.
//! - Command `main_sleep_answer` (`main` only): the page's answer to
//!   [`MAY_SLEEP_EVENT`].
//!
//! `main` sleeps only when ([`may_sleep`]) it is hidden to the tray, the
//! opening animation is over, nothing but a game goes on (`Busy`: a game is
//! the very reason to sleep), no
//! download or install runs (`tray`), and its page agrees within
//! [`ANSWER_WAIT`]: it refuses while a dialog, the Settings window, the sleep
//! countdown or a download's confirmation is open. Refused after the wait, it
//! asks again every [`RETRY_AFTER`] while `main` stays hidden (not once it
//! sleeps: a game may put it to sleep first). A game start
//! asks once, at once; the wait goes on regardless.

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use serde_json::Value;
use tauri::{AppHandle, Emitter, Manager, PhysicalPosition, PhysicalSize, State, WebviewWindow, Window, WindowEvent};
use tokio::sync::broadcast::error::RecvError;
use tokio::sync::oneshot;

use super::away_log;
use super::busy::{Busy, BusyKind};
use super::error::{AppError, AppResult};
use super::event_bus::{DomainEvent, EventBus};
use super::shell::{self, MAIN_WINDOW};
use super::splash::SPLASH_WINDOW;
use super::tray;

/// Asks `main`'s page whether it may close now. Mirrored in `src/lib/tauri.ts`.
pub const MAY_SLEEP_EVENT: &str = "vanta://may-sleep";
/// Hidden this long with nothing going on, `main` sleeps.
const SLEEP_AFTER: Duration = Duration::from_secs(20 * 60);
/// Refused, it asks again after this long.
const RETRY_AFTER: Duration = Duration::from_secs(5 * 60);
/// The page says nothing in this time: it stays.
const ANSWER_WAIT: Duration = Duration::from_secs(2);
/// What a page may leave for the next one; the notice history is far smaller.
const LEFT_LIMIT: usize = 256 * 1024;

/// What has to hold for `main` to sleep.
#[derive(Debug, Clone, Copy, Default)]
struct Gates {
    /// It exists and is hidden to the tray (not minimized: that keeps the taskbar button).
    hidden: bool,
    splash_over: bool,
    /// Something other than a game or a film goes on (`Busy`, [`keeps_awake`]).
    busy: bool,
    /// A download or an install runs (`tray`).
    working: bool,
}

fn may_sleep(g: Gates) -> bool {
    g.hidden && g.splash_over && !g.busy && !g.working
}

/// Whether this work keeps `main` awake: all of it but a running game or film.
fn keeps_awake(kind: BusyKind) -> bool {
    !kind.fills_the_screen()
}

/// A window's place in physical pixels: outer position, inner size.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Rect {
    x: i32,
    y: i32,
    width: u32,
    height: u32,
}

/// Where `main` was when it slept.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Geometry {
    /// Its place when not maximized; `None`: never seen, the config's centre then.
    normal: Option<Rect>,
    maximized: bool,
}

/// The last place `main` had while neither maximized nor minimized.
#[derive(Debug, Default)]
struct Place {
    normal: Option<Rect>,
}

impl Place {
    fn note(&mut self, rect: Rect, maximized: bool, minimized: bool) {
        if !maximized && !minimized && rect.width > 0 && rect.height > 0 {
            self.normal = Some(rect);
        }
    }

    /// Where it is now, `now` read as it closes.
    fn leave(&self, now: Rect, maximized: bool) -> Geometry {
        let normal = if maximized || now.width == 0 || now.height == 0 { self.normal } else { Some(now) };
        Geometry { normal, maximized }
    }
}

/// What a sleeping `main` left for the next one.
pub struct Left {
    geometry: Geometry,
    /// The page's own snapshot (its page, open game, notice history); handed back unread.
    page: Value,
}

impl Left {
    pub fn page(&self) -> &Value {
        &self.page
    }
}

#[derive(Default)]
pub struct MainSleep {
    /// Grows each time `main` is shown or hidden: a wait that finds another
    /// number leaves it to the next one.
    turns: AtomicU64,
    /// Asking the page or closing: one at a time.
    trying: AtomicBool,
    answer: Mutex<Option<oneshot::Sender<Option<Value>>>>,
    place: Mutex<Place>,
    left: Mutex<Option<Left>>,
}

impl MainSleep {
    fn place(&self) -> MutexGuard<'_, Place> {
        self.place.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn left(&self) -> MutexGuard<'_, Option<Left>> {
        self.left.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// Why `main` is asked to sleep, for the log.
#[derive(Debug, Clone, Copy)]
enum Why {
    Unused,
    Game,
}

pub fn init(app: &AppHandle, bus: &EventBus) {
    app.manage(MainSleep::default());
    let (app, mut rx) = (app.clone(), bus.subscribe());
    tauri::async_runtime::spawn(async move {
        loop {
            match rx.recv().await {
                Ok(DomainEvent::GameLaunched { .. }) => {
                    let turn = app.state::<MainSleep>().turns.load(Ordering::SeqCst);
                    try_sleep(&app, turn, Why::Game).await;
                }
                Ok(_) => {}
                Err(RecvError::Lagged(skipped)) => tracing::warn!(skipped, "main sleep listener lagged"),
                Err(RecvError::Closed) => break,
            }
        }
    });
}

/// `main` went to the tray: it sleeps after [`SLEEP_AFTER`] unless it comes back.
pub fn hidden(app: &AppHandle) {
    let Some(state) = app.try_state::<MainSleep>() else { return };
    let turn = state.turns.fetch_add(1, Ordering::SeqCst) + 1;
    wait_then_try(app, turn, sleep_after());
}

/// `main` is seen again: whoever waited to close it leaves it.
pub fn shown(app: &AppHandle) {
    if let Some(state) = app.try_state::<MainSleep>() {
        state.turns.fetch_add(1, Ordering::SeqCst);
    }
}

fn wait_then_try(app: &AppHandle, turn: u64, after: Duration) {
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(after).await;
        if app.state::<MainSleep>().turns.load(Ordering::SeqCst) != turn {
            return;
        }
        // Asleep already (a game came first) or gone: nothing left to wait for.
        let still_there = app.get_webview_window(MAIN_WINDOW).is_some();
        if !try_sleep(&app, turn, Why::Unused).await && still_there && app.state::<MainSleep>().turns.load(Ordering::SeqCst) == turn {
            wait_then_try(&app, turn, retry_after());
        }
    });
}

/// `VANTA_MAIN_SLEEP_SECS` shortens the wait in a development build, to try it.
fn sleep_after() -> Duration {
    #[cfg(debug_assertions)]
    if let Some(secs) = std::env::var("VANTA_MAIN_SLEEP_SECS").ok().and_then(|v| v.trim().parse::<u64>().ok()) {
        return Duration::from_secs(secs.max(5));
    }
    SLEEP_AFTER
}

fn retry_after() -> Duration {
    RETRY_AFTER.min(sleep_after())
}

async fn try_sleep(app: &AppHandle, turn: u64, why: Why) -> bool {
    let state = app.state::<MainSleep>();
    if state.trying.swap(true, Ordering::SeqCst) {
        return false;
    }
    let slept = attempt(app, turn, why).await;
    state.trying.store(false, Ordering::SeqCst);
    slept
}

async fn attempt(app: &AppHandle, turn: u64, why: Why) -> bool {
    // Read here, not on the main thread: a module's answer may take its own lock.
    let busy = app.state::<Busy>().current().iter().any(|item| keeps_awake(item.kind));
    let working = tray::working(app);
    let Some(window) = on_main(app, window_gates).await else { return false };
    let gates = Gates { busy, working, ..window };
    if !may_sleep(gates) {
        tracing::debug!(?gates, ?why, "main stays awake");
        return false;
    }
    if !shell::main_listens(app) {
        return false;
    }
    let (tx, rx) = oneshot::channel();
    *app.state::<MainSleep>().answer.lock().unwrap_or_else(PoisonError::into_inner) = Some(tx);
    if let Err(err) = app.emit_to(MAIN_WINDOW, MAY_SLEEP_EVENT, ()) {
        tracing::warn!(error = %err, "could not ask the main window whether it may sleep");
        return false;
    }
    let page = match tokio::time::timeout(ANSWER_WAIT, rx).await {
        Ok(Ok(Some(page))) => page,
        Ok(Ok(None)) => {
            tracing::debug!(?why, "the main window's page wants to stay");
            return false;
        }
        _ => {
            tracing::debug!(?why, "the main window's page did not answer; it stays");
            return false;
        }
    };
    on_main(app, move |app| close(app, turn, page, why)).await.unwrap_or(false)
}

/// Runs `job` on the main thread (windows are asked there) and hands back its result.
async fn on_main<T: Send + 'static>(app: &AppHandle, job: impl FnOnce(&AppHandle) -> T + Send + 'static) -> Option<T> {
    let (tx, rx) = oneshot::channel();
    let handle = app.clone();
    let asked = app.run_on_main_thread(move || {
        // Nobody waits any more only if the app is going.
        let _ = tx.send(job(&handle));
    });
    if let Err(err) = asked {
        tracing::warn!(error = %err, "could not reach the main thread");
        return None;
    }
    rx.await.ok()
}

fn window_gates(app: &AppHandle) -> Gates {
    let hidden = app.get_webview_window(MAIN_WINDOW).is_some_and(|main| !main.is_visible().unwrap_or(true));
    Gates { hidden, splash_over: app.get_webview_window(SPLASH_WINDOW).is_none(), ..Gates::default() }
}

/// On the main thread, so no click comes in between: closes `main` unless it
/// was shown meanwhile.
fn close(app: &AppHandle, turn: u64, page: Value, why: Why) -> bool {
    let state = app.state::<MainSleep>();
    if state.turns.load(Ordering::SeqCst) != turn {
        return false;
    }
    let Some(main) = app.get_webview_window(MAIN_WINDOW) else { return false };
    if main.is_visible().unwrap_or(true) {
        return false;
    }
    let now = rect_of(main.outer_position(), main.inner_size()).unwrap_or(Rect { x: 0, y: 0, width: 0, height: 0 });
    let geometry = state.place().leave(now, main.is_maximized().unwrap_or(false));
    *state.left() = Some(Left { geometry, page });
    // What its page would have said meanwhile is kept for the next one.
    away_log::open(app);
    match main.destroy() {
        Ok(()) => {
            tracing::info!(?why, maximized = geometry.maximized, "main asleep");
            true
        }
        Err(err) => {
            tracing::warn!(error = %err, "could not close the main window to sleep");
            state.left().take();
            away_log::close(app);
            false
        }
    }
}

fn rect_of(position: tauri::Result<PhysicalPosition<i32>>, size: tauri::Result<PhysicalSize<u32>>) -> Option<Rect> {
    let (position, size) = (position.ok()?, size.ok()?);
    Some(Rect { x: position.x, y: position.y, width: size.width, height: size.height })
}

pub fn on_window_event(window: &Window, event: &WindowEvent) {
    if window.label() != MAIN_WINDOW || !matches!(event, WindowEvent::Moved(_) | WindowEvent::Resized(_)) {
        return;
    }
    let rect = rect_of(window.outer_position(), window.inner_size());
    let (Some(state), Some(rect)) = (window.try_state::<MainSleep>(), rect) else { return };
    state.place().note(rect, window.is_maximized().unwrap_or(false), window.is_minimized().unwrap_or(false));
}

/// What the sleeping `main` left, taken: the new one starts from it.
pub fn waking(app: &AppHandle) -> Option<Left> {
    app.try_state::<MainSleep>()?.left().take()
}

/// Puts a new, not yet shown `main` where the old one was. Its place only if
/// that is still on a monitor; maximizing a hidden window waits for it to show.
pub fn put_back(main: &WebviewWindow, left: &Left) {
    let Geometry { normal, maximized } = left.geometry;
    if let Some(rect) = normal {
        let (cx, cy) = (f64::from(rect.x) + f64::from(rect.width) / 2.0, f64::from(rect.y) + f64::from(rect.height) / 2.0);
        let on_screen = main.monitor_from_point(cx, cy).ok().flatten().is_some();
        let placed = main.set_size(PhysicalSize::new(rect.width, rect.height)).and_then(|()| {
            if on_screen { main.set_position(PhysicalPosition::new(rect.x, rect.y)) } else { Ok(()) }
        });
        if let Err(err) = placed {
            tracing::warn!(error = %err, "could not put the main window back in its place");
        }
    }
    if maximized && let Err(err) = main.maximize() {
        tracing::warn!(error = %err, "could not maximize the main window again");
    }
}

/// The page's answer: what it leaves for the next page (`Some`), or `None`: not now.
#[tauri::command]
pub fn main_sleep_answer(state: State<'_, MainSleep>, leaves: Option<Value>) -> AppResult<()> {
    if let Some(page) = &leaves {
        let size = serde_json::to_vec(page).map_err(|e| AppError::InvalidInput(e.to_string()))?.len();
        if size > LEFT_LIMIT {
            return Err(AppError::InvalidInput("Sayfanın bıraktığı çok büyük".into()));
        }
    }
    if let Some(answer) = state.answer.lock().unwrap_or_else(PoisonError::into_inner).take() {
        // Nobody waits any more: the answer came too late, and the page stays.
        let _ = answer.send(leaves);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const OPEN: Gates = Gates { hidden: true, splash_over: true, busy: false, working: false };

    #[test]
    fn main_sleeps_only_hidden_after_the_splash_and_with_nothing_going_on() {
        assert!(may_sleep(OPEN));
        assert!(!may_sleep(Gates { hidden: false, ..OPEN }), "shown, minimized or not there");
        assert!(!may_sleep(Gates { splash_over: false, ..OPEN }));
        assert!(!may_sleep(Gates { busy: true, ..OPEN }), "something other than a game goes on");
        assert!(!may_sleep(Gates { working: true, ..OPEN }), "a download or an install runs");
    }

    #[test]
    fn a_running_game_or_film_is_no_reason_to_stay_awake_anything_else_is() {
        assert!(!keeps_awake(BusyKind::Game) && !keeps_awake(BusyKind::Watching) && !keeps_awake(BusyKind::WatchingDownload));
        for kind in [
            BusyKind::Install,
            BusyKind::SetupWizard,
            BusyKind::GameMove,
            BusyKind::GameRemoval,
            BusyKind::Uninstaller,
            BusyKind::SaveRestore,
            BusyKind::SaveBackup,
            BusyKind::Download,
        ] {
            assert!(keeps_awake(kind), "{kind:?}");
        }
    }

    fn rect(x: i32, width: u32) -> Rect {
        Rect { x, y: 40, width, height: 800 }
    }

    #[test]
    fn a_maximized_window_keeps_the_place_it_had_before() {
        let mut place = Place::default();
        place.note(rect(100, 1280), false, false);
        place.note(rect(0, 2560), true, false);
        place.note(rect(0, 0), false, true);
        assert_eq!(place.leave(rect(0, 2560), true), Geometry { normal: Some(rect(100, 1280)), maximized: true });
    }

    #[test]
    fn a_normal_window_leaves_where_it_is_now() {
        let mut place = Place::default();
        place.note(rect(100, 1280), false, false);
        assert_eq!(place.leave(rect(300, 1400), false), Geometry { normal: Some(rect(300, 1400)), maximized: false });
        assert_eq!(place.leave(rect(0, 0), false).normal, Some(rect(100, 1280)), "no size: the last one seen");
        assert_eq!(Place::default().leave(rect(0, 2560), true).normal, None, "never seen normal: the config's centre");
    }
}
