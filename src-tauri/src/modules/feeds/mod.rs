//! News feeds: RSS, Atom and JSON Feed sources the user adds, read in one page
//! and matched to the library and the user's keywords.
//!
//! # Interface
//! - [`init`] manages the [`Feeds`] state the `commands` use and starts the
//!   refresh scheduler.
//! - `commands::*` are the IPC surface (registered in `lib.rs`).
//! - Pushes `vanta://feeds-changed` to every window.
//! - Publishes `DomainEvent::DownloadRequested` when the user sends an item's
//!   download to the torrent client (`download_feed_item`).
//!
//! Inside: `search` (a source's own `{query}` RSS search: address rules, cards) · `parse` (documents → plain items) · `filter` (matching, one page)
//! · `images` (pictures: decode, shrink, JPEG) · `repo` (SQL) · `service`
//! (network, files, scheduler). Network access goes through
//! `core::net`, which refuses non-`https` and non-public addresses.
//!
//! Depends only on `core`; reads the titles of the `games` table read-only
//! (documented in `docs/ARCHITECTURE.md`).

pub mod commands;
mod details;
mod filter;
mod images;
mod model;
mod parse;
mod repo;
mod search;
mod service;

use std::path::Path;

use tauri::{AppHandle, Manager};

use crate::core::db::Db;
use crate::core::error::AppResult;
use crate::core::event_bus::EventBus;
use service::Feeds;

/// `$APPDATA/feed-images/` — local copies of item pictures (asset scope).
const IMAGES_DIR: &str = "feed-images";

pub fn init(app: &AppHandle, db: Db, bus: EventBus, data_dir: &Path) -> AppResult<()> {
    let images_dir = data_dir.join(IMAGES_DIR);
    std::fs::create_dir_all(&images_dir)?;
    let feeds = Feeds::new(app.clone(), db, bus, images_dir)?;
    feeds.spawn_scheduler();
    app.manage(feeds);
    Ok(())
}
