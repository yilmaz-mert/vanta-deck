//! IPC commands of the DPI engine. Thin: each forwards to [`Dpi`]. Mirrored in
//! the `Commands` table of `src/lib/tauri.ts`; `main` window only.

use tauri::State;

use super::Dpi;
use super::model::{AccessReport, DomainEdit, DpiSettings, DpiState, LearnedAction, ProfileSearch, Tier, UninstallReport};
use crate::core::error::AppResult;

/// Status, live counters, lists, other tools of the kind, DNS encryption
/// (read-only, no admin rights).
#[tauri::command]
pub async fn network_get_dpi_state(dpi: State<'_, Dpi>) -> AppResult<DpiState> {
    dpi.state().await
}

/// Downloads the pinned WinDivert release and installs (repairs, updates) the
/// service, behind one Windows UAC prompt.
#[tauri::command]
pub async fn network_install_dpi(dpi: State<'_, Dpi>) -> AppResult<DpiState> {
    dpi.install().await
}

/// Removes the service and its folders, behind one Windows UAC prompt.
#[tauri::command]
pub async fn network_uninstall_dpi(dpi: State<'_, Dpi>) -> AppResult<UninstallReport> {
    dpi.uninstall().await
}

/// Starts the service (no UAC prompt). Refused while another tool of the kind
/// runs, unless `despite_others`.
#[tauri::command]
pub async fn network_start_dpi(dpi: State<'_, Dpi>, despite_others: bool) -> AppResult<DpiState> {
    dpi.start(despite_others).await
}

/// Stops the service (no UAC prompt).
#[tauri::command]
pub async fn network_stop_dpi(dpi: State<'_, Dpi>) -> AppResult<DpiState> {
    dpi.stop().await
}

/// Saves the settings; a running service follows by itself. Only a changed
/// "start with Windows" shows a UAC prompt.
#[tauri::command]
pub async fn network_update_dpi_config(dpi: State<'_, Dpi>, settings: DpiSettings) -> AppResult<DpiState> {
    dpi.update(settings).await
}

/// Adds or removes an own name, or switches a built-in one on or off.
#[tauri::command]
pub async fn network_set_dpi_domain(dpi: State<'_, Dpi>, domain: String, tier: Tier, edit: DomainEdit) -> AppResult<DpiState> {
    dpi.edit_domain(domain, tier, edit).await
}

/// What to do with a name the service learned by itself.
#[tauri::command]
pub async fn network_manage_auto_learned(dpi: State<'_, Dpi>, domain: String, action: LearnedAction) -> AppResult<DpiState> {
    dpi.manage_learned(domain, action).await
}

/// Whether Discord and e-Devlet open now, and how fast.
#[tauri::command]
pub async fn network_test_dpi_access(dpi: State<'_, Dpi>) -> AppResult<AccessReport> {
    dpi.test_access().await
}

/// Tries the ready-made profiles one after another on the running service and
/// suggests one; the profile of before is in force again afterwards.
#[tauri::command]
pub async fn network_find_best_dpi_profile(dpi: State<'_, Dpi>) -> AppResult<ProfileSearch> {
    dpi.find_best_profile().await
}
