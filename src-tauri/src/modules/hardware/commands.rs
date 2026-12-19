//! IPC commands of the hardware module. Thin: each forwards to [`Hardware`].
//! Mirrored in the `Commands` table of `src/lib/tauri.ts`; `main` window only.

use std::sync::Arc;
use std::time::Duration;

use tauri::{State, WebviewWindow};

use super::Hardware;
use super::model::{FanChanges, HardwareState, Telemetry, UninstallReport};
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
    while !seen(&window).await? {
        tokio::time::sleep(Duration::from_secs(1)).await;
    }
    hardware.next_telemetry(after).await
}

/// Whether the window is neither hidden nor minimized. Asks the main thread,
/// so off the async workers.
async fn seen(window: &WebviewWindow) -> AppResult<bool> {
    let window = window.clone();
    tauri::async_runtime::spawn_blocking(move || Ok(window.is_visible()? && !window.is_minimized()?)).await?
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

/// How some fans behave in one profile; `null`: as the profile's other fans.
/// Saved together, and the running service is told once.
#[tauri::command]
pub async fn hardware_set_fans(hardware: State<'_, Hardware>, profile: String, changes: FanChanges) -> AppResult<HardwareState> {
    hardware.set_fans(profile, changes).await
}

/// The user's own name for a fan, and whether its socket is shown.
#[tauri::command]
pub async fn hardware_set_fan_label(hardware: State<'_, Hardware>, fan: String, name: Option<String>, hidden: bool) -> AppResult<HardwareState> {
    hardware.set_label(fan, name, hidden).await
}

/// The list's order, by fan id. Fans it does not name come last.
#[tauri::command]
pub async fn hardware_set_fan_order(hardware: State<'_, Hardware>, fans: Vec<String>) -> AppResult<HardwareState> {
    hardware.set_order(fans).await
}

/// A fan that must never stand still, in no profile.
#[tauri::command]
pub async fn hardware_set_fan_protected(hardware: State<'_, Hardware>, fan: String, on: bool) -> AppResult<HardwareState> {
    hardware.set_protected(fan, on).await
}

/// Whether Windows starts the service itself, behind one UAC prompt.
#[tauri::command]
pub async fn hardware_set_start_on_boot(hardware: State<'_, Hardware>, on: bool) -> AppResult<HardwareState> {
    hardware.set_start_on_boot(on).await
}

/// Every controllable fan at full speed for a while; 0 ends it.
#[tauri::command]
pub async fn hardware_boost(hardware: State<'_, Hardware>, seconds: u32) -> AppResult<()> {
    hardware.boost(seconds).await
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
