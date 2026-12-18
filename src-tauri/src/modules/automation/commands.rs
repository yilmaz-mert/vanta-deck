//! IPC commands of the automation module. Thin: each forwards to [`Automation`].
//! Mirrored in the `Commands` table of `src/lib/tauri.ts`.

use tauri::State;

use super::dry_run::DryRun;
use super::game_mode::{GameModeSettings, GameModeView};
use super::model::{EngineStatus, LogEntry, Rule, RuleInput, Template};
use super::service::Automation;
use crate::core::error::AppResult;

#[tauri::command]
pub async fn automation_rules(automation: State<'_, Automation>) -> AppResult<Vec<Rule>> {
    automation.rules().await
}

#[tauri::command]
pub async fn automation_add_rule(automation: State<'_, Automation>, rule: RuleInput) -> AppResult<Rule> {
    automation.add_rule(rule).await
}

/// One of the ready-made rules; `game_id` narrows the templates that take a game.
#[tauri::command]
pub async fn automation_add_template(automation: State<'_, Automation>, template: Template, game_id: Option<String>) -> AppResult<Rule> {
    automation.add_template(template, game_id).await
}

#[tauri::command]
pub async fn automation_set_rule_enabled(automation: State<'_, Automation>, id: String, enabled: bool) -> AppResult<()> {
    automation.set_enabled(id, enabled).await
}

#[tauri::command]
pub async fn automation_remove_rule(automation: State<'_, Automation>, id: String) -> AppResult<()> {
    automation.remove(id).await
}

/// The last 100 runs, newest first.
#[tauri::command]
pub async fn automation_logs(automation: State<'_, Automation>) -> AppResult<Vec<LogEntry>> {
    automation.logs().await
}

/// The power plan, the rules in force and a running sleep countdown.
#[tauri::command]
pub async fn automation_status(automation: State<'_, Automation>) -> AppResult<EngineStatus> {
    automation.status().await
}

/// "Test": what the rule would do on this PC, without doing it.
#[tauri::command]
pub async fn automation_test_rule(automation: State<'_, Automation>, id: String) -> AppResult<DryRun> {
    automation.test_rule(id).await
}

/// Cancels the sleep countdown; `false` = none was running.
#[tauri::command]
pub async fn automation_cancel_sleep(automation: State<'_, Automation>) -> AppResult<bool> {
    automation.cancel_sleep().await
}

/// Game mode (Step 16.16): whether it is on, what each part did, its settings.
/// Also the tray widget's: it asks each time it opens.
#[tauri::command]
pub async fn automation_game_mode(automation: State<'_, Automation>) -> AppResult<GameModeView> {
    automation.game_mode_view().await
}

/// Turns game mode on or off with the settings the user chose in the main
/// window. Also the tray widget's. Every change is undone when it goes off,
/// when the last game closes or when the app exits.
#[tauri::command]
pub async fn automation_set_game_mode(automation: State<'_, Automation>, on: bool) -> AppResult<GameModeView> {
    automation.set_game_mode(on).await
}

/// Main window only.
#[tauri::command]
pub async fn automation_save_game_mode(automation: State<'_, Automation>, settings: GameModeSettings) -> AppResult<GameModeView> {
    automation.save_game_mode(settings).await
}
