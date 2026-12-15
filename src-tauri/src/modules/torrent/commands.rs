//! IPC commands of the torrent module. Thin: each forwards to [`Torrents`].
//! Mirrored in the `Commands` table of `src/lib/tauri.ts`.

use tauri::State;

use super::installer::VerifyReport;
use super::model::{
    CompletedDownload, InspectSource, InstallProgress, InstallTarget, TorrentRow, TorrentSettings, TorrentSettingsInput,
};
use super::service::Torrents;
use crate::core::error::AppResult;

/// Starts a preview; its steps arrive as `vanta://torrent-confirm`.
#[tauri::command]
pub async fn torrent_inspect(torrents: State<'_, Torrents>, source: InspectSource) -> AppResult<u64> {
    torrents.inspect(source).await
}

#[tauri::command]
pub fn torrent_cancel_inspect(torrents: State<'_, Torrents>, id: u64) {
    torrents.cancel_inspect(id);
}

/// Adds a confirmed preview. `destination` overrides the settings' folder;
/// `selected_files` (positions in the previewed list) limits what is downloaded.
#[tauri::command]
pub async fn torrent_add(
    torrents: State<'_, Torrents>,
    id: u64,
    destination: Option<String>,
    selected_files: Option<Vec<usize>>,
) -> AppResult<()> {
    torrents.add(id, destination, selected_files).await
}

#[tauri::command]
pub async fn torrent_pause_all(torrents: State<'_, Torrents>) -> AppResult<()> {
    torrents.pause_all().await;
    Ok(())
}

#[tauri::command]
pub async fn torrent_resume_all(torrents: State<'_, Torrents>) -> AppResult<()> {
    torrents.resume_all().await;
    Ok(())
}

#[tauri::command]
pub fn torrent_list(torrents: State<'_, Torrents>) -> Vec<TorrentRow> {
    torrents.list()
}

#[tauri::command]
pub async fn torrent_pause(torrents: State<'_, Torrents>, id: usize) -> AppResult<()> {
    torrents.pause(id).await
}

#[tauri::command]
pub async fn torrent_resume(torrents: State<'_, Torrents>, id: usize) -> AppResult<()> {
    torrents.resume(id).await
}

#[tauri::command]
pub async fn torrent_remove(torrents: State<'_, Torrents>, id: usize, delete_files: bool) -> AppResult<()> {
    torrents.remove(id, delete_files).await
}

#[tauri::command]
pub async fn torrent_open_folder(torrents: State<'_, Torrents>, id: usize) -> AppResult<()> {
    torrents.open_folder(id).await
}

/// "Dosya kilidini bırak": a finished download leaves the engine, files kept.
#[tauri::command]
pub async fn torrent_release(torrents: State<'_, Torrents>, id: usize) -> AppResult<CompletedDownload> {
    torrents.release(id).await
}

#[tauri::command]
pub async fn torrent_completed_list(torrents: State<'_, Torrents>) -> AppResult<Vec<CompletedDownload>> {
    torrents.completed().await
}

/// Returns the bytes freed (`0` without `delete_files`).
#[tauri::command]
pub async fn torrent_completed_remove(torrents: State<'_, Torrents>, id: i64, delete_files: bool) -> AppResult<u64> {
    torrents.remove_completed(id, delete_files).await
}

#[tauri::command]
pub async fn torrent_completed_open_folder(torrents: State<'_, Torrents>, id: i64) -> AppResult<()> {
    torrents.open_completed_folder(id).await
}

#[tauri::command]
pub async fn torrent_install_target(torrents: State<'_, Torrents>, path: String) -> AppResult<InstallTarget> {
    torrents.install_target(path).await
}

#[tauri::command]
pub async fn torrent_verify_setup(torrents: State<'_, Torrents>, id: i64) -> AppResult<VerifyReport> {
    torrents.verify_setup(id).await
}

/// Runs the repack's `setup.exe` — only from the user's confirmed dialog.
#[tauri::command]
pub async fn torrent_install_start(torrents: State<'_, Torrents>, id: i64, target: String) -> AppResult<InstallProgress> {
    torrents.install_start(id, target).await
}

/// Read-only MD5 check of the game the last install put on disk.
#[tauri::command]
pub async fn torrent_verify_installed(torrents: State<'_, Torrents>, id: i64) -> AppResult<VerifyReport> {
    torrents.verify_installed(id).await
}

#[tauri::command]
pub fn torrent_install_status(torrents: State<'_, Torrents>) -> Option<InstallProgress> {
    torrents.install_status()
}

/// "Takibi bırak": stops following the running installer; nothing is ended.
#[tauri::command]
pub fn torrent_install_dismiss(torrents: State<'_, Torrents>, id: i64) -> AppResult<InstallProgress> {
    torrents.install_dismiss(id)
}

#[tauri::command]
pub async fn torrent_settings(torrents: State<'_, Torrents>) -> AppResult<TorrentSettings> {
    torrents.settings().await
}

#[tauri::command]
pub async fn set_torrent_settings(
    torrents: State<'_, Torrents>,
    settings: TorrentSettingsInput,
) -> AppResult<TorrentSettings> {
    torrents.set_settings(settings).await
}
