//! İzleme Kataloğu: films, series and anime that the user's own program lists.
//!
//! One source and no other: the program of `source.rs`, fetched from its
//! signed releases and run by `core::source_tool`, as fitgirl-sync is for the
//! game catalog. What it must answer is in `docs/watch-source.md`. As long as
//! its key is not compiled in there is no source: nothing is fetched, nothing
//! runs and the page says that it is empty.
//!
//! # Interface
//! - [`init`] manages the [`WatchCatalog`] state the `commands` use, and has
//!   the source read once a day; [`shutdown`] ends a run.
//! - `commands::*` are the IPC surface (registered in `lib.rs`; `main` only).
//! - Pushes `vanta://watch-catalog-changed`, `-tool` and `-cover`.
//! - Publishes `DomainEvent::DownloadRequested` for an entry's magnet. The
//!   webview only sends ids: magnets and addresses stay here.
//!
//! Inside: `source` (whose program it is, its rows and words) · `read` (its
//! answer, pure) · `repo` (SQL) · `covers` (fetched when a card is shown) ·
//! `service`. Depends only on `core`. Names of entries are not logged.

pub mod commands;
mod covers;
mod model;
mod read;
mod repo;
mod service;
mod source;
#[cfg(test)]
mod tests;

use std::path::Path;

use tauri::{AppHandle, Manager};

use crate::core::busy::Busy;
use crate::core::db::Db;
use crate::core::error::AppResult;
use crate::core::event_bus::EventBus;
use service::WatchCatalog;

/// `$APPDATA/watch-catalog-images/` (asset scope).
const IMAGES_DIR: &str = "watch-catalog-images";
/// `$APPLOCALDATA/watch-source/` — the program and its database.
const SOURCE_DIR: &str = "watch-source";

/// `data_dir` = `$APPDATA`. `may_ask`: whether the user lets Vanta Deck look for updates by itself.
pub fn init(app: &AppHandle, db: Db, bus: EventBus, busy: &Busy, data_dir: &Path, may_ask: fn(&AppHandle) -> bool) -> AppResult<()> {
    let images_dir = data_dir.join(IMAGES_DIR);
    std::fs::create_dir_all(&images_dir)?;
    let catalog = WatchCatalog::new(app.clone(), db, bus, images_dir, app.path().app_local_data_dir()?.join(SOURCE_DIR))?;
    catalog.follow_the_day(busy.clone(), may_ask);
    app.manage(catalog);
    Ok(())
}

pub fn shutdown(app: &AppHandle) {
    if let Some(catalog) = app.try_state::<WatchCatalog>() {
        catalog.close();
    }
}
