//! IPC commands of the indexer module. Thin: each forwards to [`Indexer`].
//! Mirrored in the `Commands` table of `src/lib/tauri.ts`.

use tauri::State;

use super::model::{IndexerCaps, IndexerResult, IndexerSettings};
use super::service::Indexer;
use crate::core::error::AppResult;

#[tauri::command]
pub async fn indexer_settings(indexer: State<'_, Indexer>) -> AppResult<IndexerSettings> {
    indexer.settings().await
}

#[tauri::command]
pub async fn set_indexer_settings(indexer: State<'_, Indexer>, settings: IndexerSettings) -> AppResult<IndexerSettings> {
    indexer.set_settings(settings).await
}

/// Only whether a key is stored: the key itself never leaves Rust.
#[tauri::command]
pub async fn indexer_key_status(indexer: State<'_, Indexer>) -> AppResult<bool> {
    indexer.key_stored().await
}

#[tauri::command]
pub async fn set_indexer_key(indexer: State<'_, Indexer>, key: String) -> AppResult<()> {
    indexer.set_key(key).await
}

#[tauri::command]
pub async fn delete_indexer_key(indexer: State<'_, Indexer>) -> AppResult<()> {
    indexer.delete_key().await
}

#[tauri::command]
pub async fn indexer_test(indexer: State<'_, Indexer>) -> AppResult<IndexerCaps> {
    indexer.test().await
}

#[tauri::command]
pub async fn indexer_search(indexer: State<'_, Indexer>, query: String, category: Option<u32>) -> AppResult<Vec<IndexerResult>> {
    indexer.search(query, category).await
}

/// Opens the torrent client's confirmation for result `id` of the last search.
#[tauri::command]
pub async fn download_indexer_result(indexer: State<'_, Indexer>, id: u64) -> AppResult<()> {
    indexer.download(id).await
}
