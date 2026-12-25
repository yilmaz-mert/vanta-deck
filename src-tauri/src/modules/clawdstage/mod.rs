//! ClawdStage (optional): shows on the user's Discord profile what Claude Code
//! is doing. A program of its own (github.com/yilmaz-mert/clawdstage) that
//! Vanta Deck downloads, starts and settles, but does not contain.
//!
//! # Interface
//! - [`init`] manages the [`Clawdstage`] state the `commands` use, starts it
//!   if the user left it on, and pauses the card while a game runs.
//! - [`close_input`] and [`shutdown`]: the app ends. The first one tells it to
//!   end and returns at once, the second one waits.
//! - `commands::*` are the IPC surface (registered in `lib.rs`), `main` only.
//!
//! Off until the user installs it (Settings → Dev Mode), switches it on and
//! agrees to its hooks in Claude Code's settings. While it is off there is no
//! process and no request; what remains is a wait of twelve hours before it is
//! looked at again whether to ask for a newer version. It lives and dies with this process, not
//! with the window: `main` may sleep. It is not reported to `core::busy`, or
//! neither the PC nor `main` would ever sleep.
//!
//! The contract is `docs/managed-api.md` of its repository. What must hold:
//! - It is never killed ([`process`]): its hooks would stay behind.
//! - The API's token stays in memory, in [`api::Api`]: not on the disk, in the
//!   log or in the webview. Names and paths of projects go to the page only.
//! - The program is run only while it is the pinned one ([`lock`]): by this
//!   build, or by a newer release that ClawdStage's developer signed
//!   ([`release`]). It is updated only when the user says so.
//!
//! Inside: `lock` (pins) · `release` (the signed note of a newer version) ·
//! `package` (its files) · `process` (the child) ·
//! `api` (its loopback API) · `service` (what each action means) · `repo`
//! (switches) · `model` (types, coded errors).

mod api;
pub mod commands;
mod lock;
mod model;
mod package;
mod process;
#[cfg(test)]
mod real_tests;
mod release;
mod repo;
mod service;

use std::path::Path;
use std::process::Command;
use std::sync::Arc;
use std::time::Duration;

use tauri::{AppHandle, Manager};
use tokio::sync::broadcast::error::RecvError;

use crate::core::busy::Busy;
use crate::core::db::Db;
use crate::core::error::{AppError, AppResult};
use crate::core::event_bus::{DomainEvent, EventBus};
use crate::core::net::{self, NetError, Validators};
use crate::core::shell;
use lock::{Download, Lock};
use model::ClawdstageError;
use package::Package;
use service::{Engine, LIMITS, Machine};

const DOWNLOAD_TIMEOUT: Duration = Duration::from_secs(120);
const NOTE_TIMEOUT: Duration = Duration::from_secs(20);
const FIRST_LOOK: Duration = Duration::from_secs(30);
const LOOK_EVERY: Duration = Duration::from_secs(12 * 60 * 60);
/// Tells `main` that [`commands::clawdstage_update_notice`] has something to say.
const UPDATE_EVENT: &str = "vanta://clawdstage-update";

/// Whether the user lets Vanta Deck look for updates by itself.
pub type MayAsk = fn(&AppHandle) -> bool;

pub struct Clawdstage {
    engine: Arc<Engine<Windows>>,
    may_ask: MayAsk,
}

/// The real one.
struct Windows;

impl Machine for Windows {
    async fn fetch(&self, download: &Download) -> AppResult<Vec<u8>> {
        let client = net::client(concat!("VantaDeck/", env!("CARGO_PKG_VERSION")))?;
        let limit = usize::try_from(download.size).unwrap_or(usize::MAX);
        match net::fetch_within(&client, &download.url, limit, &Validators::default(), DOWNLOAD_TIMEOUT).await {
            Ok(fetched) => Ok(fetched.body.unwrap_or_default()),
            // More than the pinned size: another file.
            Err(AppError::Net(NetError::TooLarge(_))) => Err(ClawdstageError::DownloadMismatch.into()),
            Err(err) => Err(err),
        }
    }

    async fn newest(&self) -> AppResult<(Vec<u8>, Vec<u8>)> {
        let client = net::client(concat!("VantaDeck/", env!("CARGO_PKG_VERSION")))?;
        let file = async |name: &str| -> AppResult<Vec<u8>> {
            let url = format!("{}{name}", release::NEWEST);
            let fetched = net::fetch_within(&client, &url, release::NOTE_LIMIT, &Validators::default(), NOTE_TIMEOUT).await?;
            Ok(fetched.body.unwrap_or_default())
        };
        Ok((file(release::NOTE).await?, file(release::NOTE_SIGNATURE).await?))
    }

    fn command(&self, program: &Path, args: &[&str]) -> Command {
        let mut command = Command::new(program);
        // A folder of ours: started in the user's, it would hold it open.
        command.args(args).current_dir(program.parent().unwrap_or(program));
        command
    }
}

pub fn init(app: &AppHandle, db: Db, bus: &EventBus, busy: &Busy, may_ask: MayAsk) -> AppResult<()> {
    let paths = app.path();
    let dir = paths.local_data_dir()?.join("VantaDeck").join("modules").join("clawdstage");
    let settings = paths.data_dir()?.join("ClawdStage");
    let engine = Arc::new(Engine::new(db, busy.clone(), Package::new(dir, Lock::load()?, release::signed), settings, Windows, LIMITS));
    follow_games(&engine, bus);
    let starting = Arc::clone(&engine);
    tauri::async_runtime::spawn(async move {
        if let Err(err) = starting.resume().await {
            tracing::warn!(error = %err, "could not see whether ClawdStage is on");
        }
        starting.revive().await;
    });
    // A development build asks only when its page is open.
    if !cfg!(debug_assertions) {
        tauri::async_runtime::spawn(look_now_and_then(app.clone(), Arc::clone(&engine), may_ask));
    }
    app.manage(Clawdstage { engine, may_ask });
    Ok(())
}

async fn look_now_and_then(app: AppHandle, engine: Arc<Engine<Windows>>, may_ask: MayAsk) {
    tokio::time::sleep(FIRST_LOOK).await;
    loop {
        if may_ask(&app) {
            match engine.look_for_update().await {
                Ok(()) => {
                    // Nothing is lost while there is no page: it asks for itself when it opens.
                    if engine.untold_update().await.is_ok_and(|version| version.is_some()) {
                        shell::emit_to_main(&app, UPDATE_EVENT, ());
                    }
                }
                Err(err) => tracing::warn!(error = %err, "could not see whether to look for a newer ClawdStage"),
            }
        }
        tokio::time::sleep(LOOK_EVERY).await;
    }
}

/// The events only say when to look; whether a game runs says `Busy`.
fn follow_games<M: Machine>(engine: &Arc<Engine<M>>, bus: &EventBus) {
    let (engine, mut rx) = (Arc::clone(engine), bus.subscribe());
    tauri::async_runtime::spawn(async move {
        loop {
            match rx.recv().await {
                Ok(DomainEvent::GameLaunched { .. } | DomainEvent::GameExited { .. } | DomainEvent::NeverStarted { .. }) | Err(RecvError::Lagged(_)) => {
                    if let Err(err) = engine.pause_as_needed().await {
                        tracing::warn!(error = %err, "could not pause or bring back ClawdStage's card");
                    }
                }
                Ok(_) => {}
                Err(RecvError::Closed) => break,
            }
        }
    });
}

/// First thing when the app ends: lets it begin to take its hooks out.
pub fn close_input(app: &AppHandle) {
    if let Some(clawdstage) = app.try_state::<Clawdstage>() {
        clawdstage.engine.close_input();
    }
}

/// Waits for its end, at most five seconds. An installer that runs afterwards
/// finds no program of ours running.
pub async fn shutdown(app: &AppHandle) {
    if let Some(clawdstage) = app.try_state::<Clawdstage>() {
        clawdstage.engine.shutdown().await;
    }
}
