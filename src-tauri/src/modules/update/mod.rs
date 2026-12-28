//! In-app updates (Step 16.1, `docs/ARCHITECTURE.md` §3.5.13).
//!
//! # Interface
//! - [`plugin`]: Tauri's updater, registered in `lib.rs`. It is used from Rust
//!   only: the webview gets no `updater:*` permission.
//! - [`init`]: reads the setting, checks 30 s after start and then every 6 hours
//!   (release builds only, and only while the setting is on). What a check
//!   finds is downloaded and checked right away; if the window is away then
//!   (in the tray, minimized), one Windows notification says so
//!   (`core::toast`), and a click on it brings the window with the question.
//!   Before the first check it removes what earlier updates left in the temp
//!   folder ([`leftovers`]), also with the setting off.
//! - [`Updates`]: the state behind the commands `update_status`, `update_check`,
//!   `update_install`, `update_set_auto_check` and `update_open_notes`; every
//!   change goes out as `vanta://update-status`.
//!
//! The only addresses are the project's own GitHub releases: `latest.json`
//! from `tauri.conf.json` and the installer it names. Nothing about the user
//! or the PC is sent. An installer runs only once its signature matches the
//! public key built into the app.
//!
//! Installing ends the app (the plugin calls `std::process::exit` once the
//! installer has started), so it is never started without the user's word:
//! `update_install` without it downloads and says what installing would cut
//! short ([`gate::blockers`]); the window asks, and only its yes installs.
//! `lib.rs`'s `wind_down` runs first.

pub mod commands;
mod gate;
mod leftovers;
mod repo;

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager, Runtime};
use tauri_plugin_updater::{Update, Updater, UpdaterExt};

use crate::core::appearance::{AppearanceStore, Locale, system_locale};
use crate::core::autostart;
use crate::core::busy::{Busy, BusyItem};
use crate::core::clock::unix_now;
use crate::core::db::Db;
use crate::core::error::{AppError, AppResult};
use crate::core::{shell, toast};

/// Payload: [`UpdateStatus`].
pub const STATUS_EVENT: &str = "vanta://update-status";
/// To `main`, no payload: ask the user now (they clicked the notification).
pub const ASK_EVENT: &str = "vanta://update-ask";
const FIRST_CHECK: Duration = Duration::from_secs(30);
const CHECK_EVERY: Duration = Duration::from_secs(6 * 60 * 60);
const PROGRESS_EVERY: Duration = Duration::from_millis(250);

pub fn plugin<R: Runtime>() -> tauri::plugin::TauriPlugin<R, tauri_plugin_updater::Config> {
    tauri_plugin_updater::Builder::new().build()
}

/// Where an update stands. Mirrored by `UpdatePhase` in `src/lib/tauri.ts`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase", tag = "state")]
pub enum Phase {
    /// Up to date, or not known yet.
    Idle,
    Available { version: String },
    Downloading { version: String, done: u64, total: Option<u64> },
    /// Downloaded and checked, waiting for the user's word; installing now would cut `waiting` short.
    Ready { version: String, waiting: Vec<BusyItem> },
    /// The installer is starting: the app ends in a moment.
    Installing { version: String },
    Failed { version: String, step: FailedStep },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum FailedStep {
    Download,
    /// The file is not what was signed with our key: it is thrown away.
    Signature,
    Install,
}

/// Mirrored by `UpdateStatus` in `src/lib/tauri.ts`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateStatus {
    pub current: String,
    pub auto_check: bool,
    pub checking: bool,
    /// Unix seconds of the last check that got an answer.
    pub checked_at: Option<i64>,
    /// The last check got no answer (offline, GitHub down…).
    pub check_failed: bool,
    pub phase: Phase,
}

struct Held {
    status: UpdateStatus,
    /// What the last check found, and its checked bytes once downloaded.
    pending: Option<Update>,
    bytes: Option<Arc<Vec<u8>>>,
    /// The version a Windows notification was shown for: one each.
    announced: Option<String>,
}

pub struct Updates {
    app: AppHandle,
    db: Db,
    busy: Busy,
    data_dir: PathBuf,
    wind_down: fn(&AppHandle),
    /// Set by the hook that runs just before the installer starts.
    wound_down: Arc<AtomicBool>,
    held: Mutex<Held>,
    /// One check or install at a time.
    work: tokio::sync::Mutex<()>,
}

pub fn init(app: &AppHandle, db: Db, busy: &Busy, data_dir: &Path, wind_down: fn(&AppHandle)) -> AppResult<()> {
    let auto_check = db.run_blocking(repo::auto_check)?;
    let status = UpdateStatus {
        current: app.package_info().version.to_string(),
        auto_check,
        checking: false,
        checked_at: None,
        check_failed: false,
        phase: Phase::Idle,
    };
    app.manage(Updates {
        app: app.clone(),
        db,
        busy: busy.clone(),
        data_dir: data_dir.to_path_buf(),
        wind_down,
        wound_down: Arc::new(AtomicBool::new(false)),
        held: Mutex::new(Held { status, pending: None, bytes: None, announced: None }),
        work: tokio::sync::Mutex::new(()),
    });
    // A development build would be offered the published release: it asks only when told to.
    // It leaves the installers alone too: they are the installed app's.
    if !cfg!(debug_assertions) {
        let app = app.clone();
        tauri::async_runtime::spawn(async move {
            tokio::time::sleep(FIRST_CHECK).await;
            // By now the installer that started this version has ended.
            let package = app.package_info();
            let (name, running) = (package.name.clone(), (package.version.major, package.version.minor, package.version.patch));
            tauri::async_runtime::spawn_blocking(move || leftovers::remove(&std::env::temp_dir(), &name, running));
            loop {
                let updates = app.state::<Updates>();
                if updates.status().auto_check {
                    match updates.check().await {
                        Ok(status) if matches!(status.phase, Phase::Available { .. }) => updates.prepare().await,
                        Ok(_) => {}
                        Err(err) => tracing::debug!(error = %err, "scheduled update check failed"),
                    }
                }
                tokio::time::sleep(CHECK_EVERY).await;
            }
        });
    }
    Ok(())
}

impl Updates {
    pub fn status(&self) -> UpdateStatus {
        self.held.lock().unwrap_or_else(PoisonError::into_inner).status.clone()
    }

    fn change(&self, f: impl FnOnce(&mut Held)) -> UpdateStatus {
        let status = {
            let mut held = self.held.lock().unwrap_or_else(PoisonError::into_inner);
            f(&mut held);
            held.status.clone()
        };
        if let Err(err) = self.app.emit(STATUS_EVENT, &status) {
            tracing::warn!(error = %err, "could not announce the update status");
        }
        status
    }

    fn set_phase(&self, phase: Phase) -> UpdateStatus {
        self.change(|held| held.status.phase = phase)
    }

    /// The updater whose installs run `wind_down` before the app ends.
    fn updater(&self) -> tauri_plugin_updater::Result<Updater> {
        let (app, wind_down, wound_down) = (self.app.clone(), self.wind_down, self.wound_down.clone());
        self.app
            .updater_builder()
            .on_before_exit(move || {
                wound_down.store(true, Ordering::SeqCst);
                wind_down(&app);
                app.cleanup_before_exit();
            })
            .build()
    }

    /// Asks GitHub whether there is a newer version. Returns at once while a
    /// download or install runs, or once one is downloaded.
    pub async fn check(&self) -> AppResult<UpdateStatus> {
        let Ok(_work) = self.work.try_lock() else { return Ok(self.status()) };
        if matches!(self.status().phase, Phase::Ready { .. } | Phase::Installing { .. }) {
            return Ok(self.status());
        }
        self.change(|held| held.status.checking = true);
        let found = match self.updater() {
            Ok(updater) => updater.check().await,
            Err(err) => Err(err),
        };
        Ok(self.change(|held| {
            held.status.checking = false;
            match found {
                Ok(found) => {
                    held.status.checked_at = Some(unix_now());
                    held.status.check_failed = false;
                    held.status.phase = match &found {
                        Some(update) => Phase::Available { version: update.version.clone() },
                        None => Phase::Idle,
                    };
                    if held.pending.as_ref().map(|u| &u.version) != found.as_ref().map(|u| &u.version) {
                        held.bytes = None;
                    }
                    held.pending = found;
                }
                Err(err) => {
                    tracing::info!(error = %err, "update check got no answer");
                    held.status.check_failed = true;
                }
            }
        }))
    }

    /// Found by a scheduled check: downloaded and checked now, so that the
    /// update is a restart away; told by a notification while the window is away.
    async fn prepare(&self) {
        let status = match self.install(false).await {
            Ok(status) => status,
            Err(err) => return tracing::debug!(error = %err, "could not download the update"),
        };
        let Phase::Ready { version, .. } = status.phase else { return };
        if shell::main_in_view(&self.app) {
            return;
        }
        let first = {
            let mut held = self.held.lock().unwrap_or_else(PoisonError::into_inner);
            let first = held.announced.as_deref() != Some(version.as_str());
            held.announced = Some(version.clone());
            first
        };
        if !first {
            return;
        }
        let (title, text) = notification_text(self.app.state::<AppearanceStore>().get().locale(system_locale()), &version);
        toast::show(&self.app, title, text, ask);
    }

    /// Downloads (once) and checks the signature. Without `confirmed` that is
    /// all: the phase becomes `Ready` with what installing now would cut
    /// short, for the window to ask. With it (the user said yes, after being
    /// told) the installer starts, and on success the app ends here.
    pub async fn install(&self, confirmed: bool) -> AppResult<UpdateStatus> {
        let Ok(_work) = self.work.try_lock() else { return Ok(self.status()) };
        let (pending, bytes) = {
            let held = self.held.lock().unwrap_or_else(PoisonError::into_inner);
            (held.pending.clone(), held.bytes.clone())
        };
        let Some(update) = pending else { return Ok(self.status()) };
        let version = update.version.clone();

        let bytes = match bytes {
            Some(bytes) => bytes,
            None => {
                self.set_phase(Phase::Downloading { version: version.clone(), done: 0, total: None });
                let (mut done, mut last) = (0_u64, Instant::now());
                let downloaded = update
                    .download(
                        |chunk, total| {
                            done = done.saturating_add(u64::try_from(chunk).unwrap_or(u64::MAX));
                            if last.elapsed() >= PROGRESS_EVERY {
                                last = Instant::now();
                                self.set_phase(Phase::Downloading { version: version.clone(), done, total });
                            }
                        },
                        || {},
                    )
                    .await;
                match downloaded {
                    Ok(bytes) => {
                        let bytes = Arc::new(bytes);
                        self.change(|held| held.bytes = Some(bytes.clone()));
                        bytes
                    }
                    Err(err) => {
                        let step = failed_step(&err);
                        tracing::warn!(error = %err, ?step, "update download failed");
                        return Ok(self.set_phase(Phase::Failed { version, step }));
                    }
                }
            }
        };

        if !confirmed {
            return Ok(self.set_phase(Phase::Ready { version, waiting: gate::blockers(self.busy.current()) }));
        }
        self.set_phase(Phase::Installing { version: version.clone() });
        // Started by Windows with `--tray`, the app comes back with the same
        // arguments: the user asked for this one, so it opens its window.
        if let Err(err) = autostart::show_next_start(&self.data_dir) {
            tracing::warn!(error = %err, "could not ask the next start to show the window");
        }
        tracing::info!(%version, "starting the update installer");
        let started = tauri::async_runtime::spawn_blocking(move || update.install(bytes.as_slice())).await?;
        // Only a failure comes back: a started installer has ended this process.
        if let Err(err) = started {
            tracing::warn!(error = %err, "the update installer did not start");
            if self.wound_down.load(Ordering::SeqCst) {
                // Power plan, services and downloads were already put away.
                tauri::process::restart(&self.app.env());
            }
            return Ok(self.set_phase(Phase::Failed { version, step: FailedStep::Install }));
        }
        Ok(self.status())
    }

    pub async fn set_auto_check(&self, on: bool) -> AppResult<UpdateStatus> {
        self.db.run(move |conn| repo::set_auto_check(conn, on)).await?;
        Ok(self.change(|held| held.status.auto_check = on))
    }

    /// The release page of the version on offer, else of the one running (just updated to).
    pub async fn open_notes(&self) -> AppResult<()> {
        let pending = self.held.lock().unwrap_or_else(PoisonError::into_inner).pending.as_ref().map(|u| u.version.clone());
        let version = pending.or_else(|| Some(self.app.package_info().version.to_string()));
        let url = gate::notes_url(version.as_deref());
        tauri::async_runtime::spawn_blocking(move || {
            tauri_plugin_opener::open_url(url, None::<&str>).map_err(|_| AppError::Remote("Sürüm notları açılamadı".into()))
        })
        .await?
    }
}

/// A click on the notification: the window, and the question in it.
fn ask(app: &AppHandle) {
    if let Err(err) = shell::show_main(app) {
        tracing::warn!(error = %err, "could not show the window for the update");
    }
    shell::emit_to_main(app, ASK_EVENT, ());
}

/// The notification's words; the version is `x.y.z` from our own manifest.
fn notification_text(locale: Locale, version: &str) -> (String, String) {
    match locale {
        Locale::Tr => (format!("Vanta Deck {version} hazır"), "Güncellemek için tıkla. Uygulama kapanmadan önce sorulur.".to_owned()),
        Locale::En => (format!("Vanta Deck {version} is ready"), "Click to update. You will be asked before the app closes.".to_owned()),
    }
}

fn failed_step(err: &tauri_plugin_updater::Error) -> FailedStep {
    use tauri_plugin_updater::Error as E;
    match err {
        E::Minisign(_) | E::Base64(_) | E::SignatureUtf8(_) | E::SignedVersionMismatch { .. } | E::MissingSignedVersion => {
            FailedStep::Signature
        }
        _ => FailedStep::Download,
    }
}
