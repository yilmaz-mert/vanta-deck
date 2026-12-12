//! Domain modules — one folder per domain, isolated from each other.
//!
//! Rules (see `docs/ARCHITECTURE.md`):
//! - A module may depend on `crate::core`, never on a sibling module.
//! - Cross-module communication goes through `core::event_bus::DomainEvent`.
//! - Each module exposes a small interface (`mod.rs`) and its own
//!   `#[tauri::command]`s in `commands.rs`, registered in `lib.rs`.
//!
//! Planned (Faz 1): `library`, `cloud_save`, `tray`, `palette`.
