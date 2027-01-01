//! The player: Emaki (github.com/yilmaz-mert/emaki), a program of its own that
//! drives an unmodified mpv in a window of its own. Vanta Deck fetches it,
//! runs it while a film is open and remembers what was watched.
//!
//! # Interface
//! - [`init`] manages the [`Films`] state the `commands` use, reports the open
//!   film to `core::busy` and its very file to `core::held_folders`, and looks
//!   for a newer Emaki twice a day if the user lets Vanta Deck look for updates.
//! - [`Films::places`](Player::places) and [`Films::mark`](Player::mark): where one
//!   stands in films and what somebody says of it, for the library. [`duration`]: how long a file is.
//! - `commands::*` are the IPC surface (registered in `lib.rs`), `main` only.
//! - Pushes `vanta://player-state` when something the page shows has changed,
//!   and `vanta://player-note` when a film somebody waits for can be watched
//!   without a break, or one that was asked for a while ago did not open. Out
//!   of view the first is a Windows notification too.
//! - [`shutdown`]: the film goes on without us; nothing is waited for.
//!
//! A film whose download still runs is handed to the player by a small server
//! of our own, which gives out nothing but checked bytes (`stream`); it closes
//! with the app, so `core::busy` knows it as another kind.
//!
//! Which files of a download can be watched it asks `core::playable`; the page
//! names a download and a video by their ids. No path, no title and no word of
//! the player's own language gets into the log, an event or the page (titles
//! are shown, of course).
//!
//! Emaki is started when it is needed and leaves when nothing has been open
//! for a while. It is never killed: closing its stdin is the goodbye, and a
//! film that is open goes on. Its places come back at the next greeting.
//!
//! Inside: `contract` (the lines) · `process` (the child and its pipes) ·
//! `release` (whose program it is) · `episodes` (order, titles, subtitles,
//! what comes next; pure) · `repo` (SQL) · `service` · `model` · for films that
//! arrive `arriving` (the loop), `stream` (the server), `flow` (can it be
//! watched without a break; pure), `duration` (how long it is; pure).

pub mod commands;
mod contract;
pub(super) mod duration;
pub(super) mod episodes;
mod flow;
mod model;
mod process;
mod release;
mod repo;
mod service;
mod stream;

use std::path::Path;
use std::time::Duration;

use tauri::{AppHandle, Emitter, Manager};

use crate::core::appearance::{AppearanceStore, Locale, system_locale};
use crate::core::away_log::{self, Keep};
use crate::core::busy::Busy;
use crate::core::clock::unix_now;
use crate::core::db::Db;
use crate::core::error::AppResult;
use crate::core::held_folders::HeldFolders;
use crate::core::playable::PlayableFiles;
use crate::core::shell::{self, MAIN_WINDOW};
use crate::core::sidecar::LockedBinary;
use crate::core::signed_release::{self, Download};
use crate::core::toast;
use model::{CallNote, PlayerState};
use process::{Hear, Input};
use service::{Machine, Player};
pub use repo::Place;
#[cfg(test)]
pub use service::beside;

pub type Films = Player<Windows>;

const STATE_EVENT: &str = "vanta://player-state";
const NOTE_EVENT: &str = "vanta://player-note";
/// Not in the middle of the start.
const FIRST_CHECK: Duration = Duration::from_secs(5 * 60);
const CHECK_EVERY: Duration = Duration::from_secs(12 * 60 * 60);

/// The real computer.
pub struct Windows {
    app: AppHandle,
}

impl Machine for Windows {
    async fn newest(&self) -> AppResult<(Vec<u8>, Vec<u8>)> {
        signed_release::note_of(release::SPEC.newest, release::SPEC.note).await
    }

    async fn fetch(&self, download: &Download) -> AppResult<Vec<u8>> {
        signed_release::fetch(download).await
    }

    #[cfg(debug_assertions)]
    fn local(&self) -> Option<LockedBinary> {
        let binary = crate::core::sidecar::PinnedBinary::unpinned(release::local_build()?, release::SPEC.label);
        LockedBinary::open(&binary).ok()
    }

    #[cfg(not(debug_assertions))]
    fn local(&self) -> Option<LockedBinary> {
        None
    }

    fn has_releases(&self) -> bool {
        release::SPEC.is_published()
    }

    fn start(&self, program: &Path, data: &Path, hear: Hear) -> std::io::Result<Input> {
        process::start(program, data, hear)
    }

    fn now(&self) -> i64 {
        unix_now()
    }

    fn locale(&self) -> Locale {
        let store = self.app.try_state::<AppearanceStore>();
        store.map_or_else(system_locale, |store| store.get().locale(system_locale()))
    }

    fn screen(&self) -> Option<String> {
        if !shell::main_in_view(&self.app) {
            return None;
        }
        self.app.get_webview_window(MAIN_WINDOW)?.current_monitor().ok()??.name().cloned()
    }

    fn tell(&self, state: PlayerState) {
        if let Err(err) = self.app.emit(STATE_EVENT, state) {
            tracing::warn!(error = %err, "could not say how the player stands");
        }
    }

    fn may_call(&self) -> bool {
        let on_screen = |busy: &Busy| busy.current().iter().any(|item| item.kind.fills_the_screen());
        shell::main_in_view(&self.app) || !self.app.try_state::<Busy>().is_some_and(|busy| on_screen(&busy))
    }

    fn call(&self, note: CallNote) {
        if let CallNote::Ready { title, .. } = &note
            && !shell::main_in_view(&self.app)
        {
            let (title, text) = match self.locale() {
                Locale::Tr => (format!("Artık izlenebilir: {title}"), "Kesintisiz izlenebilir. İndirmeler'i açmak için tıkla."),
                Locale::En => (format!("Ready to watch: {title}"), "It can be watched without a break. Click to open Downloads."),
            };
            toast::show(&self.app, title, text.to_owned(), shell::open_downloads);
        }
        if let Err(err) = self.app.emit(NOTE_EVENT, note) {
            tracing::warn!(error = %err, "could not pass on what the player has to say");
        }
    }
}

/// `may_ask`: whether the user lets Vanta Deck look for updates by itself.
pub fn init(app: &AppHandle, db: Db, busy: &Busy, holders: &HeldFolders, films: &PlayableFiles, may_ask: fn(&AppHandle) -> bool) -> AppResult<()> {
    let root = app.path().app_local_data_dir()?.join("emaki");
    let player: Films = Player::open(Windows { app: app.clone() }, db, films.clone(), holders.clone(), root, release::signed)?;
    let watched = player.clone();
    busy.watch(move || watched.busy());
    let watched = player.clone();
    holders.watch(move || Ok(watched.held()));
    away_log::keep(app, NOTE_EVENT, Keep::Every);
    player.wait_for_calls();
    app.manage(player.clone());
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(FIRST_CHECK).await;
        loop {
            if player.may_update() && may_ask(&app) {
                player.look_for_update().await;
            }
            tokio::time::sleep(CHECK_EVERY).await;
        }
    });
    Ok(())
}

/// Called once when the app ends, before the database is put away. Blocking, but short.
pub fn shutdown(app: &AppHandle) {
    if let Some(player) = app.try_state::<Films>() {
        player.close();
    }
}
