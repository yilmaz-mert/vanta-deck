//! Storage & disk analysis: what fills each fixed drive, which library games
//! are big and long unplayed, and a fast, cancellable folder analyser.
//!
//! # Interface
//! - [`init`] manages the [`Storage`] state the `commands` use.
//! - `commands::*` are the IPC surface (registered in `lib.rs`), `main` window only.
//! - Pushes `vanta://storage-scan-progress` while a folder is analysed.
//!
//! Read-only: nothing is ever deleted or moved. Links and junctions are never
//! followed; folders that refuse access are skipped. The only action is
//! showing an existing folder in Explorer (never a file).
//!
//! Inside: `walk` (sizes, parallel, cancellable) · `drives` (drive of a path,
//! breakdown, idle rank — pure) · `repo` (reads `games` and the torrent
//! download folder, read-only) · `service`. Depends only on `core`.

pub mod commands;
mod drives;
mod model;
mod repo;
mod service;
mod walk;

use std::path::Path;

use tauri::{AppHandle, Manager};

use crate::core::db::Db;
use service::Storage;

pub fn init(app: &AppHandle, db: Db, data_dir: &Path) {
    app.manage(Storage::new(app.clone(), db, data_dir.to_path_buf()));
}

/// Called once on `RunEvent::Exit`: a running analysis stops.
pub fn shutdown(app: &AppHandle) {
    if let Some(storage) = app.try_state::<Storage>() {
        storage.cancel_scan();
    }
}
