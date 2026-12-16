//! IPC commands of the network module. Thin: each forwards to [`Network`].
//! Mirrored in the `Commands` table of `src/lib/tauri.ts`.

use tauri::State;

use super::Network;
use super::dpi::Dpi;
use super::model::{CustomInput, DnsChange, DnsState, NetworkServices, ProbeReport, ProfileId};
use crate::core::error::AppResult;

/// Connected adapters, their DNS servers and encryption, the profiles
/// (read-only, no admin rights).
#[tauri::command]
pub async fn network_get_dns_state(network: State<'_, Network>) -> AppResult<DnsState> {
    network.state().await
}

/// Puts a profile on one adapter, IPv4 and IPv6, behind a Windows UAC prompt.
/// `custom` is read only for the `custom` profile.
#[tauri::command]
pub async fn network_apply_dns(network: State<'_, Network>, interface_index: u32, profile: ProfileId, custom: Option<CustomInput>) -> AppResult<DnsChange> {
    network.apply(interface_index, profile, custom).await
}

/// Back to automatic (DHCP) DNS on one adapter, behind a Windows UAC prompt.
#[tauri::command]
pub async fn network_reset_dns(network: State<'_, Network>, interface_index: u32) -> AppResult<DnsChange> {
    network.reset(interface_index).await
}

/// Answer time of every encrypted DNS provider from this computer.
#[tauri::command]
pub async fn network_probe_dns(network: State<'_, Network>) -> AppResult<ProbeReport> {
    network.probe().await
}

/// Whether the DPI engine and the fan service (Phase 3B, not there yet) are
/// installed and running. Read-only; also for the tray widget.
#[tauri::command]
pub async fn network_service_status(dpi: State<'_, Dpi>) -> AppResult<NetworkServices> {
    Ok(NetworkServices { dpi: dpi.status().await?, ..NetworkServices::default() })
}
