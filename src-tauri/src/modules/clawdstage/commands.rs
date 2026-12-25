//! IPC commands of the ClawdStage module. Thin: each forwards to
//! [`Clawdstage`]. Mirrored in the `Commands` table of `src/lib/tauri.ts`;
//! `main` window only. None takes a path, an address or a port.

use tauri::{AppHandle, State};

use super::Clawdstage;
use super::model::{CardChanges, ClawdstageState};
use crate::core::error::AppResult;

/// Status, and what the running ClawdStage shows. Asked at most once a second
/// while its section is on the screen.
#[tauri::command]
pub async fn clawdstage_state(clawdstage: State<'_, Clawdstage>) -> AppResult<ClawdstageState> {
    clawdstage.engine.state().await
}

/// Downloads the pinned program with its licences. Starts nothing.
#[tauri::command]
pub async fn clawdstage_install(clawdstage: State<'_, Clawdstage>) -> AppResult<ClawdstageState> {
    clawdstage.engine.install().await?;
    clawdstage.engine.state().await
}

/// Ends it, takes its hooks out and deletes it.
#[tauri::command]
pub async fn clawdstage_uninstall(clawdstage: State<'_, Clawdstage>, delete_settings: bool) -> AppResult<ClawdstageState> {
    clawdstage.engine.remove(delete_settings).await?;
    clawdstage.engine.state().await
}

/// `agree`: the user has just accepted the hooks in the consent window.
#[tauri::command]
pub async fn clawdstage_switch(clawdstage: State<'_, Clawdstage>, on: bool, agree: bool) -> AppResult<ClawdstageState> {
    clawdstage.engine.switch(on, agree).await?;
    clawdstage.engine.state().await
}

#[tauri::command]
pub async fn clawdstage_pause(clawdstage: State<'_, Clawdstage>, on: bool) -> AppResult<ClawdstageState> {
    clawdstage.engine.pause(on).await?;
    clawdstage.engine.state().await
}

#[tauri::command]
pub async fn clawdstage_set_pause_in_games(clawdstage: State<'_, Clawdstage>, on: bool) -> AppResult<ClawdstageState> {
    clawdstage.engine.set_pause_in_games(on).await?;
    clawdstage.engine.state().await
}

/// What the card shows: the named settings only.
#[tauri::command]
pub async fn clawdstage_change(clawdstage: State<'_, Clawdstage>, changes: CardChanges) -> AppResult<ClawdstageState> {
    clawdstage.engine.change(&changes).await?;
    clawdstage.engine.state().await
}

/// Hides a project (a full path or a folder's name) from the card, or shows it again.
#[tauri::command]
pub async fn clawdstage_hide(clawdstage: State<'_, Clawdstage>, entry: String, hidden: bool) -> AppResult<ClawdstageState> {
    clawdstage.engine.hide(&entry, hidden).await?;
    clawdstage.engine.state().await
}

/// `on`: only after the user's yes in the consent window.
#[tauri::command]
pub async fn clawdstage_set_hooks(clawdstage: State<'_, Clawdstage>, on: bool) -> AppResult<ClawdstageState> {
    clawdstage.engine.set_hooks(on).await?;
    clawdstage.engine.state().await
}

/// Asks whether there is a newer one: only while it is on, only if the user
/// lets Vanta Deck look for updates, and not more often than every ten minutes.
#[tauri::command]
pub async fn clawdstage_look_for_update(app: AppHandle, clawdstage: State<'_, Clawdstage>) -> AppResult<ClawdstageState> {
    if (clawdstage.may_ask)(&app) {
        clawdstage.engine.look_for_update().await?;
    }
    clawdstage.engine.state().await
}

/// Puts the newer version in the place of this one. One that does not start
/// is an error, and the old one is back.
#[tauri::command]
pub async fn clawdstage_update(clawdstage: State<'_, Clawdstage>) -> AppResult<ClawdstageState> {
    clawdstage.engine.update().await?;
    clawdstage.engine.state().await
}

/// The newer version the user has not been told of yet; once.
#[tauri::command]
pub async fn clawdstage_update_notice(clawdstage: State<'_, Clawdstage>) -> AppResult<Option<String>> {
    clawdstage.engine.update_notice().await
}

/// Takes out the hooks a process that was killed has left.
#[tauri::command]
pub async fn clawdstage_clean_hooks(clawdstage: State<'_, Clawdstage>) -> AppResult<ClawdstageState> {
    clawdstage.engine.clean_hooks().await?;
    clawdstage.engine.state().await
}
