//! IPC commands of the watch catalog. Thin: each forwards to [`WatchCatalog`].
//! Mirrored in the `Commands` table of `src/lib/tauri.ts`. `main` window only.

use tauri::State;

use super::model::{WatchDetail, WatchEntry, WatchRefresh, WatchSourceState};
use super::service::WatchCatalog;
use crate::core::error::AppResult;

/// How the source stands. Changes nothing.
#[tauri::command]
pub async fn watch_catalog_state(catalog: State<'_, WatchCatalog>) -> AppResult<WatchSourceState> {
    catalog.state().await
}

/// The same; the page is open, so the first reading may begin.
#[tauri::command]
pub async fn watch_catalog_open(catalog: State<'_, WatchCatalog>) -> AppResult<WatchSourceState> {
    catalog.page_opened().await
}

/// Reads the source now.
#[tauri::command]
pub async fn watch_catalog_refresh(catalog: State<'_, WatchCatalog>) -> AppResult<WatchRefresh> {
    Ok(catalog.refresh().await)
}

/// Everything that is listed, without what only an entry's own page shows.
#[tauri::command]
pub async fn watch_catalog_list(catalog: State<'_, WatchCatalog>) -> AppResult<Vec<WatchEntry>> {
    catalog.list().await
}

#[tauri::command]
pub async fn watch_catalog_detail(catalog: State<'_, WatchCatalog>, id: String) -> AppResult<WatchDetail> {
    catalog.detail(id).await
}

/// Fetches the covers of the cards on screen that are still missing (≤ 60); each arrives as an event.
#[tauri::command]
pub async fn watch_catalog_covers(catalog: State<'_, WatchCatalog>, ids: Vec<String>) -> AppResult<()> {
    catalog.covers(ids).await
}

/// Opens the download window for an entry, or for a season or an episode of
/// it. Only ids and numbers cross IPC; nothing downloads before it is confirmed there.
#[tauri::command]
pub async fn watch_catalog_download(catalog: State<'_, WatchCatalog>, id: String, season: Option<u32>, episode: Option<u32>) -> AppResult<()> {
    catalog.download(id, season, episode).await
}
