//! Thin `#[tauri::command]` wrappers (`main` window only). None takes an
//! address, a version or a file from the webview.

use tauri::State;

use super::{UpdateStatus, Updates};
use crate::core::error::AppResult;

#[tauri::command]
pub fn update_status(updates: State<'_, Updates>) -> UpdateStatus {
    updates.status()
}

#[tauri::command]
pub async fn update_check(updates: State<'_, Updates>) -> AppResult<UpdateStatus> {
    updates.check().await
}

#[tauri::command]
pub async fn update_install(updates: State<'_, Updates>, confirmed: bool) -> AppResult<UpdateStatus> {
    updates.install(confirmed).await
}

#[tauri::command]
pub async fn update_set_auto_check(updates: State<'_, Updates>, on: bool) -> AppResult<UpdateStatus> {
    updates.set_auto_check(on).await
}

#[tauri::command]
pub async fn update_open_notes(updates: State<'_, Updates>) -> AppResult<()> {
    updates.open_notes().await
}
