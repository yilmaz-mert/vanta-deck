//! IPC commands of the player. Thin: each forwards to [`Player`]. Mirrored in
//! the `Commands` table of `src/lib/tauri.ts`. `main` window only. The page
//! names a film by its ids; paths and the player's own words stay in Rust.

use tauri::State;

use super::model::{Episodes, PlayerSettingsPatch, PlayerState};
use super::{Films, Windows};
use super::service::Player;
use crate::core::error::AppResult;
use crate::core::playable::DownloadRef;

#[tauri::command]
pub fn player_state(player: State<'_, Player<Windows>>) -> PlayerState {
    player.shown()
}

/// Downloads the player, once; the user was asked.
#[tauri::command]
pub async fn player_install(player: State<'_, Films>) -> AppResult<()> {
    player.install().await
}

/// The videos of a download and which of them can be watched now.
#[tauri::command]
pub async fn player_episodes(player: State<'_, Films>, download: DownloadRef) -> AppResult<Episodes> {
    player.episodes(download).await
}

/// Opens one of them, where it was left; without `id` the one that is next.
#[tauri::command]
pub async fn player_play(player: State<'_, Films>, download: DownloadRef, id: Option<String>) -> AppResult<()> {
    player.play(download, id).await
}

/// "Tell me when it is ready" for a film that still arrives, or no more.
#[tauri::command]
pub async fn player_call(player: State<'_, Films>, download: DownloadRef, id: String, on: bool) -> AppResult<()> {
    player.call(download, id, on).await
}

#[tauri::command]
pub async fn set_player_settings(player: State<'_, Films>, settings: PlayerSettingsPatch) -> AppResult<PlayerState> {
    player.set_settings(settings).await
}
