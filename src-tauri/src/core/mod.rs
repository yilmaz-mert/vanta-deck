//! Cross-cutting building blocks shared by every domain module.
//! Nothing in `core` may depend on anything in `modules`.

pub mod app_info;
pub mod autostart;
pub mod away_log;
pub mod appearance;
pub mod busy;
pub mod clock;
pub mod db;
pub mod diagnostics;
pub mod elevate;
pub mod error;
pub mod event_bus;
pub mod folder_move;
pub mod folder_remove;
pub mod folder_rights;
pub mod held_folders;
pub mod inno;
pub mod internet;
pub mod links;
pub mod logging;
pub mod magnet;
pub mod main_sleep;
pub mod markup;
pub mod net;
pub mod page_failure;
pub mod power;
pub mod redact;
pub mod retired;
pub mod secrets;
pub mod service_status;
pub mod setup_files;
pub mod shell;
pub mod sidecar;
pub mod splash;
pub mod start_error;
pub mod steam_pictures;
pub mod store_roots;
pub mod taskbar;
#[cfg(test)]
pub mod test_support;
pub mod timing;
pub mod title;
pub mod toast;
pub mod tray;
pub mod tray_menu;
mod tray_place;
pub mod win_service;
