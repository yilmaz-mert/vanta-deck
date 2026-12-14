//! Vanta Deck — Tauri application entry point.
//!
//! Wiring only: plugins, shared state (the event bus), window-event routing
//! and the IPC command table. Domain behaviour lives in `modules/*`;
//! cross-cutting pieces in `core/*`. See `docs/ARCHITECTURE.md`.

mod core;
mod modules;

use tauri::{Manager, RunEvent};
use tracing_subscriber::EnvFilter;

use crate::core::db::{self, Db};
use crate::core::event_bus::{self, EventBus};
use crate::core::{app_info, appearance, secrets, shell, tray};
use crate::modules::cloud_save::{self, commands as cloud_cmd};
use crate::modules::feeds::{self, commands as feeds_cmd};
use crate::modules::indexer::{self, commands as indexer_cmd};
use crate::modules::library::{self, commands as lib_cmd};
use crate::modules::torrent::{self, commands as torrent_cmd};

/// Builds and runs the Tauri app. Returns only when the app exits.
pub fn run() {
    init_tracing();

    let bus = EventBus::new(event_bus::DEFAULT_CAPACITY);

    let result = tauri::Builder::default()
        .plugin(tauri_plugin_shell::init())
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_fs::init())
        .plugin(tauri_plugin_store::Builder::default().build())
        .plugin(tauri_plugin_global_shortcut::Builder::new().build())
        .setup({
            let bus = bus.clone();
            move |app| {
                secrets::init(&app.config().identifier);
                event_bus::spawn_event_logger(&bus);
                let data_dir = app.path().app_data_dir()?;
                std::fs::create_dir_all(&data_dir)?;
                let db = Db::open(&data_dir.join(db::DB_FILE))?;
                library::init(app.handle(), db.clone(), bus.clone(), &data_dir)?;
                feeds::init(app.handle(), db.clone(), bus.clone(), &data_dir)?;
                torrent::init(app.handle(), db.clone(), bus.clone(), &data_dir)?;
                indexer::init(app.handle(), db.clone(), bus.clone(), &data_dir)?;
                cloud_save::init(app.handle(), db, bus.clone(), &data_dir)?;
                // After every state a page may ask for, before anything that looks up a window.
                appearance::create_windows(app, &data_dir)?;
                tray::init(app.handle())?;
                shell::init(app.handle());
                tracing::info!("Vanta Deck ready");
                Ok(())
            }
        })
        .manage(bus)
        .on_window_event(|window, event| {
            shell::on_window_event(window, event);
            tray::on_window_event(window, event);
            appearance::on_window_event(window, event);
        })
        .invoke_handler(tauri::generate_handler![
            app_info::app_info,
            app_info::core_status,
            app_info::open_data_dir,
            appearance::get_appearance,
            appearance::set_appearance,
            shell::show_main_window,
            shell::hide_main_window,
            shell::quit_app,
            tray::toggle_tray_widget,
            lib_cmd::list_games,
            lib_cmd::scan_folder,
            lib_cmd::import_games,
            lib_cmd::add_game_manual,
            lib_cmd::update_game,
            lib_cmd::set_favorite,
            lib_cmd::remove_game,
            lib_cmd::launch_game,
            lib_cmd::running_games,
            lib_cmd::open_game_folder,
            lib_cmd::list_scan_roots,
            lib_cmd::remove_scan_root,
            lib_cmd::search_artwork_games,
            lib_cmd::list_artwork,
            lib_cmd::apply_artwork,
            lib_cmd::set_local_artwork,
            lib_cmd::clear_artwork,
            lib_cmd::steamgriddb_key_status,
            lib_cmd::set_steamgriddb_key,
            lib_cmd::delete_steamgriddb_key,
            lib_cmd::fetch_missing_artwork,
            lib_cmd::get_game_patch_notes,
            lib_cmd::open_patch_note,
            lib_cmd::open_patch_link,
            cloud_cmd::cloud_status,
            cloud_cmd::cloud_connect,
            cloud_cmd::cloud_cancel_connect,
            cloud_cmd::cloud_disconnect,
            cloud_cmd::cloud_update_settings,
            cloud_cmd::cloud_refresh_manifest,
            cloud_cmd::cloud_search_manifest,
            cloud_cmd::cloud_games,
            cloud_cmd::cloud_game_detail,
            cloud_cmd::cloud_detect_paths,
            cloud_cmd::cloud_add_path,
            cloud_cmd::cloud_remove_path,
            cloud_cmd::cloud_set_game_auto,
            cloud_cmd::cloud_backup_game,
            cloud_cmd::cloud_backup_all,
            cloud_cmd::cloud_scan_remote,
            cloud_cmd::cloud_unmatched,
            cloud_cmd::cloud_restore,
            cloud_cmd::cloud_set_game_ignored,
            cloud_cmd::cloud_scan_disk,
            cloud_cmd::cloud_archives,
            feeds_cmd::list_feeds,
            feeds_cmd::add_feed,
            feeds_cmd::set_feed_search_template,
            feeds_cmd::search_remote_feeds,
            feeds_cmd::remove_feed,
            feeds_cmd::list_feed_items,
            feeds_cmd::refresh_feeds,
            feeds_cmd::mark_feed_items_read,
            feeds_cmd::mark_all_feed_items_read,
            feeds_cmd::get_feed_settings,
            feeds_cmd::set_feed_settings,
            feeds_cmd::open_feed_item,
            feeds_cmd::download_feed_item,
            torrent_cmd::torrent_inspect,
            torrent_cmd::torrent_cancel_inspect,
            torrent_cmd::torrent_add,
            torrent_cmd::torrent_list,
            torrent_cmd::torrent_pause,
            torrent_cmd::torrent_resume,
            torrent_cmd::torrent_remove,
            torrent_cmd::torrent_open_folder,
            torrent_cmd::torrent_settings,
            torrent_cmd::set_torrent_settings,
            indexer_cmd::indexer_settings,
            indexer_cmd::set_indexer_settings,
            indexer_cmd::indexer_key_status,
            indexer_cmd::set_indexer_key,
            indexer_cmd::delete_indexer_key,
            indexer_cmd::indexer_test,
            indexer_cmd::indexer_search,
            indexer_cmd::download_indexer_result,
        ])
        .build(tauri::generate_context!());

    match result {
        Ok(app) => app.run(|app, event| {
            if let RunEvent::Exit = event {
                // Writes the downloads' resume data; bounded to 5 s.
                tauri::async_runtime::block_on(torrent::shutdown(app));
            }
        }),
        Err(err) => {
            tracing::error!(error = %err, "Tauri runtime exited with an error");
            std::process::exit(1);
        }
    }
}

/// The torrent engine's task and tracker logs name peers' addresses and
/// tracker URLs (which may hold a passkey): only its warnings are kept.
const LOG_FILTER: &str =
    "info,vanta_deck_lib=debug,librqbit=warn,librqbit_dht=warn,librqbit_core=off,librqbit_tracker_comms=off";

fn init_tracing() {
    let filter = EnvFilter::try_from_default_env()
        .unwrap_or_else(|_| EnvFilter::new(LOG_FILTER));
    // `try_init` so a second call (e.g. from tests) is a no-op, not a panic.
    let _ = tracing_subscriber::fmt().with_env_filter(filter).try_init();
}
