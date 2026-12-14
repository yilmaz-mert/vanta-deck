//! Torznab search on the user's own indexer (Prowlarr, Jackett…).
//!
//! # Interface
//! - [`init`] manages the [`Indexer`] state the `commands` use and empties
//!   the torrent inbox left by an earlier run.
//! - `commands::*` are the IPC surface (registered in `lib.rs`), `main` window only.
//! - Publishes `DomainEvent::DownloadRequested` when the user sends a result
//!   to the torrent client's confirmation (`download_indexer_result`).
//!
//! The address is the user's; no indexer list or default ships. The API key
//! lives in Credential Manager; it and the indexer's download links (which
//! carry it) stay in Rust. Network access goes through `core::net`'s
//! single-origin client (`http` only to this computer or the LAN).
//!
//! Inside: `endpoint` (the address and request URLs) · `torznab` (answers →
//! plain values) · `repo` (SQL) · `service` (key, network, routing).
//! Depends only on `core`; reads `feed_settings.blocked_json` read-only
//! (documented in `docs/ARCHITECTURE.md`).

pub mod commands;
mod endpoint;
mod model;
mod repo;
mod service;
mod torznab;

use std::path::Path;

use tauri::{AppHandle, Manager};

use crate::core::db::Db;
use crate::core::error::AppResult;
use crate::core::event_bus::{EventBus, TORRENT_INBOX_DIR};
use service::Indexer;

pub fn init(app: &AppHandle, db: Db, bus: EventBus, data_dir: &Path) -> AppResult<()> {
    let inbox_dir = data_dir.join(TORRENT_INBOX_DIR);
    service::clear_inbox(&inbox_dir)?;
    app.manage(Indexer::new(db, bus, inbox_dir));
    Ok(())
}
