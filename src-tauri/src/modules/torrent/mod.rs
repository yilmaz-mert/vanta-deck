//! Torrent downloads: an embedded `librqbit` client.
//!
//! # Interface
//! - [`init`] manages the [`Torrents`] state the `commands` use, listens for
//!   `DomainEvent::DownloadRequested` and resumes the downloads of the last run.
//! - [`shutdown`] stops the session (at most 5 s) when the app exits.
//! - `commands::*` are the IPC surface (registered in `lib.rs`), `main` window only.
//! - Pushes `vanta://torrent-confirm` (preview steps) and
//!   `vanta://torrent-progress` (the list, ~1 s).
//!
//! Nothing downloads without a confirmed preview (`inspect`). Every torrent
//! goes into a new folder of its own; destinations and file paths are checked
//! by `paths`. Downloaded files are never opened or run.
//!
//! Inside: `paths` (destination and file-path rules) · `inspect` (previews
//! waiting for an answer) · `repo` (SQL) · `service` (session, network, files).
//! Depends only on `core`.

pub mod commands;
mod inspect;
mod model;
mod paths;
mod repo;
mod service;

use std::path::Path;

use tauri::{AppHandle, Manager};

use crate::core::db::Db;
use crate::core::error::AppResult;
use crate::core::event_bus::{EventBus, TORRENT_INBOX_DIR};
use service::{SESSION_DIR, Torrents};

pub fn init(app: &AppHandle, db: Db, bus: EventBus, data_dir: &Path) -> AppResult<()> {
    let torrents = Torrents::new(app.clone(), db, data_dir.join(SESSION_DIR), data_dir.join(TORRENT_INBOX_DIR))?;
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
