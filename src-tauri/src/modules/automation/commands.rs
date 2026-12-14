//! IPC commands of the automation module. Thin: each forwards to [`Automation`].
//! Mirrored in the `Commands` table of `src/lib/tauri.ts`.

use tauri::State;

use super::model::{LogEntry, Rule, RuleInput, Template};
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

/// One of the ready-made "game mode" rules.
#[tauri::command]
pub async fn automation_add_template(automation: State<'_, Automation>, template: Template) -> AppResult<Rule> {
    automation.add_template(template).await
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
