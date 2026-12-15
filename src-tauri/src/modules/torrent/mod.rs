//! Torrent downloads: an embedded `librqbit` client.
//!
//! # Interface
//! - [`init`] manages the [`Torrents`] state the `commands` use, listens for
//!   `DomainEvent::DownloadRequested` and `DomainEvent::TorrentAutomation`
//!   (pause/resume/temporary limit while a game runs; only what automation
//!   did is undone) and resumes the downloads of the last run.
//! - Publishes `DomainEvent::AllDownloadsCompleted` when the last running
//!   download finishes and nothing unfinished is left (`completion`).
//! - [`shutdown`] stops the session (at most 5 s) when the app exits.
//! - `commands::*` are the IPC surface (registered in `lib.rs`), `main` window only.
//! - Pushes `vanta://torrent-confirm` (preview steps),
//!   `vanta://torrent-progress` (the list with 96-bin piece maps, ~1 s),
//!   `vanta://torrent-completed` (finished downloads out of the engine),
//!   `vanta://install-verify` and `vanta://install-progress` (installer).
//!
//! Nothing downloads without a confirmed preview (`inspect`). Every torrent
//! goes into a new folder of its own; destinations and file paths are checked
//! by `paths`. A finished download leaves the engine (`completed_torrents`)
//! so Windows no longer sees its files as in use. Downloaded files are never
//! opened or run on their own; a repack's `setup.exe` runs only from the
//! user's confirmed install dialog (`installer`, UAC via `core::elevate`).
//!
//! Inside: `automation` (what automation paused or limited, pure) · `completion` (all downloads done, pure) · `pieces` (piece map bins, pure) · `installer` (setup/MD5/target rules) · `install_run` (the run on screen: one slot, monitor, liveness, dismissal) · `paths` (destination and file-path rules) · `inspect` (previews
//! waiting for an answer) · `repo` (SQL) · `service` (session, network, files).
//! Depends only on `core`.

mod automation;
pub mod commands;
mod completion;
mod inspect;
mod install_run;
mod installer;
mod model;
mod paths;
mod pieces;
mod repo;
mod service;

use std::path::Path;

use tauri::{AppHandle, Manager};

use crate::core::db::Db;
use crate::core::error::AppResult;
use crate::core::event_bus::EventBus;
use service::{SESSION_DIR, Torrents};

pub fn init(app: &AppHandle, db: Db, bus: EventBus, data_dir: &Path) -> AppResult<()> {
    let torrents = Torrents::new(app.clone(), db, bus.clone(), data_dir.join(SESSION_DIR))?;
    torrents.spawn_request_listener(&bus);
    torrents.resume_saved_session();
    app.manage(torrents);
    Ok(())
}

/// Called once on `RunEvent::Exit`.
pub async fn shutdown(app: &AppHandle) {
    if let Some(torrents) = app.try_state::<Torrents>() {
        torrents.shutdown().await;
    }
}
