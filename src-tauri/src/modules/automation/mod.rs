//! Automation engine: "when this happens, do that" rules over the event bus.
//!
//! # Interface
//! - [`init`] manages the [`Automation`] state the `commands` use, puts back a
//!   power plan a crash left switched, and starts listening to
//!   `GameLaunched` / `GameExited` / `NeverStarted` / `SaveSynced` / `SaveSyncFailed`.
//! - [`shutdown`] restores a power plan a running game still holds (app exit).
//! - `commands::*` are the IPC surface (registered in `lib.rs`), `main` window only.
//! - Publishes `DomainEvent::TorrentAutomation` (the torrent module carries it
//!   out and undoes only its own changes); pushes `vanta://automation-changed`
//!   and `vanta://automation-notice`.
//!
//! Lasting actions (pause / limit downloads, power plan) run on "game
//! launched" and are undone when the last game holding them closes
//! (`engine`). Nothing here needs admin rights: `powercfg` only switches
//! between existing plans. Fan and DPI profiles are reserved for Phase 3.
//!
//! Inside: `model` (rules, actions, validation) · `engine` (matching and
//! holds, pure) · `power` (`powercfg` parsing + runner) · `repo` (SQL) ·
//! `service` (listener, steps, history). Depends only on `core`; reads game
//! titles from the `games` table read-only.

pub mod commands;
mod engine;
mod model;
mod power;
mod repo;
mod service;

use tauri::{AppHandle, Manager};

use crate::core::db::Db;
use crate::core::event_bus::EventBus;
use service::Automation;

pub fn init(app: &AppHandle, db: Db, bus: EventBus) {
    let automation = Automation::new(app.clone(), db, bus);
    automation.restore_after_crash();
    automation.spawn_listener();
    app.manage(automation);
}

/// Called once on `RunEvent::Exit`.
pub fn shutdown(app: &AppHandle) {
    if let Some(automation) = app.try_state::<Automation>() {
        automation.shutdown();
    }
}
