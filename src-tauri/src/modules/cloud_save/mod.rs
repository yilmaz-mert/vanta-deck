//! Cloud save: game saves → versioned, compressed snapshots on the user's
//! Google Drive.
//!
//! # Interface
//! - [`init`] wires the module into the app: manages the [`CloudSave`] state
//!   the `commands` use, subscribes to `DomainEvent::GameExited` (delayed
//!   automatic backup, one job per game at a time) and to
//!   `DomainEvent::CloudBackupRequested` (an automation rule's backup, which
//!   skips the automatic-backup switches), loads the save-path manifest
//!   cache in the background and catches up on backups an earlier run of the
//!   app still owed; what fails is tried again quietly while the app is open
//!   (`pace`). Reports its jobs to `core::busy`.
//! - [`shutdown`] lets a restore that is replacing files finish (at most 5 s).
//! - A backup can be stopped at any point before it is verified on Drive
//!   (`cancel`, `jobs`); what was there before stays, and it is no failure.
//! - `commands::*` are the IPC surface (registered in `lib.rs`).
//! - A game's play sessions travel with its backups (`playtime`): what Drive
//!   has and this PC lacks goes to the library as
//!   `DomainEvent::PlaySessionsFound`.
//! - Backups an earlier install left on Drive (`orphans`) link themselves to
//!   their game when the match is plain: after a Drive scan, at start-up and
//!   on `DomainEvent::GamesAdded`. The user may move such a backup, or one of
//!   a game that is not installed, to the Drive trash; never a library game's.
//! - Publishes `DomainEvent::SaveSynced` / `DomainEvent::SaveSyncFailed`;
//!   pushes `vanta://cloud-sync` (progress), `vanta://cloud-changed` and
//!   `vanta://cloud-linked` (backups that linked themselves) to every window.
//!
//! Inside: `paths` (portable templates) · `manifest` (Ludusavi index) ·
//! `archive` (collect, hash, tar+zstd, safe unpack) · `discovery` (saves of games
//! that are not in the library) · `online` (games with nothing to back up)
//! · `orphans` (earlier installs' backups: linking, deleting) · `cancel` (the switch that stops one) · `jobs` (who is at work or waits)
//! · `pace` (when a failed backup is tried again) · `sync` (rotation seam) · `playtime` (sessions on Drive, merged by start) · `swap` (replaces files, all or none)
//! · `cut_off` (notes a restore a power cut ended half way)
//! · `oauth` (PKCE, tokens in Credential Manager) · `consent` (the loopback server and what the browser's tab is told) · `drive`
//! (Drive v3 REST) · `repo` (SQL) · `service` (orchestration).
//!
//! Depends only on `core`; reads the `games` and `play_sessions` tables
//! read-only (documented in `docs/ARCHITECTURE.md`).

mod archive;
mod cancel;
pub mod commands;
mod consent;
mod cut_off;
mod discovery;
mod drive;
mod jobs;
mod manifest;
mod model;
mod oauth;
mod online;
mod orphans;
mod pace;
mod paths;
mod playtime;
mod repo;
mod service;
mod swap;
mod sync;

use std::path::Path;

use tauri::{AppHandle, Manager};

use crate::core::away_log::{self, Keep};
use crate::core::busy::Busy;
use crate::core::db::Db;
use crate::core::error::AppResult;
use crate::core::event_bus::EventBus;
use crate::core::held_folders::HeldFolders;
use service::{CloudSave, Dirs};

/// `$APPDATA/cache/` — the Ludusavi index.
const CACHE_DIR: &str = "cache";
/// `$APPDATA/cloud-tmp/` — archives being uploaded/downloaded; emptied at start.
const TMP_DIR: &str = "cloud-tmp";
/// `$APPDATA/restore-backups/` — local copies of files a restore overwrote.
const RESTORE_BACKUPS_DIR: &str = "restore-backups";
/// `$APPDATA/restore-marks/` — a note while a restore's files change places; empty otherwise.
const RESTORE_MARKS_DIR: &str = "restore-marks";

pub fn init(app: &AppHandle, db: Db, bus: EventBus, busy: &Busy, holders: &HeldFolders, data_dir: &Path) -> AppResult<()> {
    let dirs = Dirs {
        cache: data_dir.join(CACHE_DIR),
        tmp: data_dir.join(TMP_DIR),
        backups: data_dir.join(RESTORE_BACKUPS_DIR),
        marks: data_dir.join(RESTORE_MARKS_DIR),
    };
    std::fs::create_dir_all(&dirs.cache)?;
    let cloud = CloudSave::new(app.clone(), db, bus, dirs)?;
    cloud.spawn_exit_listener();
    cloud.start_background();
    let watched = cloud.clone();
    busy.watch(move || watched.busy());
    let watched = cloud.clone();
    holders.watch(move || watched.held_folders());
    app.manage(cloud);
    // What its page says of a backup that ended, or of earlier backups linked, while `main` slept.
    away_log::keep(app, service::CLOUD_SYNC_EVENT, Keep::LatestBy("gameId"));
    away_log::keep(app, service::CLOUD_LINKED_EVENT, Keep::Every);
    Ok(())
}

/// Called once on `RunEvent::Exit`.
pub async fn shutdown(app: &AppHandle) {
    if let Some(cloud) = app.try_state::<CloudSave>() {
        cloud.finish_writing().await;
    }
}
