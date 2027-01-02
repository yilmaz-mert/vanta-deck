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
//! - `torrent` (Step 3.6): embedded torrent client; previews what `catalog`
//!   sends through `DownloadRequested` and downloads only once confirmed.
//! - `storage` (Step 4): drive breakdown, game sizes, folder analyser (read-only).
//! - `maintenance` (Step 4): runtime audit and the safe cache cleaner.
//! - `catalog` (Step 5.1): user-added Hydra-style JSON game catalogs, FTS5
//!   search, lazy Steam covers; sends magnets through `DownloadRequested`.
//! - `automation` (Step 4): event → action rules; asks the torrent module
//!   through `TorrentAutomation`, switches power plans with `powercfg`.
//! - `network` (Step 8.1, Phase 3A): encrypted DNS per adapter through
//!   Windows' own client; one UAC prompt per change, no driver or service.
//!   Step 8.2b: the optional DPI engine with its service `VantaDeckDpi`.
//! - `hardware` (Step 9.2, Phase 3B): live temperatures and loads without a
//!   driver; the motherboard's fans through the optional service `VantaDeckHw`.
//! - `clawdstage` (optional): downloads and runs the separate program that shows
//!   Claude Code's activity on Discord; pauses it while a game runs.
//! - `media` (films and series): the player, a separate program with mpv in it;
//!   asks `core::playable` which files of a download can be watched.
//! - `watch_catalog`: films, series and anime the user's own program lists;
//!   sends magnets through `DownloadRequested`.
//! - `update` (Step 16.1): signed updates from the project's GitHub releases.

pub mod automation;
pub mod catalog;
pub mod clawdstage;
pub mod cloud_save;
pub mod hardware;
pub mod library;
pub mod maintenance;
pub mod media;
pub mod network;
pub mod storage;
pub mod torrent;
pub mod update;
pub mod watch_catalog;
