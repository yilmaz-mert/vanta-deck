//! IPC commands of the hardware module. Thin: each forwards to [`Hardware`].
//! Mirrored in the `Commands` table of `src/lib/tauri.ts`; `main` window only.

use std::sync::Arc;
use std::time::Duration;

use tauri::{State, WebviewWindow};
use vanta_hw_service::config::FanSettings;

use super::Hardware;
use super::model::{HardwareState, Telemetry, UninstallReport};
use crate::core::error::AppResult;

/// Status, profiles, fan names (read-only, no admin rights).
#[tauri::command]
pub async fn hardware_get_state(hardware: State<'_, Hardware>) -> AppResult<HardwareState> {
    hardware.state().await
}

/// The latest measurement, once it is another one than `after`: the page asks
/// again with each answer. Without the service the app measures by itself.
/// Nothing is measured for a window nobody can see.
#[tauri::command]
pub async fn hardware_next_telemetry(window: WebviewWindow, hardware: State<'_, Hardware>, after: Option<u64>) -> AppResult<Arc<Telemetry>> {
    while !window.is_visible()? || window.is_minimized()? {
        tokio::time::sleep(Duration::from_secs(1)).await;
    }
    hardware.next_telemetry(after).await
}

/// Downloads the pinned PawnIO files and installs (repairs, updates) the
/// service, behind one Windows UAC prompt.
#[tauri::command]
pub async fn hardware_install(hardware: State<'_, Hardware>) -> AppResult<HardwareState> {
    hardware.install().await
}

/// Gives the fans back to the BIOS and removes the service and its folders,
/// behind one Windows UAC prompt. PawnIO stays.
#[tauri::command]
pub async fn hardware_uninstall(hardware: State<'_, Hardware>) -> AppResult<UninstallReport> {
    hardware.uninstall().await
}

/// Starts the service (no UAC prompt).
#[tauri::command]
pub async fn hardware_start(hardware: State<'_, Hardware>) -> AppResult<HardwareState> {
    hardware.start().await
}

/// Stops the service (no UAC prompt); the fans are the BIOS's again.
#[tauri::command]
pub async fn hardware_stop(hardware: State<'_, Hardware>) -> AppResult<HardwareState> {
    hardware.stop().await
}

/// Also ends a pause and a rule's profile.
#[tauri::command]
pub async fn hardware_set_profile(hardware: State<'_, Hardware>, profile: String) -> AppResult<HardwareState> {
    hardware.set_profile(profile).await
}

/// How one fan behaves in one profile; `None`: as the profile's other fans.
#[tauri::command]
pub async fn hardware_set_fan_settings(hardware: State<'_, Hardware>, profile: String, fan: String, settings: Option<FanSettings>) -> AppResult<HardwareState> {
    hardware.set_fan(profile, fan, settings).await
}

/// The user's own name for a fan, and whether its socket is shown.
#[tauri::command]
pub async fn hardware_set_fan_label(hardware: State<'_, Hardware>, fan: String, name: Option<String>, hidden: bool) -> AppResult<HardwareState> {
    hardware.set_label(fan, name, hidden).await
}

/// Every controllable fan at full speed for a while; 0 ends it.
#[tauri::command]
pub async fn hardware_boost(hardware: State<'_, Hardware>, seconds: u32) -> AppResult<()> {
    hardware.boost(seconds).await
}

/// Leaves every fan to the BIOS, or takes the profile up again.
#[tauri::command]
pub async fn hardware_pause(hardware: State<'_, Hardware>, paused: bool) -> AppResult<()> {
    hardware.pause(paused).await
}

/// Makes one fan loud for five seconds, so the user can find it.
#[tauri::command]
pub async fn hardware_identify_fan(hardware: State<'_, Hardware>, fan: String) -> AppResult<()> {
    hardware.identify(fan).await
}

/// Measures how slow these fans can turn; an empty list ends a running one.
#[tauri::command]
pub async fn hardware_calibrate(hardware: State<'_, Hardware>, fans: Vec<String>) -> AppResult<()> {
    hardware.calibrate(fans).await
}
