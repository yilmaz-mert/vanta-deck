//! IPC commands of the automation module. Thin: each forwards to [`Automation`].
//! Mirrored in the `Commands` table of `src/lib/tauri.ts`.

use tauri::State;

use super::dry_run::DryRun;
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
