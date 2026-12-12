//! `app_info` — the first typed IPC command; used by the shell's ready screen.

use serde::Serialize;
use tauri::{AppHandle, Manager};

use super::error::AppResult;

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
