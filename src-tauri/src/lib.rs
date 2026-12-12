//! Vanta Deck — Tauri application entry point.
//!
//! Wiring only: plugins, shared state (the event bus), window-event routing
//! and the IPC command table. Domain behaviour lives in `modules/*`;
//! cross-cutting pieces in `core/*`. See `docs/ARCHITECTURE.md`.

mod core;
mod modules;

use tracing_subscriber::EnvFilter;

use crate::core::event_bus::{self, EventBus};
use crate::core::{app_info, shell, tray};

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
                event_bus::spawn_event_logger(&bus);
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
        })
        .invoke_handler(tauri::generate_handler![
            app_info::app_info,
            app_info::core_status,
            shell::show_main_window,
            shell::hide_main_window,
            shell::quit_app,
            tray::toggle_tray_widget,
        ])
        .run(tauri::generate_context!());

    if let Err(err) = result {
        tracing::error!(error = %err, "Tauri runtime exited with an error");
        std::process::exit(1);
    }
}

fn init_tracing() {
    let filter = EnvFilter::try_from_default_env()
        .unwrap_or_else(|_| EnvFilter::new("info,vanta_deck_lib=debug"));
    // `try_init` so a second call (e.g. from tests) is a no-op, not a panic.
    let _ = tracing_subscriber::fmt().with_env_filter(filter).try_init();
}
