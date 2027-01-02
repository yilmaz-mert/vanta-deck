//! The library of films and series: every film of every download, also once it
//! is in no download any more, and what the user said about it.
//!
//! # Interface
//! - [`init`] manages the [`Library`] state the `commands` use, hands
//!   `core::playable` what knows the files that are in no download ([`shelf`](service)),
//!   and reports their folders to `core::held_folders`.
//! - `commands::*` are the IPC surface (registered in `lib.rs`), `main` only.
//! - Pushes `vanta://media-changed` when the list may have changed. What
//!   changed is not said: whoever shows it asks again. `vanta://media-scan`
//!   says how far the look through a folder is.
//!
//! Beside the downloads it reads folders: the film folder of the downloads by
//! itself, others once the user added them and saw what is in them. Nothing in
//! a folder is moved, renamed or deleted, and a folder is read when the page is
//! opened, at most every ten minutes.
//!
//! What a file's name says ([`names`](super::names)) is read again every time
//! and never kept, only how long a film says it is (reading that takes a slow
//! drive its time). Beside it only what somebody decided is in the database, and no
//! automatic writer touches that (`by_user`, in the SQL itself). A file that is
//! deleted leaves the list; its place and its corrections stay for the day it
//! comes back.
//!
//! No path and no name of a film gets into the log or an event.
//!
//! Inside: `repo` (SQL) · `sync` (what the downloads hold against what is
//! known; pure) · `scan` (films in folders that were in no download) ·
//! `group` (whose a file is; pure) · `view` (the list and the
//! pages; pure) · `service` · `model`.

mod anime;
pub mod commands;
#[cfg(test)]
mod folder_tests;
mod group;
mod model;
mod repo;
mod scan;
mod service;
mod sync;
#[cfg(test)]
mod tests;
mod view;

use std::collections::HashMap;
use std::time::Duration;

use tauri::{AppHandle, Manager};

use crate::core::clock::unix_now;
use crate::core::db::Db;
use crate::core::error::{AppError, AppResult};
use crate::core::held_folders::HeldFolders;
use crate::core::playable::PlayableFiles;
use crate::core::shell;
use crate::modules::media::player::{Films, Place};
pub use service::Library;
use service::Stands;

const CHANGED_EVENT: &str = "vanta://media-changed";
const SCAN_EVENT: &str = "vanta://media-scan";
/// Several changes come together.
const SETTLE: Duration = Duration::from_millis(500);
/// A file that is not there is looked for once more before it counts as gone.
const LOOK_AGAIN: Duration = Duration::from_secs(2);

impl Stands for Films {
    fn places(&self, files: &[String]) -> AppResult<HashMap<String, Place>> {
        Films::places(self, files)
    }

    fn mark(&self, files: &[String], watched: bool) -> AppResult<()> {
        Films::mark(self, files, watched)
    }

    fn carry(&self, from: &str, to: &str) -> AppResult<()> {
        Films::carry(self, from, to)
    }
}

/// After the player: it is asked where one stands in a film.
pub fn init(app: &AppHandle, db: Db, holders: &HeldFolders, films: &PlayableFiles) -> AppResult<()> {
    let player = app.try_state::<Films>().ok_or_else(|| AppError::NotFound("player".into()))?.inner().clone();
    let library = Library::open(db, films.clone(), player, Box::new(unix_now))?;
    films.keep_with(library.clone());
    let watched = library.clone();
    holders.watch(move || Ok(watched.held()));
    app.manage(library.clone());
    let app = app.clone();
    let mut changes = films.changes();
    tauri::async_runtime::spawn(async move {
        loop {
            tokio::time::sleep(SETTLE).await;
            changes.borrow_and_update();
            let mut missing = library.sync(Vec::new()).await;
            shell::emit_to_main(&app, CHANGED_EVENT, ());
            // What goes between two looks is looked for once more too.
            while !missing.is_empty() {
                tokio::time::sleep(LOOK_AGAIN).await;
                missing = library.sync(missing).await;
                shell::emit_to_main(&app, CHANGED_EVENT, ());
            }
            // The list is there first: a slow drive takes its time. What changes
            // meanwhile comes before the rest of it.
            while !changes.has_changed().unwrap_or(true) && library.measure().await {
                shell::emit_to_main(&app, CHANGED_EVENT, ());
            }
            // Beside all of this: a full drive takes longer than a download may wait.
            if library.is_to_read() {
                let library = library.clone();
                tauri::async_runtime::spawn(async move { library.read_folders().await });
            }
            if changes.changed().await.is_err() {
                return;
            }
        }
    });
    Ok(())
}
