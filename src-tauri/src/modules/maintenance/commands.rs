//! IPC commands of the maintenance module. Thin: each forwards to [`Maintenance`].
//! Mirrored in the `Commands` table of `src/lib/tauri.ts`.

use tauri::State;

use super::Maintenance;
use super::caches::{CacheId, CacheTarget, CleanReport};
use super::runtimes::{RuntimeId, RuntimeStatus};
use super::stats::MaintenanceStats;
use super::system::Readiness;
use crate::core::error::AppResult;

/// Visual C++, .NET Desktop and DirectX runtimes (read-only).
#[tauri::command]
pub async fn maintenance_runtimes(maintenance: State<'_, Maintenance>) -> AppResult<Vec<RuntimeStatus>> {
    maintenance.runtimes().await
}

/// Opens the runtime's official Microsoft download page; the address is chosen in Rust.
#[tauri::command]
pub async fn maintenance_open_runtime_download(maintenance: State<'_, Maintenance>, id: RuntimeId) -> AppResult<()> {
    maintenance.open_runtime_download(id).await
}

/// Opens Settings → Apps → Installed apps of Windows; a fixed address.
#[tauri::command]
pub async fn maintenance_open_installed_apps(maintenance: State<'_, Maintenance>) -> AppResult<()> {
    maintenance.open_installed_apps().await
}

/// What each safe cache target would free now (read-only).
#[tauri::command]
pub async fn maintenance_scan_caches(maintenance: State<'_, Maintenance>) -> AppResult<Vec<CacheTarget>> {
    maintenance.scan_caches().await
}

/// Cleans the targets the user picked and confirmed.
#[tauri::command]
pub async fn maintenance_clean_caches(maintenance: State<'_, Maintenance>, ids: Vec<CacheId>) -> AppResult<CleanReport> {
    maintenance.clean_caches(ids).await
}

/// Total space the cache cleans have freed so far (read-only).
#[tauri::command]
pub async fn maintenance_stats(maintenance: State<'_, Maintenance>) -> AppResult<MaintenanceStats> {
    maintenance.stats().await
}

/// Game Mode, HAGS, the active power plan and the startup programs (read-only).
#[tauri::command]
pub async fn maintenance_readiness(maintenance: State<'_, Maintenance>) -> AppResult<Readiness> {
    maintenance.readiness().await
}
