//! Declaring the app's commands here makes them subject to capabilities:
//! each window may call only the `allow-<command>` permissions its file in
//! `capabilities/` lists (instead of every command being open to every window).
//! Keep in step with `generate_handler!` in `src/lib.rs`.
//!
//! It also pins the `arc-unpack-vanta` sidecar (Step 4.6c): the SHA-256 from
//! `sidecars/arc-unpack.lock.json` becomes `VANTA_ARC_UNPACK_SHA256` (its
//! size `VANTA_ARC_UNPACK_SIZE`), which the app checks the binary against
//! before every start (`core::sidecar`). A release build
//! fails when `binaries/arc-unpack-vanta-<target>.exe` is missing or differs
//! (`pnpm sidecar:fetch` puts the pinned one there).
//!
//! The DPI service (Step 8.2b) and the hardware service (Step 9.2) are our own
//! builds, so their pins are taken from the files themselves: `pnpm tauri
//! dev|build` builds them into `binaries/` first. Plain `cargo` does not need
//! them: the app then says that it was built without them.

use std::error::Error;
use std::path::PathBuf;

use sha2::{Digest, Sha256};

const COMMANDS: &[&str] = &[
    // core
    "app_info",
    "core_status",
    "open_data_dir",
    "diagnostics_report",
    "diagnostics_open_log_dir",
    "app_start_with_windows",
    "app_set_start_with_windows",
    "get_appearance",
    "set_appearance",
    "show_main_window",
    "hide_main_window",
    "quit_app",
    "confirm_quit",
    "splash_show",
    "splash_done",
    "main_ready",
    "main_sleep_answer",
    "take_missed_events",
    "toggle_tray_widget",
    "tray_widget_ready",
    "page_failed",
    // library
    "list_games",
    "scan_folder",
    "import_games",
    "add_game_manual",
    "update_game",
    "set_favorite",
    "library_set_play_state",
    "library_shortcut",
    "library_set_shortcut",
    "library_answer_copies",
    "set_run_as_admin",
    "library_find_store_games",
    "library_import_store_games",
    "library_set_launch_via_store",
    "get_library_settings",
    "set_library_settings",
    "library_steam_accounts",
    "library_set_steam_accounts",
    "remove_game",
    "launch_game",
    "running_games",
    "open_game_folder",
    "list_scan_roots",
    "remove_scan_root",
    "library_ignored_paths",
    "library_ignore_path",
    "library_ignore_game",
    "library_unignore_path",
    "search_artwork_games",
    "list_artwork",
    "apply_artwork",
    "set_local_artwork",
    "clear_artwork",
    "steamgriddb_key_status",
    "set_steamgriddb_key",
    "delete_steamgriddb_key",
    "open_steamgriddb_key_page",
    "fetch_missing_artwork",
    "get_game_patch_notes",
    "open_patch_note",
    "open_patch_link",
    "library_update_game_extras",
    "library_get_pcgw_info",
    "library_open_reference_link",
    "library_list_screenshots",
    "library_prepare_screenshot_thumb",
    "library_prepare_screenshot_preview",
    "library_open_screenshot_folder",
    "library_move_game",
    "library_cancel_game_move",
    "library_uninstall_plan",
    "library_uninstall",
    "library_reveal_folder",
    // cloud save
    "cloud_status",
    "cloud_connect",
    "cloud_cancel_connect",
    "cloud_reopen_consent",
    "cloud_disconnect",
    "cloud_update_settings",
    "cloud_refresh_manifest",
    "cloud_search_manifest",
    "cloud_games",
    "cloud_game_detail",
    "cloud_detect_paths",
    "cloud_add_path",
    "cloud_remove_path",
    "cloud_set_game_auto",
    "cloud_backup_game",
    "cloud_backup_all",
    "cloud_save_cancel_backup",
    "cloud_save_cancel_all_backups",
    "cloud_scan_remote",
    "cloud_unmatched",
    "cloud_link_backup",
    "cloud_delete_backup",
    "cloud_restore",
    "cloud_set_game_ignored",
    "cloud_scan_disk",
    "cloud_archives",
    // catalog (Step 5.1)
    "catalog_list_sources",
    "catalog_add_source",
    "catalog_remove_source",
    "catalog_toggle_source",
    "catalog_refresh_sources",
    "catalog_query",
    "catalog_resolve_covers",
    "catalog_download_item",
    "catalog_open_link",
    "catalog_suggested",
    "catalog_tool_state",
    "catalog_tool_open",
    "catalog_dismiss_switched_off",
    // watch_catalog
    "watch_catalog_state",
    "watch_catalog_open",
    "watch_catalog_refresh",
    "watch_catalog_list",
    "watch_catalog_detail",
    "watch_catalog_covers",
    "watch_catalog_download",
    "torrent_inspect",
    "torrent_cancel_inspect",
    "torrent_add",
    "torrent_destination_space",
    "torrent_list",
    "torrent_pause",
    "torrent_pause_all",
    "torrent_resume_all",
    "torrent_resume",
    "torrent_remove",
    "torrent_open_folder",
    "torrent_release",
    "torrent_completed_list",
    "torrent_completed_remove",
    "torrent_delete_setup",
    "torrent_completed_open_folder",
    "torrent_install_target",
    "torrent_place_ready",
    "torrent_cancel_place",
    "torrent_film_look",
    "torrent_film_take",
    "torrent_film_cancel",
    "torrent_verify_setup",
    "torrent_install_start",
    "torrent_install_status",
    "torrent_install_dismiss",
    "torrent_install_probe",
    "torrent_install_cancel",
    "torrent_install_partial_info",
    "torrent_install_clean_partial",
    "torrent_verify_installed",
    "torrent_set_install_plan",
    "torrent_cancel_auto_install",
    "torrent_retry_auto_install",
    "torrent_settings",
    "set_torrent_settings",
    // storage (Step 4)
    "storage_drives",
    "storage_games",
    "storage_scan_folder",
    "storage_cancel_scan",
    "storage_open_folder",
    // maintenance (Step 4)
    "maintenance_runtimes",
    "maintenance_open_runtime_download",
    "maintenance_open_installed_apps",
    "maintenance_scan_caches",
    "maintenance_clean_caches",
    "maintenance_stats",
    "maintenance_readiness",
    // automation (Step 4)
    "automation_rules",
    "automation_add_rule",
    "automation_add_template",
    "automation_set_rule_enabled",
    "automation_remove_rule",
    "automation_logs",
    "automation_status",
    "automation_test_rule",
    "automation_cancel_sleep",
    // game mode (Step 16.16)
    "automation_game_mode",
    "automation_set_game_mode",
    "automation_save_game_mode",
    // network (Step 8.1)
    "network_get_dns_state",
    "network_apply_dns",
    "network_reset_dns",
    "network_probe_dns",
    "network_service_status",
    // network: the DPI engine (Step 8.2b)
    "network_get_dpi_state",
    "network_install_dpi",
    "network_uninstall_dpi",
    "network_start_dpi",
    "network_stop_dpi",
    "network_update_dpi_config",
    "network_set_dpi_domain",
    "network_manage_auto_learned",
    "network_test_dpi_access",
    "network_find_best_dpi_profile",
    // hardware and fans (Step 9.2)
    "hardware_get_state",
    "hardware_next_telemetry",
    "hardware_install",
    "hardware_uninstall",
    "hardware_start",
    "hardware_stop",
    "hardware_set_profile",
    "hardware_set_fans",
    "hardware_set_fan_label",
    "hardware_set_fan_order",
    "hardware_set_fan_protected",
    "hardware_set_start_on_boot",
    "hardware_boost",
    "hardware_identify_fan",
    "hardware_calibrate",
    "clawdstage_state",
    "clawdstage_install",
    "clawdstage_uninstall",
    "clawdstage_switch",
    "clawdstage_pause",
    "clawdstage_set_pause_in_games",
    "clawdstage_change",
    "clawdstage_hide",
    "clawdstage_set_hooks",
    "clawdstage_clean_hooks",
    "clawdstage_look_for_update",
    "clawdstage_update",
    "clawdstage_update_notice",
    "player_state",
    "player_install",
    "player_episodes",
    "player_play",
    "player_call",
    "set_player_settings",
    "media_list",
    "media_title",
    "media_look",
    "media_rename",
    "media_merge",
    "media_mark",
    "media_place_file",
    "media_reveal",
    "media_roots",
    "media_root_remove",
    "media_scan",
    "media_scan_cancel",
    "media_scan_add",
    "media_leave_out",
    "update_status",
    "update_check",
    "update_install",
    "update_set_auto_check",
    "update_open_notes",
];

/// The only target the lock file pins a binary for.
const SIDECAR_TARGET: &str = "x86_64-pc-windows-msvc";
const SIDECAR_LOCK: &str = "sidecars/arc-unpack.lock.json";

/// Hands the pinned SHA-256 to the app; refuses a release build without the
/// pinned binary next to it (Tauri bundles it from `externalBin`).
fn pin_sidecar() -> Result<(), Box<dyn Error>> {
    println!("cargo:rerun-if-changed={SIDECAR_LOCK}");
    let lock: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(SIDECAR_LOCK)?)?;
    let sha256 = lock
        .get("sha256")
        .and_then(serde_json::Value::as_str)
        .filter(|s| s.len() == 64 && s.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)))
        .ok_or("arc-unpack.lock.json: sha256 must be 64 lowercase hex digits")?;
    let size = lock.get("size").and_then(serde_json::Value::as_u64).filter(|s| *s > 0).ok_or("arc-unpack.lock.json: size must be a byte count")?;
    let target = std::env::var("TARGET")?;
    if target != SIDECAR_TARGET {
        return Err(format!("the arc-unpack-vanta sidecar is pinned for {SIDECAR_TARGET} only, not {target}").into());
    }
    let binary = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR")?).join("binaries").join(format!("arc-unpack-vanta-{target}.exe"));
    println!("cargo:rerun-if-changed={}", binary.display());
    println!("cargo:rustc-env=VANTA_ARC_UNPACK_SHA256={sha256}");
    println!("cargo:rustc-env=VANTA_ARC_UNPACK_SIZE={size}");
    println!("cargo:rustc-env=VANTA_ARC_UNPACK_DEV_PATH={}", binary.display());
    let bytes = std::fs::read(&binary)
        .map_err(|e| format!("{} is missing ({e}); run `pnpm sidecar:fetch`", binary.display()))?;
    let actual: String = Sha256::digest(&bytes).iter().map(|b| format!("{b:02x}")).collect();
    if actual != sha256 {
        let message = format!("{} has SHA-256 {actual}, the lock pins {sha256}; run `pnpm sidecar:fetch`", binary.display());
        if std::env::var("PROFILE")? == "release" {
            return Err(message.into());
        }
        println!("cargo:warning={message} (the app refuses to start it)");
    }
    Ok(())
}

/// Takes the SHA-256 and size of a service `pnpm tauri …` built (`name` is its
/// package, `key` the start of the variables' names); empty when there is none.
fn pin_service(name: &str, key: &str) -> Result<(), Box<dyn Error>> {
    let binary = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR")?).join("binaries").join(format!("{name}-{SIDECAR_TARGET}.exe"));
    println!("cargo:rerun-if-changed={}", binary.display());
    println!("cargo:rustc-env={key}_DEV_PATH={}", binary.display());
    let (sha256, size) = match std::fs::read(&binary) {
        Ok(bytes) => (Sha256::digest(&bytes).iter().map(|b| format!("{b:02x}")).collect(), bytes.len().to_string()),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
            if std::env::var("PROFILE")? == "release" {
                println!("cargo:warning={} is missing: this build cannot install {name} (`pnpm tauri build` builds it)", binary.display());
            }
            (String::new(), String::new())
        }
        Err(err) => return Err(format!("{}: {err}", binary.display()).into()),
    };
    println!("cargo:rustc-env={key}_SHA256={sha256}");
    println!("cargo:rustc-env={key}_SIZE={size}");
    Ok(())
}

fn main() -> Result<(), Box<dyn Error>> {
    // The icons are embedded into the exe; without this a changed icon keeps the old one.
    println!("cargo:rerun-if-changed=icons");
    pin_sidecar()?;
    pin_service("vanta-dpi-service", "VANTA_DPI_SERVICE")?;
    pin_service("vanta-hw-service", "VANTA_HW_SERVICE")?;
    tauri_build::try_build(
        tauri_build::Attributes::new().app_manifest(tauri_build::AppManifest::new().commands(COMMANDS)),
    )?;
    Ok(())
}
