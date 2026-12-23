//! IPC commands of the cloud-save module. Thin: each forwards to [`CloudSave`].
//! Mirrored in the `Commands` table of `src/lib/tauri.ts`. No command ever
//! returns an OAuth value: the client id/secret go in, only "configured" comes out.

use tauri::State;

use super::model::{
    BackupAllReport, BackupResult, CloudGame, CloudGameDetail, CloudSettings, CloudStatus, ManifestRefresh,
    RemoteScanReport, RestoreReport, UnmatchedBackup,
};
use super::service::CloudSave;
use crate::core::error::AppResult;

#[tauri::command]
pub async fn cloud_status(cloud: State<'_, CloudSave>) -> AppResult<CloudStatus> {
    cloud.status().await
}

/// Opens Google's consent page and waits (≤ 5 min) for the loopback redirect.
/// Empty `client_id` and `client_secret` use the stored own client, else the
/// one built into a release.
#[tauri::command]
pub async fn cloud_connect(cloud: State<'_, CloudSave>, client_id: String, client_secret: String) -> AppResult<CloudStatus> {
    cloud.connect(client_id, client_secret).await
}

#[tauri::command]
pub fn cloud_cancel_connect(cloud: State<'_, CloudSave>) -> AppResult<()> {
    cloud.cancel_connect();
    Ok(())
}

/// Opens the page of the consent that waits again (its tab was closed). The
/// address is Rust's own: the webview neither sends nor gets it.
#[tauri::command]
pub async fn cloud_reopen_consent(cloud: State<'_, CloudSave>) -> AppResult<()> {
    cloud.reopen_consent().await
}

#[tauri::command]
pub async fn cloud_disconnect(cloud: State<'_, CloudSave>, forget_client: bool) -> AppResult<CloudStatus> {
    cloud.disconnect(forget_client).await
}

#[tauri::command]
pub async fn cloud_update_settings(cloud: State<'_, CloudSave>, settings: CloudSettings) -> AppResult<CloudStatus> {
    cloud.update_settings(settings).await
}

/// Downloads the save-location manifest unless the local one is current.
#[tauri::command]
pub async fn cloud_refresh_manifest(cloud: State<'_, CloudSave>) -> AppResult<ManifestRefresh> {
    cloud.refresh_manifest().await
}

#[tauri::command]
pub async fn cloud_search_manifest(cloud: State<'_, CloudSave>, query: String) -> AppResult<Vec<String>> {
    cloud.search_manifest(query).await
}

#[tauri::command]
pub async fn cloud_games(cloud: State<'_, CloudSave>) -> AppResult<Vec<CloudGame>> {
    cloud.games().await
}

#[tauri::command]
pub async fn cloud_game_detail(cloud: State<'_, CloudSave>, game_id: String) -> AppResult<CloudGameDetail> {
    cloud.game_detail(game_id).await
}

#[tauri::command]
pub async fn cloud_detect_paths(
    cloud: State<'_, CloudSave>,
    game_id: String,
    manifest_name: Option<String>,
) -> AppResult<CloudGame> {
    cloud.detect(game_id, manifest_name).await
}

#[tauri::command]
pub async fn cloud_add_path(cloud: State<'_, CloudSave>, game_id: String, path: String) -> AppResult<CloudGame> {
    cloud.add_path(game_id, path).await
}

#[tauri::command]
pub async fn cloud_remove_path(cloud: State<'_, CloudSave>, game_id: String, template: String) -> AppResult<CloudGame> {
    cloud.remove_path(game_id, template).await
}

#[tauri::command]
pub async fn cloud_set_game_auto(cloud: State<'_, CloudSave>, game_id: String, enabled: bool) -> AppResult<CloudGame> {
    cloud.set_game_auto(game_id, enabled).await
}

#[tauri::command]
pub async fn cloud_backup_game(cloud: State<'_, CloudSave>, game_id: String, force: bool) -> AppResult<BackupResult> {
    cloud.backup(game_id, force).await
}

#[tauri::command]
pub async fn cloud_backup_all(cloud: State<'_, CloudSave>) -> AppResult<BackupAllReport> {
    cloud.backup_all().await
}

/// Stops the game's backup, running or waiting. `false`: there was none.
#[tauri::command]
pub async fn cloud_save_cancel_backup(cloud: State<'_, CloudSave>, game_id: String) -> AppResult<bool> {
    Ok(cloud.cancel_backup(&game_id))
}

/// Stops "back up all" and every other backup, running or waiting.
#[tauri::command]
pub async fn cloud_save_cancel_all_backups(cloud: State<'_, CloudSave>) -> AppResult<bool> {
    Ok(cloud.cancel_all_backups())
}

#[tauri::command]
pub async fn cloud_scan_remote(cloud: State<'_, CloudSave>) -> AppResult<RemoteScanReport> {
    cloud.scan_remote().await
}

#[tauri::command]
pub async fn cloud_unmatched(cloud: State<'_, CloudSave>) -> AppResult<Vec<UnmatchedBackup>> {
    cloud.unmatched().await
}

/// Links an unmatched Drive backup to a library game; the saves on this PC stay as they are.
#[tauri::command]
pub async fn cloud_link_backup(cloud: State<'_, CloudSave>, game_id: String, orphan_id: String) -> AppResult<()> {
    cloud.link_backup(game_id, orphan_id).await
}

/// Moves the Drive backups of a game that is not in the library to the Drive
/// trash; the saves on this PC stay. Returns how many versions went.
#[tauri::command]
pub async fn cloud_delete_backup(cloud: State<'_, CloudSave>, game_id: String) -> AppResult<u32> {
    cloud.delete_backup(game_id).await
}

#[tauri::command]
pub async fn cloud_restore(cloud: State<'_, CloudSave>, game_id: String, snapshot_id: String) -> AppResult<RestoreReport> {
    cloud.restore(game_id, snapshot_id).await
}

#[tauri::command]
pub async fn cloud_set_game_ignored(cloud: State<'_, CloudSave>, game_id: String, ignored: bool) -> AppResult<CloudGame> {
    cloud.set_ignored(game_id, ignored).await
}

#[tauri::command]
pub async fn cloud_scan_disk(cloud: State<'_, CloudSave>) -> AppResult<Vec<CloudGame>> {
    cloud.scan_disk().await
}

#[tauri::command]
pub async fn cloud_archives(cloud: State<'_, CloudSave>) -> AppResult<Vec<CloudGame>> {
    cloud.archives().await
}
