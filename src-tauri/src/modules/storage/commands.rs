//! IPC commands of the storage module. Thin: each forwards to [`Storage`].
//! Mirrored in the `Commands` table of `src/lib/tauri.ts`.

use tauri::State;

use super::model::{Drive, FolderScan, GameStorage};
use super::service::Storage;
use crate::core::error::AppResult;

/// Fixed drives; `detailed` also measures what fills them (cached, `refresh` measures again).
#[tauri::command]
pub async fn storage_drives(storage: State<'_, Storage>, detailed: bool, refresh: bool) -> AppResult<Vec<Drive>> {
    storage.drives(detailed, refresh).await
}

/// Library games by size and time since last played.
#[tauri::command]
pub async fn storage_games(storage: State<'_, Storage>, refresh: bool) -> AppResult<Vec<GameStorage>> {
    storage.games(refresh).await
}

/// The children of a folder by size (read-only, links not followed).
#[tauri::command]
pub async fn storage_scan_folder(storage: State<'_, Storage>, path: String) -> AppResult<FolderScan> {
    storage.scan_folder(path).await
}

#[tauri::command]
pub fn storage_cancel_scan(storage: State<'_, Storage>) {
    storage.cancel_scan();
}

/// Shows an existing folder (never a file) in Explorer.
#[tauri::command]
pub async fn storage_open_folder(storage: State<'_, Storage>, path: String) -> AppResult<()> {
    storage.open_folder(path).await
}
