//! Torrent downloads: an embedded `librqbit` client.
//!
//! # Interface
//! - [`init`] manages the [`Torrents`] state the `commands` use, listens for
//!   `DomainEvent::DownloadRequested` and `DomainEvent::TorrentAutomation`
//!   (pause/resume/temporary limit while a game runs; only what automation
//!   did is undone) and resumes the downloads of the last run.
//! - Publishes `DomainEvent::AllDownloadsCompleted` when the last running
//!   download finishes and nothing unfinished is left (`completion`).
//! - [`shutdown`] stops the session (at most 5 s) when the app exits.
//! - `commands::*` are the IPC surface (registered in `lib.rs`), `main` window only.
//! - Shows downloads and a Vanta engine install on the taskbar button (`taskbar`).
//! - Reports running downloads and the install on screen to `core::busy`.
//! - Tells the player which files of a film can be watched, which parts of one
//!   that arrives are there, and fetches the place it is watched at first
//!   (`core::playable`, `ahead`).
//! - Pushes `vanta://torrent-confirm` (preview steps),
//!   `vanta://torrent-progress` (the list with 96-bin piece maps, the speed of
//!   the last minute and this session's total; looked at every second, sent
//!   only when something changed and a window is shown),
//!   `vanta://torrent-completed` (finished downloads out of the engine),
//!   `vanta://install-verify` and `vanta://install-progress` (installer) and
//!   `vanta://download-move-progress` (a ready game being moved) and
//!   `vanta://film-move-progress` (a film taken into the film folder).
//! - At launch, an engine install that ended while the app was closed is
//!   shown again (`sidecar::RunDir`), and old run folders are pruned.
//! - "Kur ve unut" (Step 16.17, `autopilot`): a download the user marked
//!   "Bitince kur" installs by itself once it finishes — one at a time,
//!   first in first out, never while a game is open (it learns of games from
//!   `core::busy` and wakes on `DomainEvent::GameExited`), only with the
//!   engine and a UAC prompt every time; one that brought nothing to install
//!   loses its plan. Then its MD5 check, then
//!   `DomainEvent::GameInstalled` (the library answers with
//!   `DomainEvent::InstalledGameAdded`; it is asked the same way, once, about
//!   an install the user started that ended well and a ready game put in its
//!   place, `library_ask`), then, only after a clean check and
//!   when asked, its downloaded files go (the record stays). When all is
//!   over and one asked for it: `DomainEvent::SleepRequested`. A paused, failed
//!   or long stuck download does not hold that up (`stall`).
//!
//! Nothing downloads without a confirmed preview (`inspect`). Every torrent
//! goes into a new folder of its own; destinations and file paths are checked
//! by `paths`. A finished download leaves the engine (`completed_torrents`)
//! so Windows no longer sees its files as in use. Downloaded files are never
//! opened or run on their own; a repack's `setup.exe` runs only from the
//! user's confirmed install dialog (`installer`, UAC via `core::elevate`) or,
//! for a download the user marked "Bitince kur", the engine alone (never the
//! wizard),
//! either through the repack's wizard or the Vanta install engine — the
//! pinned `arc-unpack-vanta` sidecar, checked against its SHA-256 before
//! every start (`sidecar`, `engine`).
//!
//! Inside: `ahead` (what of a file is there, and the one place that is fetched first) · `announce` (Windows notifications for downloads and planned installs, pure) · `automation` (what automation paused or limited, pure) · `autopilot` (Kur ve unut: plans, the line and the chain, pure) · `completion` (all downloads done, pure) · `progress` (the last figures of a failed download, the last minute and this session's total, pure) · `space` (room on the target drive) · `stall` (running downloads that get nothing: why, and when they stop holding up the sleep, pure) · `pieces` (piece map bins, pure) · `installer` (setup/MD5/target rules, partial clean-up) · `payload` (what a finished download is: repack, installer, ready game, archive) · `film_folder` (which folder on the PC may be taken into the film folder) · `playable` (which of a film's files can be watched now) · `played` (whether a library game lives in a download: its files are not deleted then) · `library_ask` (asking the library about a game no chain installed) · `install_run` (the run on screen: one slot, wizard and engine monitors, liveness, cancel, dismissal, restore) · `engine` (the engine's JSONL, progress, arguments, RAM plan, component allow-list; pure) · `sidecar` (binary lookup, share-locked SHA-256 check, probe, run folders) · `paths` (destination and file-path rules) · `inspect` (previews
//! waiting for an answer) · `repo` (SQL) · `saved` (librqbit's list of the downloads, its copy and its repair) · `service` (session, network, files).
//! Depends only on `core`.

mod ahead;
mod announce;
mod automation;
mod autopilot;
pub mod commands;
mod completion;
mod engine;
mod film_folder;
#[cfg(test)]
mod flaky_storage;
mod inspect;
mod install_run;
mod installer;
mod library_ask;
mod model;
mod paths;
mod payload;
mod pieces;
mod playable;
mod played;
mod progress;
mod repo;
mod saved;
mod service;
mod sidecar;
mod space;
mod stall;
mod taskbar;

use std::path::Path;

use tauri::{AppHandle, Manager};

use crate::core::away_log::{self, Keep};
use crate::core::busy::Busy;
use crate::core::db::Db;
use crate::core::error::AppResult;
use crate::core::event_bus::EventBus;
use crate::core::held_folders::HeldFolders;
use crate::core::playable::PlayableFiles;
use service::{SESSION_DIR, Torrents};

pub fn init(app: &AppHandle, db: Db, bus: EventBus, busy: &Busy, holders: &HeldFolders, films: &PlayableFiles, data_dir: &Path) -> AppResult<()> {
    let torrents = Torrents::new(app.clone(), db, bus.clone(), busy.clone(), holders.clone(), films.clone(), data_dir.join(SESSION_DIR))?;
    torrents.spawn_request_listener(&bus);
    let watched = torrents.clone();
    busy.watch(move || watched.busy());
    let watched = torrents.clone();
    holders.watch(move || watched.held_folders());
    films.answer_with(torrents.clone());
    torrents.spawn_ahead();
    app.manage(torrents.clone());
    // Finished downloads (each names its own) and how each install ended, while `main` slept.
    away_log::keep(app, service::COMPLETED_EVENT, Keep::Every);
    away_log::keep(app, install_run::INSTALL_EVENT, Keep::LatestBy("runId"));
    // Last: what they find goes through the state and the listeners above.
    torrents.resume_saved_session();
    torrents.restore_install_runs();
    torrents.spawn_autopilot();
    Ok(())
}

/// Called once on `RunEvent::Exit`.
pub async fn shutdown(app: &AppHandle) {
    if let Some(torrents) = app.try_state::<Torrents>() {
        torrents.shutdown().await;
    }
}
