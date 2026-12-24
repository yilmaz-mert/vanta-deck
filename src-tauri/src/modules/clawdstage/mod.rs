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
//! process, no timer and no request. It lives and dies with this process, not
//! with the window: `main` may sleep. It is not reported to `core::busy`, or
//! neither the PC nor `main` would ever sleep.
//!
//! The contract is `docs/managed-api.md` of its repository. What must hold:
//! - It is never killed ([`process`]): its hooks would stay behind.
//! - The API's token stays in memory, in [`api::Api`]: not on the disk, in the
//!   log or in the webview. Names and paths of projects go to the page only.
//! - The program is run only while it is the pinned one ([`lock`]).
//!
//! Inside: `lock` (pins) · `package` (its files) · `process` (the child) ·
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
use lock::{Download, Lock};
use model::ClawdstageError;
use package::Package;
use service::{Engine, LIMITS, Machine};

const DOWNLOAD_TIMEOUT: Duration = Duration::from_secs(120);

pub struct Clawdstage(Arc<Engine<Windows>>);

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

    fn command(&self, program: &Path, args: &[&str]) -> Command {
        let mut command = Command::new(program);
        // A folder of ours: started in the user's, it would hold it open.
        command.args(args).current_dir(program.parent().unwrap_or(program));
        command
    }
}

pub fn init(app: &AppHandle, db: Db, bus: &EventBus, busy: &Busy) -> AppResult<()> {
    let paths = app.path();
    let dir = paths.local_data_dir()?.join("VantaDeck").join("modules").join("clawdstage");
    let settings = paths.data_dir()?.join("ClawdStage");
    let engine = Arc::new(Engine::new(db, busy.clone(), Package { dir, lock: Lock::load()? }, settings, Windows, LIMITS));
    follow_games(&engine, bus);
    let starting = Arc::clone(&engine);
    tauri::async_runtime::spawn(async move {
        if let Err(err) = starting.resume().await {
            tracing::warn!(error = %err, "could not see whether ClawdStage is on");
        }
        starting.revive().await;
    });
    app.manage(Clawdstage(engine));
    Ok(())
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
        clawdstage.0.close_input();
    }
}

/// Waits for its end, at most five seconds. An installer that runs afterwards
/// finds no program of ours running.
pub async fn shutdown(app: &AppHandle) {
    if let Some(clawdstage) = app.try_state::<Clawdstage>() {
        clawdstage.0.shutdown().await;
    }
}
