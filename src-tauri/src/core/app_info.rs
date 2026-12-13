//! App introspection commands: `app_info` (static facts) and `core_status`
//! (live state of core services). Used by the shell, overview and tray widget.

use serde::Serialize;
use tauri::{AppHandle, Manager, State};

use super::error::{AppError, AppResult};
use super::event_bus::{EventBus, EventBusStats};
use super::shell::{PALETTE_SHORTCUT_LABEL, ShellState};

/// Mirrored by `AppInfo` in `src/lib/tauri.ts`.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AppInfo {
    pub name: String,
    pub version: String,
    pub data_dir: String,
}

#[tauri::command]
pub fn app_info(app: AppHandle) -> AppResult<AppInfo> {
    let pkg = app.package_info();
    Ok(AppInfo {
        name: pkg.name.clone(),
        version: pkg.version.to_string(),
        data_dir: app.path().app_data_dir()?.display().to_string(),
    })
}

/// Opens the app data folder in Explorer. Takes no path from the webview.
#[tauri::command]
pub async fn open_data_dir(app: AppHandle) -> AppResult<()> {
    let dir = app.path().app_data_dir()?;
    tauri_plugin_opener::open_path(dir, None::<&str>)
        .map_err(|e| AppError::InvalidInput(format!("Klasör açılamadı: {e}")))
}

/// Mirrored by `CoreStatus` in `src/lib/tauri.ts`.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CoreStatus {
    pub event_bus: EventBusStats,
    pub global_shortcut: GlobalShortcutStatus,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GlobalShortcutStatus {
    pub accelerator: &'static str,
    pub registered: bool,
}

#[tauri::command]
pub fn core_status(bus: State<'_, EventBus>, shell: State<'_, ShellState>) -> AppResult<CoreStatus> {
    Ok(CoreStatus {
        event_bus: bus.stats(),
        global_shortcut: GlobalShortcutStatus {
            accelerator: PALETTE_SHORTCUT_LABEL,
            registered: shell.palette_shortcut_registered(),
        },
    })
}
