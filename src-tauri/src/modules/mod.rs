//! Domain modules — one folder per domain, isolated from each other.
//!
//! Rules (see `docs/ARCHITECTURE.md`):
//! - A module may depend on `crate::core`, never on a sibling module.
//! - Cross-module communication goes through `core::event_bus::DomainEvent`.
//! - Each module exposes a small interface (`mod.rs`) and its own
//!   `#[tauri::command]`s in `commands.rs`, registered in `lib.rs`.
//!
//! - `library` (Step 2): local games, artwork, launching, playtime.
//! - `cloud_save` (Step 3): Google Drive save snapshots; reacts to `GameExited`.

pub mod cloud_save;
pub mod library;
