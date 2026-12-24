//! IPC commands of the ClawdStage module. Thin: each forwards to
//! [`Clawdstage`]. Mirrored in the `Commands` table of `src/lib/tauri.ts`;
//! `main` window only. None takes a path, an address or a port.

use tauri::State;

use super::Clawdstage;
use super::model::{CardChanges, ClawdstageState};
use crate::core::error::AppResult;

/// Status, and what the running ClawdStage shows. Asked at most once a second
/// while its section is on the screen.
#[tauri::command]
pub async fn clawdstage_state(clawdstage: State<'_, Clawdstage>) -> AppResult<ClawdstageState> {
    clawdstage.0.state().await
}

/// Downloads the pinned program with its licences. Starts nothing.
#[tauri::command]
pub async fn clawdstage_install(clawdstage: State<'_, Clawdstage>) -> AppResult<ClawdstageState> {
    clawdstage.0.install().await?;
    clawdstage.0.state().await
}

/// Ends it, takes its hooks out and deletes it.
#[tauri::command]
pub async fn clawdstage_uninstall(clawdstage: State<'_, Clawdstage>, delete_settings: bool) -> AppResult<ClawdstageState> {
    clawdstage.0.remove(delete_settings).await?;
    clawdstage.0.state().await
}

/// `agree`: the user has just accepted the hooks in the consent window.
#[tauri::command]
pub async fn clawdstage_switch(clawdstage: State<'_, Clawdstage>, on: bool, agree: bool) -> AppResult<ClawdstageState> {
    clawdstage.0.switch(on, agree).await?;
    clawdstage.0.state().await
}

#[tauri::command]
pub async fn clawdstage_pause(clawdstage: State<'_, Clawdstage>, on: bool) -> AppResult<ClawdstageState> {
    clawdstage.0.pause(on).await?;
    clawdstage.0.state().await
}

#[tauri::command]
pub async fn clawdstage_set_pause_in_games(clawdstage: State<'_, Clawdstage>, on: bool) -> AppResult<ClawdstageState> {
    clawdstage.0.set_pause_in_games(on).await?;
    clawdstage.0.state().await
}

/// What the card shows: the named settings only.
#[tauri::command]
pub async fn clawdstage_change(clawdstage: State<'_, Clawdstage>, changes: CardChanges) -> AppResult<ClawdstageState> {
    clawdstage.0.change(&changes).await?;
    clawdstage.0.state().await
}

/// Hides a project (a full path or a folder's name) from the card, or shows it again.
#[tauri::command]
pub async fn clawdstage_hide(clawdstage: State<'_, Clawdstage>, entry: String, hidden: bool) -> AppResult<ClawdstageState> {
    clawdstage.0.hide(&entry, hidden).await?;
    clawdstage.0.state().await
}

/// `on`: only after the user's yes in the consent window.
#[tauri::command]
pub async fn clawdstage_set_hooks(clawdstage: State<'_, Clawdstage>, on: bool) -> AppResult<ClawdstageState> {
    clawdstage.0.set_hooks(on).await?;
    clawdstage.0.state().await
}

/// Takes out the hooks a process that was killed has left.
#[tauri::command]
pub async fn clawdstage_clean_hooks(clawdstage: State<'_, Clawdstage>) -> AppResult<ClawdstageState> {
    clawdstage.0.clean_hooks().await?;
    clawdstage.0.state().await
}
