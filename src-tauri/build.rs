//! Declaring the app's commands here makes them subject to capabilities:
//! each window may call only the `allow-<command>` permissions its file in
//! `capabilities/` lists (instead of every command being open to every window).
//! Keep in step with `generate_handler!` in `src/lib.rs`.

const COMMANDS: &[&str] = &[
    // core
    "app_info",
    "core_status",
    "open_data_dir",
    "get_appearance",
    "set_appearance",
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
    "fetch_missing_artwork",
    "get_game_patch_notes",
    "open_patch_note",
    "open_patch_link",
    // cloud save
    "cloud_status",
    "cloud_connect",
    "cloud_cancel_connect",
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
    "cloud_scan_remote",
    "cloud_unmatched",
    "cloud_restore",
    "cloud_set_game_ignored",
    "cloud_scan_disk",
    "cloud_archives",
    "list_feeds",
    "add_feed",
    "remove_feed",
    "list_feed_items",
    "refresh_feeds",
    "mark_feed_items_read",
    "mark_all_feed_items_read",
    "get_feed_settings",
    "set_feed_settings",
    "open_feed_item",
    "download_feed_item",
    "torrent_inspect",
    "torrent_cancel_inspect",
    "torrent_add",
    "torrent_list",
    "torrent_pause",
    "torrent_resume",
    "torrent_remove",
    "torrent_open_folder",
    "torrent_settings",
    "set_torrent_settings",
];

fn main() -> Result<(), Box<dyn std::error::Error>> {
    // The icons are embedded into the exe; without this a changed icon keeps the old one.
    println!("cargo:rerun-if-changed=icons");
    tauri_build::try_build(
        tauri_build::Attributes::new().app_manifest(tauri_build::AppManifest::new().commands(COMMANDS)),
    )?;
    Ok(())
}
