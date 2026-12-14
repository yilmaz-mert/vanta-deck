//! News feeds: RSS, Atom and JSON Feed sources the user adds, read in one page
//! and matched to the library's games.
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
mod pages;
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
/// `$APPDATA/feed-search-cache/` — covers of source searches and live pages
/// (asset scope); at most 60 files (least recently used go first), emptied
/// at start-up and at exit.
const SEARCH_CACHE_DIR: &str = "feed-search-cache";

/// Called when the app exits: no search cover outlives the run.
pub fn shutdown(app: &AppHandle) {
    if let Some(feeds) = app.try_state::<Feeds>() {
        feeds.clear_search_cache();
    }
}

pub fn init(app: &AppHandle, db: Db, bus: EventBus, data_dir: &Path) -> AppResult<()> {
    let images_dir = data_dir.join(IMAGES_DIR);
    std::fs::create_dir_all(&images_dir)?;
    let search_cache = data_dir.join(SEARCH_CACHE_DIR);
    let feeds = Feeds::new(app.clone(), db, bus, images_dir, search_cache)?;
    feeds.clear_search_cache(); // leftovers of a crash
    feeds.spawn_scheduler();
    app.manage(feeds);
    Ok(())
}
