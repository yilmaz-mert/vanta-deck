//! Game catalogs: Hydra-style JSON download lists the user adds (no address
//! ships with the app), searched locally with SQLite FTS5 and matched to the
//! library's games.
//!
//! # Interface
//! - [`init`] manages the [`Catalog`] state the `commands` use.
//! - `commands::*` are the IPC surface (registered in `lib.rs`; `main` only).
//! - Pushes `vanta://catalog-changed` and `vanta://catalog-covers-updated`.
//! - Publishes `DomainEvent::DownloadRequested` when the user sends an
//!   entry's magnet to the torrent client (`catalog_download_item`).
//!
//! Inside: `parse` (JSON → entries, pure) · `title_clean` (base name and
//! version, pure) · `matching` (library status, pure) · `repo` (SQL, FTS5) ·
//! `covers` (lazy Steam covers) · `service` (network, orchestration).
//! Network access goes through `core::net`, which refuses non-`https` and
//! non-public addresses.
//!
//! Depends only on `core`; reads `games` read-only (documented in
//! `docs/ARCHITECTURE.md`).

pub mod commands;
mod covers;
mod matching;
mod model;
mod parse;
mod repo;
mod service;
mod title_clean;

use std::path::Path;

use tauri::{AppHandle, Manager};

use crate::core::db::Db;
use crate::core::error::AppResult;
use crate::core::event_bus::EventBus;
use service::Catalog;

/// `$APPDATA/catalog-images/` — Steam covers of catalog titles (asset scope).
const IMAGES_DIR: &str = "catalog-images";

pub fn init(app: &AppHandle, db: Db, bus: EventBus, data_dir: &Path) -> AppResult<()> {
    let images_dir = data_dir.join(IMAGES_DIR);
    std::fs::create_dir_all(&images_dir)?;
    app.manage(Catalog::new(app.clone(), db, bus, images_dir)?);
    Ok(())
}
