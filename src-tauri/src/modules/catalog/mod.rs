//! The game catalog: what the catalog's own tool reads (`tool`) and the
//! Hydra-style JSON download lists the user adds (by hand, or from the
//! suggested list of `suggested`), searched locally with SQLite FTS5 and
//! matched to the library's games.
//!
//! # Interface
//! - [`init`] manages the [`Catalog`] state the `commands` use, and has the
//!   catalog read once a day.
//! - [`shutdown`]: the app ends, and with it a run of the tool.
//! - `commands::*` are the IPC surface (registered in `lib.rs`; `main` only).
//! - Pushes `vanta://catalog-changed`, `vanta://catalog-refresh-progress`,
//!   `vanta://catalog-tool` and `vanta://catalog-covers-updated`.
//! - Publishes `DomainEvent::DownloadRequested` when the user sends an
//!   entry's magnet to the torrent client (`catalog_download_item`).
//!
//! Inside: `parse` (JSON → entries, pure) · `title_clean` (base name and
//! version, pure) · `matching` (library status, pure) · `repo` (SQL, FTS5) ·
//! `suggested` (the suggested list, pure) · `tool` (the catalog's own
//! source, a program of its own) · `covers` (lazy covers) · `service` (network, orchestration) ·
//! `browser_fetch` (Cloudflare fallback: an isolated, capability-less
//! `catalog-verify-*` window; see its header for the security boundary).
//! Network access goes through `core::net`, which refuses non-`https` and
//! non-public addresses.
//!
//! Depends only on `core`; reads `games` read-only (documented in
//! `docs/ARCHITECTURE.md`).

mod browser_fetch;
pub mod commands;
mod covers;
mod matching;
mod model;
mod parse;
mod repo;
mod service;
mod suggested;
mod title_clean;
mod tool;

use std::path::Path;

use tauri::{AppHandle, Manager};

use crate::core::busy::Busy;
use crate::core::db::Db;
use crate::core::error::AppResult;
use crate::core::event_bus::EventBus;
use browser_fetch::BrowserFetcher;
use service::{Catalog, MayAsk};

/// `$APPDATA/catalog-images/` — Steam covers of catalog titles (asset scope).
const IMAGES_DIR: &str = "catalog-images";
/// `$APPLOCALDATA/fitgirl/` — the tool and its database.
const TOOL_DIR: &str = "fitgirl";

/// `data_dir` = `$APPDATA`. The verification window's profile and its
/// download folder live under `$APPLOCALDATA` (leftovers cleared here).
pub fn init(app: &AppHandle, db: Db, bus: EventBus, busy: &Busy, data_dir: &Path, may_ask: MayAsk) -> AppResult<()> {
    let images_dir = data_dir.join(IMAGES_DIR);
    std::fs::create_dir_all(&images_dir)?;
    let local = app.path().app_local_data_dir()?;
    let browser = BrowserFetcher::new(app.clone(), &local)?;
    let catalog = Catalog::new(app.clone(), db, bus, images_dir, browser, local.join(TOOL_DIR))?;
    catalog.reclean_in_background();
    catalog.follow_the_day(busy.clone(), may_ask);
    app.manage(catalog);
    Ok(())
}

pub fn shutdown(app: &AppHandle) {
    if let Some(catalog) = app.try_state::<Catalog>() {
        catalog.close();
    }
}
