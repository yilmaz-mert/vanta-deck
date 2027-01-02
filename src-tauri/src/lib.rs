//! Vanta Deck — Tauri application entry point.
//!
//! Wiring only: plugins, shared state (the event bus), window-event routing
//! and the IPC command table. Domain behaviour lives in `modules/*`;
//! cross-cutting pieces in `core/*`. See `docs/ARCHITECTURE.md`.

mod core;
mod modules;

use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use tauri::{Manager, RunEvent};
use tokio::runtime::Runtime;

use crate::core::away_log::{self, AwayLog};
use crate::core::busy::Busy;
use crate::core::db::{self, Db};
use crate::core::error::AppResult;
use crate::core::event_bus::{self, DomainEvent, EventBus};
use crate::core::held_folders::HeldFolders;
use crate::core::playable::PlayableFiles;
use crate::core::timing::{self, Steps};
use crate::core::{app_info, appearance, autostart, diagnostics, logging, main_sleep, page_failure, play_request, retired, secrets, shell, splash, start_error, taskbar, tray, tray_menu};
use crate::modules::automation::{self, commands as auto_cmd};
use crate::modules::catalog::{self, commands as catalog_cmd};
use crate::modules::clawdstage::{self, commands as clawd_cmd};
use crate::modules::cloud_save::{self, commands as cloud_cmd};
use crate::modules::hardware::{self, commands as hw_cmd};
use crate::modules::library::{self, commands as lib_cmd};
use crate::modules::maintenance::{self, commands as maint_cmd};
use crate::modules::media::library::{self as media_library, commands as media_cmd};
use crate::modules::media::player::{self, commands as player_cmd};
use crate::modules::network::{self, commands as network_cmd, dpi::commands as dpi_cmd};
use crate::modules::storage::{self, commands as storage_cmd};
use crate::modules::torrent::{self, commands as torrent_cmd};
use crate::modules::update::{self, commands as update_cmd};
use crate::modules::watch_catalog::{self, commands as watch_cmd};

/// Builds and runs the Tauri app. Returns only when the app exits.
pub fn run() {
    let mut steps = Steps::begin();
    let context = tauri::generate_context!();
    // Kept until the app exits: dropping it writes out the log file's queue.
    let logging = logging::init(&context.config().identifier);
    logging::log_panics();
    own_background();
    let log_dir = logging.dir().map(Path::to_path_buf);
    // Shared with `setup`, which ends the process itself when the start fails.
    let logging = Arc::new(Mutex::new(Some(logging)));

    let bus = EventBus::new(event_bus::DEFAULT_CAPACITY);
    let busy = Busy::default();

    let result = tauri::Builder::default()
        // First: a second start ends inside this plugin, before any other
        // plugin or the `setup` below runs. It would otherwise close the play
        // session of a running game, put the power plan back and open the
        // downloads a second time. The app already running comes forward.
        .plugin(tauri_plugin_single_instance::init(|app, args, _cwd| {
            // A game's desktop shortcut: that game, not our window.
            if let Some(game_id) = play_request::game_to_play(&args) {
                app.state::<EventBus>().publish(DomainEvent::GameShortcutOpened { game_id });
                return;
            }
            // Windows starting us at sign-in while we already run: stay in the tray.
            if autostart::is_quiet(&args) {
                tracing::info!("started again by Windows sign-in: staying in the tray");
                return;
            }
            tracing::info!("started again: showing the window of the running app");
            if let Err(err) = shell::show_main(app) {
                tracing::warn!(error = %err, "could not show the main window for a second start");
            }
        }))
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_global_shortcut::Builder::new().build())
        // Used from Rust only: the webview has no `updater:*` permission.
        .plugin(update::plugin())
        .setup({
            let (bus, busy, logging) = (bus.clone(), busy.clone(), Arc::clone(&logging));
            move |app| {
                if let Err(err) = start(app, &bus, &busy, log_dir.as_deref(), &mut steps) {
                    tracing::error!(error = %err, "the app could not start");
                    // The box may stay open for hours. What already runs must
                    // not go on behind it: installs, rules, sleep.
                    wind_down(app.handle());
                    stop_background();
                    start_error::tell(app.handle(), &err, log_dir.as_deref());
                    close_log(&logging);
                    // Handed on, it would only become a panic inside Tauri.
                    std::process::exit(1);
                }
                Ok(())
            }
        })
        .manage(bus)
        .manage(busy)
        .manage(taskbar::Taskbar::default())
        .manage(tray_menu::TrayWords::default())
        .manage(shell::ShellState::default())
        .manage(AwayLog::default())
        .on_window_event(|window, event| {
            shell::on_window_event(window, event);
            splash::on_window_event(window, event);
            tray::on_window_event(window, event);
            taskbar::on_window_event(window, event);
            appearance::on_window_event(window, event);
            main_sleep::on_window_event(window, event);
            library::on_window_event(window, event);
        })
        .invoke_handler(tauri::generate_handler![
            app_info::app_info,
            app_info::core_status,
            app_info::open_data_dir,
            diagnostics::diagnostics_report,
            diagnostics::diagnostics_open_log_dir,
            autostart::app_start_with_windows,
            autostart::app_set_start_with_windows,
            appearance::get_appearance,
            appearance::set_appearance,
            shell::show_main_window,
            shell::hide_main_window,
            shell::quit_app,
            shell::confirm_quit,
            splash::splash_show,
            splash::splash_done,
            splash::main_ready,
            main_sleep::main_sleep_answer,
            away_log::take_missed_events,
            tray::toggle_tray_widget,
            tray::tray_widget_ready,
            page_failure::page_failed,
            lib_cmd::list_games,
            lib_cmd::scan_folder,
            lib_cmd::import_games,
            lib_cmd::add_game_manual,
            lib_cmd::update_game,
            lib_cmd::set_favorite,
            lib_cmd::library_set_play_state,
            lib_cmd::library_answer_copies,
            lib_cmd::set_run_as_admin,
            lib_cmd::library_shortcut,
            lib_cmd::library_set_shortcut,
            lib_cmd::library_find_store_games,
            lib_cmd::library_import_store_games,
            lib_cmd::library_set_launch_via_store,
            lib_cmd::get_library_settings,
            lib_cmd::set_library_settings,
            lib_cmd::library_steam_accounts,
            lib_cmd::library_set_steam_accounts,
            lib_cmd::remove_game,
            lib_cmd::launch_game,
            lib_cmd::running_games,
            lib_cmd::open_game_folder,
            lib_cmd::list_scan_roots,
            lib_cmd::remove_scan_root,
            lib_cmd::library_ignored_paths,
            lib_cmd::library_ignore_path,
            lib_cmd::library_ignore_game,
            lib_cmd::library_unignore_path,
            lib_cmd::search_artwork_games,
            lib_cmd::list_artwork,
            lib_cmd::apply_artwork,
            lib_cmd::set_local_artwork,
            lib_cmd::clear_artwork,
            lib_cmd::steamgriddb_key_status,
            lib_cmd::set_steamgriddb_key,
            lib_cmd::delete_steamgriddb_key,
            lib_cmd::open_steamgriddb_key_page,
            lib_cmd::fetch_missing_artwork,
            lib_cmd::get_game_patch_notes,
            lib_cmd::open_patch_note,
            lib_cmd::open_patch_link,
            lib_cmd::library_update_game_extras,
            lib_cmd::library_get_pcgw_info,
            lib_cmd::library_open_reference_link,
            lib_cmd::library_list_screenshots,
            lib_cmd::library_prepare_screenshot_thumb,
            lib_cmd::library_prepare_screenshot_preview,
            lib_cmd::library_open_screenshot_folder,
            lib_cmd::library_move_game,
            lib_cmd::library_cancel_game_move,
            lib_cmd::library_uninstall_plan,
            lib_cmd::library_uninstall,
            lib_cmd::library_reveal_folder,
            cloud_cmd::cloud_status,
            cloud_cmd::cloud_connect,
            cloud_cmd::cloud_cancel_connect,
            cloud_cmd::cloud_reopen_consent,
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
            cloud_cmd::cloud_save_cancel_backup,
            cloud_cmd::cloud_save_cancel_all_backups,
            cloud_cmd::cloud_scan_remote,
            cloud_cmd::cloud_unmatched,
            cloud_cmd::cloud_link_backup,
            cloud_cmd::cloud_delete_backup,
            cloud_cmd::cloud_restore,
            cloud_cmd::cloud_set_game_ignored,
            cloud_cmd::cloud_scan_disk,
            cloud_cmd::cloud_archives,
            catalog_cmd::catalog_list_sources,
            catalog_cmd::catalog_add_source,
            catalog_cmd::catalog_remove_source,
            catalog_cmd::catalog_toggle_source,
            catalog_cmd::catalog_refresh_sources,
            catalog_cmd::catalog_query,
            catalog_cmd::catalog_resolve_covers,
            catalog_cmd::catalog_download_item,
            catalog_cmd::catalog_open_link,
            catalog_cmd::catalog_suggested,
            catalog_cmd::catalog_tool_state,
            catalog_cmd::catalog_tool_open,
            catalog_cmd::catalog_dismiss_switched_off,
            torrent_cmd::torrent_inspect,
            torrent_cmd::torrent_cancel_inspect,
            torrent_cmd::torrent_add,
            torrent_cmd::torrent_destination_space,
            torrent_cmd::torrent_list,
            torrent_cmd::torrent_pause,
            torrent_cmd::torrent_pause_all,
            torrent_cmd::torrent_resume_all,
            torrent_cmd::torrent_resume,
            torrent_cmd::torrent_remove,
            torrent_cmd::torrent_open_folder,
            torrent_cmd::torrent_release,
            torrent_cmd::torrent_completed_list,
            torrent_cmd::torrent_completed_remove,
            torrent_cmd::torrent_delete_setup,
            torrent_cmd::torrent_completed_open_folder,
            torrent_cmd::torrent_install_target,
            torrent_cmd::torrent_place_ready,
            torrent_cmd::torrent_cancel_place,
            torrent_cmd::torrent_film_look,
            torrent_cmd::torrent_film_take,
            torrent_cmd::torrent_film_cancel,
            torrent_cmd::torrent_verify_setup,
            torrent_cmd::torrent_install_start,
            torrent_cmd::torrent_install_status,
            torrent_cmd::torrent_install_dismiss,
            torrent_cmd::torrent_install_probe,
            torrent_cmd::torrent_install_cancel,
            torrent_cmd::torrent_install_partial_info,
            torrent_cmd::torrent_install_clean_partial,
            torrent_cmd::torrent_verify_installed,
            torrent_cmd::torrent_set_install_plan,
            torrent_cmd::torrent_cancel_auto_install,
            torrent_cmd::torrent_retry_auto_install,
            torrent_cmd::torrent_settings,
            torrent_cmd::set_torrent_settings,
            storage_cmd::storage_drives,
            storage_cmd::storage_games,
            storage_cmd::storage_scan_folder,
            storage_cmd::storage_cancel_scan,
            storage_cmd::storage_open_folder,
            maint_cmd::maintenance_runtimes,
            maint_cmd::maintenance_open_runtime_download,
            maint_cmd::maintenance_open_installed_apps,
            maint_cmd::maintenance_scan_caches,
            maint_cmd::maintenance_clean_caches,
            maint_cmd::maintenance_stats,
            maint_cmd::maintenance_readiness,
            auto_cmd::automation_rules,
            auto_cmd::automation_add_rule,
            auto_cmd::automation_add_template,
            auto_cmd::automation_set_rule_enabled,
            auto_cmd::automation_remove_rule,
            auto_cmd::automation_logs,
            auto_cmd::automation_status,
            auto_cmd::automation_test_rule,
            auto_cmd::automation_cancel_sleep,
            auto_cmd::automation_game_mode,
            auto_cmd::automation_set_game_mode,
            auto_cmd::automation_save_game_mode,
            network_cmd::network_get_dns_state,
            network_cmd::network_apply_dns,
            network_cmd::network_reset_dns,
            network_cmd::network_probe_dns,
            network_cmd::network_service_status,
            dpi_cmd::network_get_dpi_state,
            dpi_cmd::network_install_dpi,
            dpi_cmd::network_uninstall_dpi,
            dpi_cmd::network_start_dpi,
            dpi_cmd::network_stop_dpi,
            dpi_cmd::network_update_dpi_config,
            dpi_cmd::network_set_dpi_domain,
            dpi_cmd::network_manage_auto_learned,
            dpi_cmd::network_test_dpi_access,
            dpi_cmd::network_find_best_dpi_profile,
            hw_cmd::hardware_get_state,
            hw_cmd::hardware_next_telemetry,
            hw_cmd::hardware_install,
            hw_cmd::hardware_uninstall,
            hw_cmd::hardware_start,
            hw_cmd::hardware_stop,
            hw_cmd::hardware_set_profile,
            hw_cmd::hardware_set_fans,
            hw_cmd::hardware_set_fan_label,
            hw_cmd::hardware_set_fan_order,
            hw_cmd::hardware_set_fan_protected,
            hw_cmd::hardware_set_start_on_boot,
            hw_cmd::hardware_boost,
            hw_cmd::hardware_identify_fan,
            hw_cmd::hardware_calibrate,
            clawd_cmd::clawdstage_state,
            clawd_cmd::clawdstage_install,
            clawd_cmd::clawdstage_uninstall,
            clawd_cmd::clawdstage_switch,
            clawd_cmd::clawdstage_pause,
            clawd_cmd::clawdstage_set_pause_in_games,
            clawd_cmd::clawdstage_change,
            clawd_cmd::clawdstage_hide,
            clawd_cmd::clawdstage_set_hooks,
            clawd_cmd::clawdstage_clean_hooks,
            clawd_cmd::clawdstage_look_for_update,
            clawd_cmd::clawdstage_update,
            clawd_cmd::clawdstage_update_notice,
            player_cmd::player_state,
            player_cmd::player_install,
            player_cmd::player_episodes,
            player_cmd::player_play,
            player_cmd::player_call,
            player_cmd::set_player_settings,
            media_cmd::media_list,
            media_cmd::media_title,
            media_cmd::media_look,
            media_cmd::media_rename,
            media_cmd::media_merge,
            media_cmd::media_mark,
            media_cmd::media_place_file,
            media_cmd::media_reveal,
            media_cmd::media_roots,
            media_cmd::media_root_remove,
            media_cmd::media_scan,
            media_cmd::media_scan_cancel,
            media_cmd::media_scan_add,
            media_cmd::media_leave_out,
            watch_cmd::watch_catalog_state,
            watch_cmd::watch_catalog_open,
            watch_cmd::watch_catalog_refresh,
            watch_cmd::watch_catalog_list,
            watch_cmd::watch_catalog_detail,
            watch_cmd::watch_catalog_covers,
            watch_cmd::watch_catalog_download,
            update_cmd::update_status,
            update_cmd::update_check,
            update_cmd::update_install,
            update_cmd::update_set_auto_check,
            update_cmd::update_open_notes,
        ])
        .build(context);

    match result {
        Ok(app) => {
            // The event loop ends the process itself: the log's queue is written out at `Exit`.
            app.run(move |app, event| match event {
                // The last window went (`main` may close while the app goes on in
                // the tray); only a real exit (`app.exit`, with a code) ends it.
                RunEvent::ExitRequested { code: None, api, .. } => api.prevent_exit(),
                RunEvent::Exit => {
                    wind_down(app);
                    close_log(&logging);
                }
                _ => {}
            })
        }
        Err(err) => {
            tracing::error!(error = %err, "Tauri runtime exited with an error");
            close_log(&logging);
            std::process::exit(1);
        }
    }
}

/// Opens the database, starts the modules and builds the windows. `steps`
/// has run since the process began; the log gets what each part took.
fn start(app: &mut tauri::App, bus: &EventBus, busy: &Busy, log_dir: Option<&Path>, steps: &mut Steps) -> AppResult<()> {
    steps.done("tauri");
    let holders = HeldFolders::default();
    let films = PlayableFiles::default();
    secrets::init(&app.config().identifier);
    logging::check_dir(log_dir, &app.path().app_log_dir()?);
    event_bus::spawn_event_logger(bus);
    let data_dir = app.path().app_data_dir()?;
    std::fs::create_dir_all(&data_dir)?;
    let db = Db::open(&data_dir.join(db::DB_FILE))?;
    app.manage(db.clone());
    retired::spawn_cleanup(&data_dir);
    steps.done("db");
    library::init(app.handle(), db.clone(), bus.clone(), busy, &holders, &data_dir)?;
    steps.done("library");
    // Asked when it is needed: the updater comes last.
    let may_ask = |app: &tauri::AppHandle| app.try_state::<update::Updates>().is_some_and(|updates| updates.status().auto_check);
    catalog::init(app.handle(), db.clone(), bus.clone(), busy, &data_dir, may_ask)?;
    steps.done("catalog");
    torrent::init(app.handle(), db.clone(), bus.clone(), busy, &holders, &films, &data_dir)?;
    steps.done("torrent");
    player::init(app.handle(), db.clone(), busy, &holders, &films, may_ask)?;
    steps.done("player");
    media_library::init(app.handle(), db.clone(), &holders, &films)?;
    steps.done("media");
    watch_catalog::init(app.handle(), db.clone(), bus.clone(), busy, &data_dir, may_ask)?;
    steps.done("watch_catalog");
    storage::init(app.handle(), db.clone(), &data_dir);
    steps.done("storage");
    maintenance::init(app.handle(), db.clone(), &data_dir);
    steps.done("maintenance");
    network::init(app.handle(), db.clone(), bus)?;
    steps.done("network");
    hardware::init(app.handle(), db.clone(), bus)?;
    steps.done("hardware");
    automation::init(app.handle(), db.clone(), bus.clone(), busy.clone());
    steps.done("automation");
    cloud_save::init(app.handle(), db.clone(), bus.clone(), busy, &holders, &data_dir)?;
    steps.done("cloud_save");
    clawdstage::init(app.handle(), db.clone(), bus, busy, may_ask)?;
    steps.done("clawdstage");
    update::init(app.handle(), db, busy, &data_dir, wind_down)?;
    steps.done("update");
    main_sleep::init(app.handle(), bus);
    // After every state a page may ask for, before anything that looks up a window.
    let quiet = appearance::create_windows(app, &data_dir, steps)?;
    tray::init(app.handle())?;
    shell::init(app.handle());
    shell::windows_built(app.handle());
    steps.done("tray");
    // A development build writes into the same log as the installed app.
    let build = if cfg!(debug_assertions) { "dev" } else { "release" };
    tracing::info!(version = %app.package_info().version, build, total_ms = timing::ms(steps.total()), %steps, "Vanta Deck ready");
    // Last: every module that follows a game hears it start.
    if quiet && let Some(game_id) = play_request::game_to_play(std::env::args()) {
        bus.publish(DomainEvent::GameShortcutOpened { game_id });
    }
    Ok(())
}

/// The runtime every background task of the app runs on.
static BACKGROUND: Mutex<Option<Runtime>> = Mutex::new(None);

/// Gives Tauri a runtime of ours, the same as the one it would make for
/// itself: that one cannot be stopped. Before anything is spawned.
fn own_background() {
    match Runtime::new() {
        Ok(runtime) => {
            tauri::async_runtime::set(runtime.handle().clone());
            *BACKGROUND.lock().unwrap_or_else(PoisonError::into_inner) = Some(runtime);
        }
        Err(err) => tracing::warn!(error = %err, "no runtime of our own; Tauri makes one"),
    }
}

/// Ends every background task where it waits, and starts no new one. Only for
/// a process that is about to end.
fn stop_background() {
    if let Some(runtime) = BACKGROUND.lock().unwrap_or_else(PoisonError::into_inner).take() {
        runtime.shutdown_background();
    }
}

/// Writes out the log file's queue; nothing is written to the file after it.
fn close_log(logging: &Mutex<Option<logging::Logging>>) {
    drop(logging.lock().unwrap_or_else(PoisonError::into_inner).take());
}

/// The most the exit waits for the database's last work (tens of milliseconds as a rule).
const DB_FINISH_WITHIN: Duration = Duration::from_secs(2);

/// Puts away what the app changed, before it ends. Runs once: at a normal exit,
/// when the start failed (then maybe only some modules are there), or just
/// before an update's installer starts (the updater then ends the process
/// itself and `RunEvent::Exit` never comes).
fn wind_down(app: &tauri::AppHandle) {
    static DONE: AtomicBool = AtomicBool::new(false);
    if DONE.swap(true, Ordering::SeqCst) {
        return;
    }
    // First, and only told: it needs a moment to take its hooks out of Claude
    // Code's settings, and Windows gives a closing app five seconds in all.
    clawdstage::close_input(app);
    // Told only, too: a film that is open goes on without us.
    player::shutdown(app);
    // A power plan a running game switched goes back next.
    automation::shutdown(app);
    // So does a DPI service a rule stopped or switched (asked only, not waited for).
    network::shutdown(app);
    // And the fan profile a rule asked for.
    hardware::shutdown(app);
    storage::shutdown(app);
    // Their tools may be cut short anywhere; an update's installer finds them gone.
    catalog::shutdown(app);
    watch_catalog::shutdown(app);
    // Each bounded to 5 s, and side by side: none needs another to be done.
    // - Saves being put back are finished, never left half replaced.
    // - A game being moved keeps its original; the partial copy goes.
    // - Resumes what automation paused, writes the downloads' resume data.
    // - ClawdStage has ended: an update's installer finds it gone.
    tauri::async_runtime::block_on(async {
        tokio::join!(cloud_save::shutdown(app), library::shutdown(app), torrent::shutdown(app), clawdstage::shutdown(app));
    });
    // Last: what the modules wrote while shutting down counts too.
    // It says itself in the log how it went; the exit does not depend on it.
    if let Some(db) = app.try_state::<Db>() {
        db.finish(DB_FINISH_WITHIN);
    }
}
