//! Automation engine: "when this happens, do that" rules over the event bus.
//!
//! # Interface
//! - [`init`] manages the [`Automation`] state the `commands` use (`busy` tells
//!   it what must not be slept into), puts back a
//!   power plan a crash left switched, and starts listening to
//!   `GameLaunched` / `GameExited` / `NeverStarted` / `SaveSynced` / `SaveSyncFailed`
//!   / `AllDownloadsCompleted`, and to `SleepRequested` ("Kur ve unut": the
//!   same countdown without a rule, `SleepNotice.origin = installs`).
//! - [`shutdown`] restores a power plan a running game still holds (app exit).
//! - `commands::*` are the IPC surface (registered in `lib.rs`), `main` window
//!   only, but for `automation_game_mode` / `automation_set_game_mode`, which
//!   the tray widget has too.
//! - Publishes `DomainEvent::TorrentAutomation` (the torrent module carries it
//!   out and undoes only its own changes), `DomainEvent::NetworkDpiAutomation`
//!   (likewise, by the network module), `DomainEvent::HardwareFanAutomation`
//!   (likewise, by the hardware module) and `DomainEvent::CloudBackupRequested`
//!   (the cloud-save module backs the game up); pushes
//!   `vanta://automation-changed`, `vanta://automation-notice`,
//!   `vanta://sleep-countdown` and `vanta://game-mode`.
//!
//! Lasting actions (pause / limit downloads, power plan, DPI engine, fan
//! profile) run on "game launched" and are undone when the last game holding
//! them closes (`engine`). Nothing here needs admin rights: `powercfg` only
//! switches between existing plans.
//!
//! One-off actions: `notify`, `cloudBackup`, `systemSleep` (never at once: a
//! 60 s countdown the user can cancel, and not before a running game, install,
//! move or backup is over, `sleep`) and `closeProcesses` (focus
//! mode: only names the user typed, never a protected Windows/anti-cheat
//! process, `focus`). "Test" (`dry_run`) previews a rule without doing it.
//!
//! Game mode (Step 16.16, `game_mode`) is one more holder of the engine: its
//! settings make virtual rules (never stored) that go through the same
//! apply / revert path; whoever holds an effect first applies it, the last
//! one to end undoes it. It is never stored as "on".
//!
//! Inside: `model` (rules, actions, validation) · `engine` (matching and
//! holds, pure) · `game_mode` (settings, virtual rules, session, pure) ·
//! `focus` (protected list, selection, close) · `sleep` (countdown state, pure) · `dry_run` (preview, pure) · `repo` (SQL) ·
//! `service` (listener, steps, history). Power plans live in `core::power`.
//! Depends only on `core`; reads game titles from the `games` table read-only.

pub mod commands;
mod dry_run;
mod engine;
mod focus;
mod game_mode;
mod model;
mod repo;
mod service;
mod sleep;

use tauri::{AppHandle, Manager};

use crate::core::away_log::{self, Keep};
use crate::core::busy::Busy;
use crate::core::db::Db;
use crate::core::event_bus::EventBus;
use service::Automation;

pub fn init(app: &AppHandle, db: Db, bus: EventBus, busy: Busy) {
    let automation = Automation::new(app.clone(), db, bus, busy);
    automation.restore_after_crash();
    automation.spawn_listener();
    app.manage(automation);
    // A rule's own notice, kept while `main` sleeps.
    away_log::keep(app, service::NOTICE_EVENT, Keep::Every);
}

/// Called once on `RunEvent::Exit`.
pub fn shutdown(app: &AppHandle) {
    if let Some(automation) = app.try_state::<Automation>() {
        automation.shutdown();
    }
}
