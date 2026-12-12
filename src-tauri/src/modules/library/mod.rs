//! Local game library: scanning, records, artwork, launching and playtime.
//!
//! # Interface
//! - [`init`] wires the module into the app: manages the [`Library`] state
//!   the `commands` use and starts the playtime tracker.
//! - `commands::*` are the IPC surface (registered in `lib.rs`).
//! - Publishes `DomainEvent::GameLaunched` / `DomainEvent::GameExited` on the
//!   event bus and pushes `vanta://game-status` / `vanta://library-changed`
//!   to every window.
//!
//! Depends only on `core` (db, secrets, event bus, errors).

mod artwork;
pub mod commands;
mod launcher;
mod model;
mod repo;
mod scanner;
mod service;
mod tracker;

use std::path::Path;

use tauri::{AppHandle, Manager};

use crate::core::db::Db;
use crate::core::error::AppResult;
use crate::core::event_bus::EventBus;
use service::Library;

/// Folder under the app data dir holding cached artwork. Must match the
/// asset-protocol scope in `tauri.conf.json` (`$APPDATA/covers/**`).
const COVERS_DIR: &str = "covers";

pub fn init(app: &AppHandle, db: Db, bus: EventBus, data_dir: &Path) -> AppResult<()> {
    let covers_dir = data_dir.join(COVERS_DIR);
    std::fs::create_dir_all(&covers_dir)?;
    let library = Library::new(app.clone(), db, bus, covers_dir)?;
    library.recover_open_sessions()?;
    library.spawn_tracker();
    app.manage(library);
    Ok(())
}
