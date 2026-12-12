//! Vanta Deck — Tauri application entry point.
//!
//! Wiring only: plugins, shared state (the event bus) and the IPC command
//! table. Domain behaviour lives in `modules/*`; cross-cutting pieces in
//! `core/*`. See `docs/ARCHITECTURE.md`.

mod core;
mod modules;

use tracing_subscriber::EnvFilter;

use crate::core::event_bus::{self, EventBus};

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
            move |_app| {
                event_bus::spawn_event_logger(&bus);
                tracing::info!("Vanta Deck ready");
                Ok(())
            }
        })
        .manage(bus)
        .invoke_handler(tauri::generate_handler![core::app_info::app_info])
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
