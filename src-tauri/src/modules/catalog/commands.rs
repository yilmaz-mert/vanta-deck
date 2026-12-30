//! IPC commands of the catalog module. Thin: each forwards to [`Catalog`].
//! Mirrored in the `Commands` table of `src/lib/tauri.ts`. `main` window only.

use tauri::State;

use super::model::{CatalogPage, CatalogQuery, CatalogRefreshReport, CatalogSource, CoverResolved};
use super::service::Catalog;
use super::suggested::SuggestedCatalog;
use super::tool::model::CatalogToolState;
use crate::core::error::AppResult;

#[tauri::command]
pub async fn catalog_list_sources(catalog: State<'_, Catalog>) -> AppResult<Vec<CatalogSource>> {
    catalog.sources().await
}

/// How the catalog's own source stands. Changes nothing.
#[tauri::command]
pub async fn catalog_tool_state(catalog: State<'_, Catalog>) -> AppResult<CatalogToolState> {
    catalog.tool_state().await
}

/// The same; the catalog's page is open, so the first reading may begin.
#[tauri::command]
pub async fn catalog_tool_open(catalog: State<'_, Catalog>) -> AppResult<CatalogToolState> {
    catalog.page_opened().await
}

/// The user has seen that older catalogs were switched off.
#[tauri::command]
pub async fn catalog_dismiss_switched_off(catalog: State<'_, Catalog>) -> AppResult<()> {
    catalog.forget_switched_off().await
}

/// The suggested catalogs from their fixed list (no argument: Rust knows the address).
#[tauri::command]
pub async fn catalog_suggested(catalog: State<'_, Catalog>) -> AppResult<Vec<SuggestedCatalog>> {
    catalog.suggested().await
}

/// Fetches the address, checks it is a catalog and stores it with its
/// entries, switched on or off.
#[tauri::command]
pub async fn catalog_add_source(catalog: State<'_, Catalog>, url: String, enabled: bool) -> AppResult<CatalogSource> {
    catalog.add_source(url, enabled).await
}

#[tauri::command]
pub async fn catalog_remove_source(catalog: State<'_, Catalog>, id: i64) -> AppResult<()> {
    catalog.remove_source(id).await
}

#[tauri::command]
pub async fn catalog_toggle_source(catalog: State<'_, Catalog>, id: i64, enabled: bool) -> AppResult<CatalogSource> {
    catalog.toggle_source(id, enabled).await
}

/// One source (`sourceId`) or every enabled one.
#[tauri::command]
pub async fn catalog_refresh_sources(catalog: State<'_, Catalog>, source_id: Option<i64>) -> AppResult<CatalogRefreshReport> {
    catalog.refresh(source_id).await
}

#[tauri::command]
pub async fn catalog_query(catalog: State<'_, Catalog>, query: CatalogQuery) -> AppResult<CatalogPage> {
    catalog.query(query).await
}

/// Covers of the clean titles on screen (≤ 24): known ones now, the rest as events.
#[tauri::command]
pub async fn catalog_resolve_covers(catalog: State<'_, Catalog>, titles: Vec<String>) -> AppResult<Vec<CoverResolved>> {
    catalog.resolve_covers(titles).await
}

/// Sends the entry's magnet to the torrent client's confirmation dialog.
/// Only the id crosses IPC.
#[tauri::command]
pub async fn catalog_download_item(catalog: State<'_, Catalog>, id: i64) -> AppResult<()> {
    catalog.download(id).await
}

/// Opens the entry's `index`-th `https` link in the browser (Rust reads it).
#[tauri::command]
pub async fn catalog_open_link(catalog: State<'_, Catalog>, id: i64, index: u32) -> AppResult<()> {
    catalog.open_link(id, index).await
}
