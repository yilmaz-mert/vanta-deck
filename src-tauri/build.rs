//! Declaring the app's commands here makes them subject to capabilities:
//! each window may call only the `allow-<command>` permissions its file in
//! `capabilities/` lists (instead of every command being open to every window).
//! Keep in step with `generate_handler!` in `src/lib.rs`.

const COMMANDS: &[&str] = &[
    // core
    "app_info",
    "core_status",
    "show_main_window",
    "hide_main_window",
    "quit_app",
    "toggle_tray_widget",
    // library
    "list_games",
    "scan_folder",
    "import_games",
    "add_game_manual",
    "update_game",
    "set_favorite",
    "remove_game",
    "launch_game",
    "running_games",
    "open_game_folder",
    "list_scan_roots",
    "remove_scan_root",
    "search_artwork_games",
    "list_artwork",
    "apply_artwork",
    "set_local_artwork",
    "clear_artwork",
    "steamgriddb_key_status",
    "set_steamgriddb_key",
    "delete_steamgriddb_key",
];

fn main() -> Result<(), Box<dyn std::error::Error>> {
    tauri_build::try_build(
        tauri_build::Attributes::new().app_manifest(tauri_build::AppManifest::new().commands(COMMANDS)),
    )?;
    Ok(())
}
