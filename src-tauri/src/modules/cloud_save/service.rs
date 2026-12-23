//! Cloud save behaviour behind the IPC commands. Every command is a
//! one-line call into [`CloudSave`]. Owns the per-game job lock, progress
//! events and the `GameExited` subscription; keeps SQLite, the file system
//! and Credential Manager off the async workers.
//!
//! How saves are kept from being lost here (Step 7.2):
//! - a game is *owed* a backup from the moment it starts until one succeeded
//!   after its exit; what is still owed is caught up on at the next start,
//!   also when the game ended while the app was closed, and quietly now and
//!   then while the app is open and no game runs (`pace`); games that close
//!   after Google ended the connection are owed one until the next connect;
//! - a backup never covers a part of the saves only (`archive`), never
//!   uploads what the newest snapshot already holds (`sync`), and writes only
//!   its own results, not the settings it started with (`repo`);
//! - a restore asks whether the game is closed again right before the first
//!   file changes, replaces all files or none (`swap`), and names its safety
//!   backup whenever it stops after making one; one a power cut ended half
//!   way is told at the next start (`cut_off`).

use std::collections::{HashMap, HashSet};
use std::net::Ipv4Addr;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use tauri::{AppHandle, Emitter, Manager};
use tokio::net::TcpListener;
use tokio::sync::broadcast::error::RecvError;

use super::archive::{self, ArchiveManifest, Collected, ContentDigest};
use super::cancel::CancelToken;
use super::consent::{self, Account, Consent, Consents, Limits};
use super::cut_off::{self, CutOff, Mark};
use super::discovery::{self, is_standalone};
use super::drive::{self, Drive, DriveRemote};
use super::jobs::{BulkRun, Jobs};
use super::manifest::{self, ManifestStore};
use super::model::{
    BackupAllReport, BackupResult, CloudGame, CloudGameDetail, CloudSettings, CloudStatus, GameRef, LinkedBackup, ManifestRefresh, ManifestStatus,
    PathSource, RemoteScanReport, RestoreReport, SaveConfig, SaveError, SavePath, SavePathView, SaveState, Snapshot, SyncPhase,
    SyncProgress, UnmatchedBackup,
};
use super::oauth::{self, ClientCredentials, GoogleAuth, Grant, Pkce};
use super::online::{self, SteamStore, StoreCategories};
use super::orphans::{self, BackupFolders, group_unmatched, sole_match};
use super::pace::Pace;
use super::paths::KnownFolders;
use super::playtime;
use super::repo::{self, BackupMark, SnapshotRow};
use super::swap::Swap;
use super::sync::{self, PreparedUpload, RemoteSnapshot, Stored};
use crate::core::appearance::{AppearanceStore, Locale, system_locale};
use crate::core::busy::BusyItem;
use crate::core::clock::unix_now;
use crate::core::db::Db;
use crate::core::error::{AppError, AppResult};
use crate::core::held_folders::{Held, Hold, Holder};
use crate::core::event_bus::{DomainEvent, EventBus, PlaySpan};
use crate::core::shell::MAIN_WINDOW;

/// Progress of one game's backup/restore. Payload: [`SyncProgress`].
pub const CLOUD_SYNC_EVENT: &str = "vanta://cloud-sync";
/// Connection, settings or snapshot list changed. Payload: none.
pub const CLOUD_CHANGED_EVENT: &str = "vanta://cloud-changed";
/// Earlier backups linked themselves to library games. Payload: `Vec<LinkedBackup>`.
pub const CLOUD_LINKED_EVENT: &str = "vanta://cloud-linked";
/// Compressed snapshots are never larger than the saves plus framing.
const MAX_DOWNLOAD_BYTES: u64 = archive::MAX_TOTAL_BYTES + 256 * 1024 * 1024;
/// After the app started: time for the library to notice games that run
/// already, before backups still owed are caught up on.
const CATCH_UP_AFTER: Duration = Duration::from_secs(15);
/// After the app started: the weekly download of the save-location manifest
/// stays out of the window's way.
const MANIFEST_AFTER: Duration = Duration::from_secs(60);
/// How often the app looks for owed backups whose next try is due (`pace`).
const RETRY_LOOK_EVERY: Duration = Duration::from_secs(5 * 60);
/// How long a closing app waits for saves that are changing places.
const WRITE_STOP_WAIT: Duration = Duration::from_secs(5);
const RUNNING: &str = "Oyun çalışırken geri yükleme yapılamaz; önce oyunu kapat";
const STARTED_MEANWHILE: &str = "Yedek inerken oyun açıldı; geri yükleme durduruldu. Oyunu kapatıp yeniden dene";

async fn blocking<T: Send + 'static>(f: impl FnOnce() -> AppResult<T> + Send + 'static) -> AppResult<T> {
    tauri::async_runtime::spawn_blocking(f).await?
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

fn folders_for(game: &GameRef) -> KnownFolders {
    let install = Some(game.install_dir.trim()).filter(|d| !d.is_empty()).map(PathBuf::from);
    KnownFolders::current().with_install_dir(install)
}

/// Counts the restores at work, for [`CloudSave::finish_writing`].
struct Writing(Arc<AtomicUsize>);

impl Writing {
    fn begin(count: &Arc<AtomicUsize>) -> Self {
        count.fetch_add(1, Ordering::SeqCst);
        Self(count.clone())
    }
}

impl Drop for Writing {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::SeqCst);
    }
}

/// The account that is being connected, at Google and on this PC.
struct Connecting<'a> {
    service: &'a CloudSave,
    client: &'a ClientCredentials,
    pkce: &'a Pkce,
    redirect_uri: &'a str,
}

impl Account for Connecting<'_> {
    fn own_client(&self) -> bool {
        self.client.own
    }

    async fn exchange(&self, code: &str) -> AppResult<Grant> {
        // The page is not waited for any more (`ConnectPhase::Finishing`).
        self.service.changed();
        self.service.auth.exchange(self.client, code, &self.pkce.verifier, self.redirect_uri).await
    }

    async fn email(&self, access_token: &str) -> AppResult<String> {
        self.service.auth.email(access_token).await
    }

    async fn store(&self, grant: Grant, email: String) -> AppResult<()> {
        self.service.auth.store(self.client.clone(), grant).await?;
        self.service.db.run(move |c| repo::connect_account(c, &email, unix_now())).await
    }
}

/// Cheap `Clone` handle; all clones share state.
#[derive(Clone)]
pub struct CloudSave {
    db: Db,
    bus: EventBus,
    app: AppHandle,
    auth: GoogleAuth,
    drive: Drive,
    manifest: ManifestStore,
    store: SteamStore,
    tmp_dir: PathBuf,
    backups_dir: PathBuf,
    marks_dir: PathBuf,
    /// Restores an earlier run did not finish, with their notes; until told.
    cut_off: Arc<Mutex<Vec<(PathBuf, CutOff)>>>,
    /// Backups and restores at work or waiting (per-game lock).
    jobs: Jobs,
    /// Restores at work, and whether none may start replacing files any more.
    writing: Arc<AtomicUsize>,
    stopping: Arc<AtomicBool>,
    /// Games running right now, from `GameLaunched` / `GameExited`.
    running: Arc<Mutex<HashSet<String>>>,
    /// The consent at Google that is open, if any.
    consents: Consents,
    /// One Drive scan at a time (`ensure_scanned`, `scan_remote`).
    scanning: Arc<tokio::sync::Mutex<()>>,
    /// When a failed owed backup is tried again (`retry_owed`).
    pace: Arc<Mutex<Pace>>,
    /// Only in the handle [`CloudSave::retry_owed`] works with: its backups
    /// are neither shown nor announced.
    quiet: bool,
}

pub struct Dirs {
    pub cache: PathBuf,
    pub tmp: PathBuf,
    pub backups: PathBuf,
    pub marks: PathBuf,
}

impl CloudSave {
    pub fn new(app: AppHandle, db: Db, bus: EventBus, dirs: Dirs) -> AppResult<Self> {
        let http = reqwest::Client::builder()
            .user_agent(concat!("VantaDeck/", env!("CARGO_PKG_VERSION")))
            .connect_timeout(Duration::from_secs(15))
            .https_only(true)
            .build()?;
        let auth = GoogleAuth::new(http.clone());
        Ok(Self {
            manifest: ManifestStore::new(&dirs.cache, db.clone())?,
            db,
            bus,
            app,
            drive: Drive::new(http.clone(), auth.clone()),
            store: SteamStore::new(http),
            auth,
            tmp_dir: dirs.tmp,
            backups_dir: dirs.backups,
            marks_dir: dirs.marks,
            cut_off: Arc::new(Mutex::new(Vec::new())),
            jobs: Jobs::default(),
            writing: Arc::new(AtomicUsize::new(0)),
            stopping: Arc::new(AtomicBool::new(false)),
            running: Arc::new(Mutex::new(HashSet::new())),
            consents: Consents::default(),
            scanning: Arc::new(tokio::sync::Mutex::new(())),
            pace: Arc::new(Mutex::new(Pace::default())),
            quiet: false,
        })
    }

    fn emit<S: serde::Serialize + Clone>(&self, event: &str, payload: S) {
        if let Err(err) = self.app.emit(event, payload) {
            tracing::warn!(error = %err, event, "could not emit event");
        }
    }

    fn changed(&self) {
        self.emit(CLOUD_CHANGED_EVENT, ());
    }

    fn progress(&self, game: &GameRef, phase: SyncPhase, progress: Option<f64>, message: Option<String>) {
        if !self.quiet {
            self.show(game, phase, progress, message);
        }
    }

    fn show(&self, game: &GameRef, phase: SyncPhase, progress: Option<f64>, message: Option<String>) {
        self.emit(
            CLOUD_SYNC_EVENT,
            SyncProgress { game_id: game.id.clone(), title: game.title.clone(), phase, progress, message },
        );
    }

    /// What cloud save is in the middle of (`core::busy`).
    pub fn busy(&self) -> Vec<BusyItem> {
        self.jobs.busy()
    }

    /// Folders of the games whose saves are being read or written, or are
    /// about to be: the saves may lie in them (`core::held_folders`). Blocking.
    pub fn held_folders(&self) -> AppResult<Vec<Held>> {
        let ids = self.jobs.game_ids();
        if ids.is_empty() {
            return Ok(Vec::new());
        }
        let games = self.db.run_blocking(|c| repo::games(c))?;
        Ok(games.into_iter().filter(|g| ids.contains(&g.id)).map(|g| Held { folder: PathBuf::from(g.install_dir), hold: Hold::InUse(Holder::Saves) }).collect())
    }

    /// The app is closing: from now on no restore starts replacing files, and
    /// one that already does gets a few seconds to finish (it only renames).
    pub async fn finish_writing(&self) {
        self.stopping.store(true, Ordering::SeqCst);
        let deadline = tokio::time::Instant::now() + WRITE_STOP_WAIT;
        while self.writing.load(Ordering::SeqCst) > 0 && tokio::time::Instant::now() < deadline {
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    }

    async fn game(&self, id: &str) -> AppResult<GameRef> {
        let id = id.to_owned();
        self.db.run(move |c| repo::game(c, &id)).await
    }

    async fn config(&self, game_id: &str) -> AppResult<SaveConfig> {
        let id = game_id.to_owned();
        Ok(self.db.run(move |c| repo::config(c, &id)).await?.unwrap_or_else(|| SaveConfig::new(game_id)))
    }

    /// Changes one config in a single database turn (`repo::update_config`).
    async fn update_config(&self, game_id: &str, change: impl FnOnce(&mut SaveConfig) + Send + 'static) -> AppResult<SaveConfig> {
        let id = game_id.to_owned();
        self.db.run(move |c| repo::update_config(c, &id, unix_now(), change)).await
    }

    // ── Startup ──────────────────────────────────────────────────────────

    /// Clears temp leftovers and looks at the manifest cache. A little later,
    /// backups an earlier run still owes are caught up on; what stays owed is
    /// tried again as long as the app runs. After [`MANIFEST_AFTER`] the
    /// manifest is refreshed when connected and stale; whoever needs it sooner
    /// uses the index that is there (`ManifestStore::ensure`).
    pub fn start_background(&self) {
        let service = self.clone();
        tauri::async_runtime::spawn(async move {
            let tmp = service.tmp_dir.clone();
            let store = service.manifest.clone();
            let cleared = blocking(move || {
                store.look();
                if tmp.exists() {
                    let _ = std::fs::remove_dir_all(&tmp);
                }
                std::fs::create_dir_all(&tmp)?;
                Ok(())
            })
            .await;
            if let Err(err) = cleared {
                tracing::warn!(error = %err, "cloud save startup failed");
            }
            if let Err(err) = service.find_cut_off().await {
                tracing::warn!(error = %err, "could not look for restores that were cut off");
            }
            let later = service.clone();
            tauri::async_runtime::spawn(async move {
                tokio::time::sleep(CATCH_UP_AFTER).await;
                later.tell_cut_off().await;
                later.scan_once(&[]).await;
                later.catch_up().await;
                later.retry_owed().await;
            });
            tokio::time::sleep(MANIFEST_AFTER).await;
            let connected = service.is_connected().await.unwrap_or(false);
            let checked = service.manifest.checked_at().await.ok().flatten();
            let stale = checked.is_none_or(|at| unix_now() - at > manifest::STALE_AFTER_SECS);
            if connected && stale && let Err(err) = service.manifest.refresh(unix_now()).await {
                tracing::warn!(error = %err, "background manifest refresh failed");
            }
        });
    }

    /// Restores an earlier run did not finish: the game's row says so from
    /// here on, until a restore or a backup of it went through
    /// ([`note_cut_off`]). Runs before the catch-up on owed backups.
    async fn find_cut_off(&self) -> AppResult<()> {
        let folder = self.marks_dir.clone();
        let found = blocking(move || cut_off::left_behind(&folder)).await?;
        for (note, restore) in &found {
            tracing::warn!(game_id = %restore.game_id, "a restore was cut off by the end of an earlier run");
            let (note, restore) = (note.clone(), restore.clone());
            // Its time unknown: nothing the game is owed is safe to upload.
            let at = blocking(move || cut_off::left_at(&note)).await.unwrap_or_else(|_| unix_now());
            if let Err(err) = self.db.run(move |c| note_cut_off(c, &restore, at, unix_now())).await {
                tracing::warn!(error = %err, "could not note a restore that was cut off");
            }
        }
        if !found.is_empty() {
            self.changed();
        }
        *lock(&self.cut_off) = found;
        Ok(())
    }

    /// Tells `main` about them, once: without a `main` (a quiet start in the
    /// tray) they wait for the next look (`retry_owed`). A game restored
    /// again meanwhile has no note any more.
    async fn tell_cut_off(&self) {
        if self.app.get_webview_window(MAIN_WINDOW).is_none() {
            return;
        }
        let found = std::mem::take(&mut *lock(&self.cut_off));
        for (note, restore) in found {
            if blocking(move || Ok(std::fs::remove_file(note)?)).await.is_ok() {
                let game = GameRef { id: restore.game_id, title: restore.title, install_dir: String::new() };
                self.show(&game, SyncPhase::RestoreCut, None, restore.safety.map(|path| path.display().to_string()));
            }
        }
    }

    /// Follows game launches/exits; schedules a backup after each exit.
    pub fn spawn_exit_listener(&self) {
        let service = self.clone();
        let mut rx = self.bus.subscribe();
        tauri::async_runtime::spawn(async move {
            loop {
                match rx.recv().await {
                    Ok(DomainEvent::GameLaunched { game_id, .. }) => {
                        lock(&service.running).insert(game_id.clone());
                        service.note_owed_from_start(game_id);
                    }
                    Ok(DomainEvent::NeverStarted { game_id }) => {
                        lock(&service.running).remove(&game_id);
                    }
                    Ok(DomainEvent::GameExited { game_id, .. }) => {
                        lock(&service.running).remove(&game_id);
                        service.schedule_auto_backup(game_id, false);
                    }
                    // An automation rule asked for this backup: it does not need the global "auto backup" switch.
                    Ok(DomainEvent::CloudBackupRequested { game_id }) => service.schedule_auto_backup(game_id, true),
                    // A game back after a clean install takes the backups Drive keeps for it.
                    Ok(DomainEvent::GamesAdded { game_ids }) => {
                        let linking = service.clone();
                        tauri::async_runtime::spawn(async move { linking.scan_once(&game_ids).await });
                    }
                    Ok(_) => {}
                    Err(RecvError::Lagged(skipped)) => tracing::warn!(skipped, "cloud save listener lagged"),
                    Err(RecvError::Closed) => break,
                }
            }
        });
    }

    /// `requested`: an automation rule asked for it, so the switches for
    /// automatic backup (global and per game) do not apply; an account and a
    /// game that is not ignored are still required.
    fn schedule_auto_backup(&self, game_id: String, requested: bool) {
        let service = self.clone();
        tauri::async_runtime::spawn(async move {
            if let Err(err) = service.auto_backup(&game_id, requested).await {
                tracing::warn!(error = %err, %game_id, "automatic backup failed");
            }
        });
    }

    /// The game's exit owes a backup, but nobody may be there to see it (the
    /// app quits or crashes, the PC is shut down right after the game): it is
    /// written down as the game starts, and the backup after the exit settles it.
    fn note_owed_from_start(&self, game_id: String) {
        let service = self.clone();
        tauri::async_runtime::spawn(async move {
            let id = game_id.clone();
            if let Err(err) = service.db.run(move |c| owe_if_automatic(c, &id, false, unix_now())).await {
                tracing::warn!(error = %err, %game_id, "could not note that the game is owed a backup");
            }
        });
    }

    async fn auto_backup(&self, game_id: &str, requested: bool) -> AppResult<()> {
        let id = game_id.to_owned();
        // Written down before the wait: closing the app now, or during the
        // upload, no longer loses this backup (`catch_up`).
        if !self.db.run(move |c| owe_if_automatic(c, &id, requested, unix_now())).await? {
            return Ok(());
        }
        // The connection was lost: it waits for the next connect (`catch_up`).
        if !self.is_connected().await? {
            tracing::info!(%game_id, "no Drive connection; the backup is noted for the next one");
            return Ok(());
        }
        let game = self.game(game_id).await?;
        lock(&self.pace).start_over(&game.id);
        let delay = self.db.run(|c| repo::settings(c)).await?.backup_delay_secs;
        let waiting = self.jobs.wait(&game);
        self.progress(&game, SyncPhase::Queued, None, None);
        // Let the game finish writing (and cloud launchers settle).
        let settle = async {
            tokio::time::sleep(Duration::from_secs(u64::from(delay))).await;
            Ok(())
        };
        let began = unix_now();
        if waiting.cancel.run(settle).await.is_err() {
            self.settle(&game, began).await;
            self.progress(&game, SyncPhase::Cancelled, None, None);
            return Ok(());
        }
        self.back_up_owed(&game, &waiting.cancel).await
    }

    /// Nothing is owed to the game any more: it was backed up, had nothing to
    /// back up, or the user stopped it. An exit after `began` stays owed, and
    /// so does a game at play: it goes on writing its saves.
    async fn settle(&self, game: &GameRef, began: i64) {
        if lock(&self.running).contains(&game.id) {
            return;
        }
        let id = game.id.clone();
        if let Err(err) = self.db.run(move |c| repo::settle_backup(c, &id, began)).await {
            tracing::warn!(error = %err, "could not settle an owed backup");
        }
    }

    /// The backup a closed game is owed. It stays owed while the game runs
    /// again (its next exit asks anew), while another job has the game, and
    /// when it fails.
    async fn back_up_owed(&self, game: &GameRef, cancel: &CancelToken) -> AppResult<()> {
        if lock(&self.running).contains(&game.id) {
            self.progress(game, SyncPhase::Unchanged, None, Some("Oyun yeniden başlatıldı".into()));
            return Ok(());
        }
        if self.jobs.has(&game.id) {
            // A manual backup (which covers this exit) or a restore is running;
            // settle the queued state instead of leaving it hanging.
            self.progress(game, SyncPhase::Unchanged, None, Some("Bu oyun için başka bir işlem sürüyordu".into()));
            return Ok(());
        }
        match self.run_backup(game, Unchanged::Skip, cancel).await {
            // Already shown; the user's own doing is nothing to log as a failure.
            Err(AppError::Cancelled) => Ok(()),
            done => done.map(|_| ()),
        }
    }

    /// Backs up, one after another, the games that are still owed it: the app
    /// was closed before their backup was done, or it failed. Without an
    /// account they wait for the next connect.
    async fn catch_up(&self) {
        if let Err(err) = self.try_catch_up().await {
            tracing::warn!(error = %err, "could not catch up on owed backups");
        }
    }

    /// Tries what is still owed again now and then, ever less often per game
    /// (`pace`) and never while a game runs. Says nothing: the first failure
    /// was reported, and its reason stays on the game's row until it is over.
    async fn retry_owed(&self) {
        let quiet = Self { quiet: true, ..self.clone() };
        loop {
            tokio::time::sleep(RETRY_LOOK_EVERY).await;
            quiet.tell_cut_off().await;
            quiet.catch_up().await;
        }
    }

    async fn try_catch_up(&self) -> AppResult<()> {
        if !self.is_connected().await? {
            return Ok(());
        }
        for (game_id, requested) in self.db.run(|c| repo::owed_backups(c)).await? {
            if self.quiet {
                if !lock(&self.running).is_empty() {
                    return Ok(());
                }
                // One that waits after its game's exit has its own moment.
                if !lock(&self.pace).is_due(&game_id, unix_now()) || self.jobs.game_ids().contains(&game_id) {
                    continue;
                }
            }
            let id = game_id.clone();
            if !self.db.run(move |c| backs_up_itself(c, &id, requested)).await? {
                self.db.run(move |c| repo::forget_owed_backup(c, &game_id)).await?;
                continue;
            }
            let game = self.game(&game_id).await?;
            // At play again, or still from before the app closed (seen in the
            // processes: not every open game is tracked): it stays owed.
            let (running, subject) = (self.running.clone(), game.clone());
            if !blocking(move || Ok(is_closed(&running, &subject))).await? {
                continue;
            }
            tracing::info!(%game_id, "catching up on an owed backup");
            match self.back_up_owed(&game, &CancelToken::default()).await {
                // The connection is gone: the rest would fail the same way.
                Err(err @ (AppError::AuthRequired | AppError::GoogleClientMissing)) => return Err(err),
                Err(err) => {
                    tracing::warn!(error = %err, %game_id, "an owed backup failed; it stays owed");
                    lock(&self.pace).failed(&game_id, unix_now(), matches!(err, AppError::Http(_)));
                }
                Ok(()) => lock(&self.pace).start_over(&game_id),
            }
        }
        Ok(())
    }

    // ── Status & settings ────────────────────────────────────────────────

    async fn is_connected(&self) -> AppResult<bool> {
        Ok(self.db.run(|c| repo::setting(c, repo::KEY_ACCOUNT_EMAIL)).await?.is_some())
    }

    async fn require_connected(&self) -> AppResult<()> {
        if self.is_connected().await? {
            Ok(())
        } else {
            Err(AppError::InvalidInput("Önce Google Drive'ı bağla".into()))
        }
    }

    pub async fn status(&self) -> AppResult<CloudStatus> {
        let (settings, email, lost, last_sync) = self
            .db
            .run(|c| {
                Ok((
                    repo::settings(c)?,
                    repo::setting(c, repo::KEY_ACCOUNT_EMAIL)?,
                    repo::setting(c, repo::KEY_CONNECTION_LOST)?,
                    repo::setting(c, repo::KEY_LAST_SYNC)?.and_then(|v| v.parse().ok()),
                ))
            })
            .await?;
        let client_configured = blocking(|| Ok(ClientCredentials::load()?.is_some())).await?;
        let index = self.manifest.summary();
        let manifest_checked = self.manifest.checked_at().await?;
        Ok(CloudStatus {
            connected: email.is_some(),
            connection_lost: email.is_none() && lost.is_some(),
            connecting: self.consents.phase(),
            client_configured,
            built_in_client: ClientCredentials::built_in().is_some(),
            account_email: email,
            last_sync_at: last_sync,
            active_jobs: self.jobs.active(),
            waiting_jobs: self.jobs.waiting(),
            backup_all: self.jobs.bulk(),
            settings,
            manifest: ManifestStatus {
                available: index.is_some(),
                fetched_at: manifest_checked,
                games: index.map_or(0, |i| u32::try_from(i.games).unwrap_or(u32::MAX)),
            },
        })
    }

    pub async fn update_settings(&self, settings: CloudSettings) -> AppResult<CloudStatus> {
        self.db.run(move |c| repo::save_settings(c, &settings)).await?;
        self.changed();
        self.status().await
    }

    pub async fn refresh_manifest(&self) -> AppResult<ManifestRefresh> {
        let not_modified = self.manifest.refresh(unix_now()).await?.is_none();
        self.changed();
        Ok(ManifestRefresh { not_modified, status: self.status().await? })
    }

    pub async fn search_manifest(&self, query: String) -> AppResult<Vec<String>> {
        let index = self.manifest.ensure(unix_now()).await?;
        Ok(index.search(&query, 20))
    }

    // ── Connecting ───────────────────────────────────────────────────────

    /// Runs the browser consent flow. Empty id/secret use the stored own
    /// client, else the built-in one.
    pub async fn connect(&self, client_id: String, client_secret: String) -> AppResult<CloudStatus> {
        let client = if client_id.trim().is_empty() && client_secret.trim().is_empty() {
            blocking(ClientCredentials::active)
                .await?
                .ok_or_else(|| AppError::InvalidInput("Client ID ve Client Secret gerekli".into()))?
        } else {
            ClientCredentials::parse(&client_id, &client_secret)?
        };
        let consent = self.consents.begin()?;
        self.changed();
        let result = self.consent_flow(client, &consent).await;
        drop(consent);
        self.changed();
        result?;
        self.status().await
    }

    pub fn cancel_connect(&self) {
        self.consents.cancel();
    }

    /// The consent page again, for a tab that was closed.
    pub async fn reopen_consent(&self) -> AppResult<()> {
        let address = self.consents.address()?;
        blocking(move || open_consent_page(&address)).await
    }

    fn locale(&self) -> Locale {
        let store = self.app.try_state::<AppearanceStore>();
        store.map_or_else(system_locale, |store| store.get().locale(system_locale()))
    }

    async fn consent_flow(&self, client: ClientCredentials, consent: &Consent) -> AppResult<()> {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.map_err(|err| consent::explained(err.into(), client.own))?;
        let redirect_uri = format!("http://127.0.0.1:{}", listener.local_addr()?.port());
        let pkce = Pkce::new()?;
        let state = oauth::random_token(32)?;
        let url = oauth::authorization_url(&client.id, &redirect_uri, &pkce.challenge, &state)?;
        open_consent_page(&url)?;
        consent.waits_at(url);
        self.changed();
        let account = Connecting { service: self, client: &client, pkce: &pkce, redirect_uri: &redirect_uri };
        consent::connect(listener, &state, consent, Limits::default(), || self.locale(), &account).await?;
        tracing::info!(own_client = client.own, "Google Drive connected");
        // Not waited for: the tab says "connected" by now, and so must the
        // app. The folder on Drive; then backups made before a reinstall show
        // up by themselves; then what failed, or was only noted, because the
        // connection was gone.
        let service = self.clone();
        tauri::async_runtime::spawn(async move {
            {
                // A first backup looks for the folder in its own turn: two at
                // once would make two.
                let _turn = service.scanning.lock().await;
                if let Err(err) = service.ensure_root().await {
                    tracing::warn!(error = %err, "could not prepare the Drive folder yet");
                }
            }
            service.scan_once(&[]).await;
            service.catch_up().await;
        });
        Ok(())
    }

    pub async fn disconnect(&self, forget_client: bool) -> AppResult<CloudStatus> {
        self.auth.disconnect(forget_client).await?;
        self.db.run(repo::clear_remote_state).await?;
        tracing::info!(forget_client, "Google Drive disconnected");
        self.changed();
        self.status().await
    }

    /// Lost authorisation (revoked / expired grant): the account is no longer
    /// connected. A build without a client is no such loss.
    async fn note_failure(&self, err: &AppError) {
        if matches!(err, AppError::AuthRequired) {
            if let Err(clear) = self.db.run(repo::lose_connection).await {
                tracing::warn!(error = %clear, "could not reset the cloud connection state");
            }
            self.changed();
        }
    }

    async fn ensure_root(&self) -> AppResult<String> {
        let cached = self.db.run(|c| repo::setting(c, repo::KEY_ROOT_FOLDER)).await?;
        let root = self.drive.ensure_root(cached.as_deref()).await?;
        if cached.as_deref() != Some(root.as_str()) {
            let id = root.clone();
            self.db.run(move |c| repo::set_setting(c, repo::KEY_ROOT_FOLDER, &id)).await?;
        }
        Ok(root)
    }

    // ── Games & save locations ───────────────────────────────────────────

    pub async fn games(&self) -> AppResult<Vec<CloudGame>> {
        let (games, configs, counts) = self
            .db
            .run(|c| {
                auto_ignore_known(c, unix_now())?;
                Ok((repo::games(c)?, repo::configs(c)?, repo::snapshot_counts(c)?))
            })
            .await?;
        let jobs: HashSet<String> = self.jobs.active().into_iter().collect();
        blocking(move || {
            let base = KnownFolders::current();
            Ok(games
                .iter()
                .map(|g| {
                    let folders = base.clone().with_install_dir(folders_for(g).install_dir);
                    view(g, configs.get(&g.id), &folders, counts.get(&g.id).copied().unwrap_or(0), jobs.contains(&g.id))
                })
                .collect())
        })
        .await
    }

    async fn game_view(&self, game_id: &str) -> AppResult<CloudGame> {
        let id = game_id.to_owned();
        let (game, cfg, count) = self
            .db
            .run(move |c| {
                auto_ignore_known(c, unix_now())?;
                let count = repo::snapshot_counts(c)?.get(&id).copied().unwrap_or(0);
                Ok((repo::game(c, &id)?, repo::config(c, &id)?, count))
            })
            .await?;
        let busy = self.jobs.has(game_id);
        blocking(move || Ok(view(&game, cfg.as_ref(), &folders_for(&game), count, busy))).await
    }

    pub async fn game_detail(&self, game_id: String) -> AppResult<CloudGameDetail> {
        let game = self.game_view(&game_id).await?;
        let snapshots = self.db.run(move |c| repo::snapshots(c, &game_id)).await?;
        Ok(CloudGameDetail { game, snapshots })
    }

    /// Fills the save locations from the manifest (`manifest_name` picks the
    /// entry; `None` matches by title / install folder). Manual paths stay.
    pub async fn detect(&self, game_id: String, manifest_name: Option<String>) -> AppResult<CloudGame> {
        let game = self.game(&game_id).await?;
        let index = self.manifest.ensure(unix_now()).await?;
        let picked = manifest_name.as_deref().map(str::trim).filter(|n| !n.is_empty());
        let entry = match picked {
            Some(name) => Some(index.get(name).ok_or_else(|| AppError::NotFound("Manifest kaydı".into()))?),
            None => index.find(&game.title, folders_for(&game).install_dir.as_deref()),
        };
        // Nothing to back up: an online game is excluded instead of failing.
        if picked.is_none() && entry.is_none_or(|e| e.paths.is_empty()) && self.exclude_if_online(&game).await? {
            self.changed();
            return self.game_view(&game_id).await;
        }
        let entry = entry.ok_or_else(|| AppError::NotFound("PCGamingWiki manifestinde bu oyun".into()))?.clone();
        self.update_config(&game_id, move |cfg| apply_manifest_entry(cfg, &entry)).await?;
        self.changed();
        self.game_view(&game_id).await
    }

    /// Asks Steam about a game the manifest knows no save for.
    async fn exclude_if_online(&self, game: &GameRef) -> AppResult<bool> {
        exclude_if_online(&self.db, &self.store, &game.id).await
    }

    /// Config with paths, auto-detecting from the manifest when it has none.
    async fn config_or_detect(&self, game: &GameRef) -> AppResult<SaveConfig> {
        let mut cfg = self.config(&game.id).await?;
        if !cfg.paths.is_empty() || is_standalone(&game.id) {
            return Ok(cfg);
        }
        let index = match self.manifest.ensure(unix_now()).await {
            Ok(index) => index,
            Err(err) => {
                tracing::warn!(error = %err, "manifest unavailable for auto-detection");
                return Ok(cfg);
            }
        };
        match index.find(&game.title, folders_for(game).install_dir.as_deref()) {
            Some(entry) if !entry.paths.is_empty() => {
                let entry = entry.clone();
                // The manifest may have taken a while to arrive: locations the
                // user picked meanwhile stay.
                let pick = move |cfg: &mut SaveConfig| {
                    if cfg.paths.is_empty() {
                        apply_manifest_entry(cfg, &entry);
                    }
                };
                cfg = self.update_config(&game.id, pick).await?;
                self.changed();
            }
            _ => {
                if self.exclude_if_online(game).await? {
                    cfg.ignored = true;
                    self.changed();
                }
            }
        }
        Ok(cfg)
    }

    pub async fn add_path(&self, game_id: String, path: String) -> AppResult<CloudGame> {
        let game = self.game(&game_id).await?;
        let template = blocking(move || {
            let picked = PathBuf::from(path.trim());
            if !picked.is_absolute() || !picked.exists() {
                return Err(AppError::NotFound("Seçilen klasör ya da dosya".into()));
            }
            let template = folders_for(&game).to_portable(&picked);
            if template.split('/').filter(|p| !p.is_empty()).count() < 2 {
                return Err(AppError::InvalidInput("Bu konum çok geniş; oyunun kendi kayıt klasörünü seç".into()));
            }
            // A literal '[' in a folder name must not act as a wildcard.
            Ok(template.replace('[', "[[]"))
        })
        .await?;
        self.update_config(&game_id, move |cfg| {
            if !cfg.paths.iter().any(|p| p.template.eq_ignore_ascii_case(&template)) {
                cfg.paths.push(SavePath { template, source: PathSource::Manual });
            }
        })
        .await?;
        let id = game_id.clone();
        self.db.run(move |c| repo::mark_ignore_decided(c, &id)).await?;
        self.changed();
        self.game_view(&game_id).await
    }

    pub async fn remove_path(&self, game_id: String, template: String) -> AppResult<CloudGame> {
        self.update_config(&game_id, move |cfg| {
            cfg.paths.retain(|p| p.template != template);
            if cfg.paths.iter().all(|p| p.source == PathSource::Manual) {
                cfg.manifest_name = None;
            }
            // Different locations, different content: the next backup must upload.
            cfg.last_local_hash = None;
        })
        .await?;
        let id = game_id.clone();
        self.db.run(move |c| repo::mark_ignore_decided(c, &id)).await?;
        self.changed();
        self.game_view(&game_id).await
    }

    pub async fn set_game_auto(&self, game_id: String, enabled: bool) -> AppResult<CloudGame> {
        self.game(&game_id).await?;
        self.update_config(&game_id, move |cfg| cfg.auto_backup = enabled).await?;
        self.changed();
        self.game_view(&game_id).await
    }

    pub async fn set_ignored(&self, game_id: String, ignored: bool) -> AppResult<CloudGame> {
        let id = game_id.clone();
        self.db
            .run(move |c| {
                repo::library_game(c, &id)?;
                repo::set_ignored(c, &id, ignored, unix_now())
            })
            .await?;
        self.changed();
        self.game_view(&game_id).await
    }

    // ── Saves of games that are not installed ────────────────────────────

    /// Looks for save folders of games that are not in the library and
    /// remembers them.
    pub async fn scan_disk(&self) -> AppResult<Vec<CloudGame>> {
        let index = self.manifest.ensure(unix_now()).await?;
        let (games, configs) = self.db.run(|c| Ok((repo::games(c)?, repo::configs(c)?))).await?;
        let found = blocking(move || {
            let base = KnownFolders::current();
            let mut names = HashSet::new();
            let mut dirs = Vec::new();
            for game in &games {
                let folders = folders_for(game);
                names.insert(manifest::normalize_title(&game.title));
                if let Some(entry) = index.find(&game.title, folders.install_dir.as_deref()) {
                    names.insert(manifest::normalize_title(&entry.name));
                }
                if let Some(cfg) = configs.get(&game.id) {
                    names.extend(cfg.manifest_name.iter().map(|n| manifest::normalize_title(n)));
                    dirs.extend(cfg.paths.iter().filter_map(|p| folders.resolve(&p.template).ok()));
                }
            }
            Ok(discovery::scan(&index.games, &base, &names, &dirs))
        })
        .await?;
        tracing::info!(found = found.len(), "disk scan for uninstalled saves finished");
        self.db
            .run(move |c| {
                let ids: Vec<String> = found.iter().map(|f| f.id.clone()).collect();
                for f in &found {
                    repo::upsert_standalone(c, &f.id, &f.name, &manifest_paths(&f.templates), unix_now())?;
                }
                repo::prune_standalones(c, &ids)
            })
            .await?;
        self.changed();
        self.archives().await
    }

    /// The remembered saves of games that are not installed.
    pub async fn archives(&self) -> AppResult<Vec<CloudGame>> {
        let (archives, configs, counts) = self
            .db
            .run(|c| {
                let archives = visible_archives(c)?;
                let mut configs = HashMap::new();
                for a in &archives {
                    if let Some(cfg) = repo::config(c, &a.id)? {
                        configs.insert(a.id.clone(), cfg);
                    }
                }
                Ok((archives, configs, repo::snapshot_counts(c)?))
            })
            .await?;
        let jobs: HashSet<String> = self.jobs.active().into_iter().collect();
        blocking(move || {
            let folders = KnownFolders::current();
            Ok(archives
                .iter()
                .map(|a| view(a, configs.get(&a.id), &folders, counts.get(&a.id).copied().unwrap_or(0), jobs.contains(&a.id)))
                .collect())
        })
        .await
    }

    // ── Backup ───────────────────────────────────────────────────────────

    /// Manual "back up now": Drive itself is asked whether it still has
    /// unchanged saves. `force` uploads even if nothing changed.
    pub async fn backup(&self, game_id: String, force: bool) -> AppResult<BackupResult> {
        let game = self.game(&game_id).await?;
        self.require_connected().await?;
        let unchanged = if force { Unchanged::Upload } else { Unchanged::SkipIfStored };
        self.run_backup(&game, unchanged, &CancelToken::default()).await?.ok_or_else(|| {
            AppError::NotFound("Yedeklenecek kayıt dosyası (kayıt konumu ekle ya da manifestten bul)".into())
        })
    }

    pub async fn backup_all(&self) -> AppResult<BackupAllReport> {
        self.require_connected().await?;
        let subjects = self.db.run(|c| backup_all_subjects(c)).await?;
        let run = self.jobs.begin_bulk(subjects.len())?;
        // The run's bar shows now; each game then announces only its end.
        self.changed();
        let result = self.backup_each(&subjects, &run).await;
        drop(run);
        // The last job announced its end while the run still was at work.
        self.changed();
        result
    }

    async fn backup_each(&self, subjects: &[GameRef], run: &BulkRun) -> AppResult<BackupAllReport> {
        let mut report = BackupAllReport::default();
        for (done, game) in subjects.iter().enumerate() {
            run.at(done);
            if run.cancel.is_cancelled() {
                report.stopped = true;
                break;
            }
            // Mixed saves would go up as the newest version, the one to restore.
            let id = game.id.clone();
            if self.db.run(move |c| is_cut_off(c, &id)).await? {
                report.skipped += 1;
                continue;
            }
            match self.run_backup(game, Unchanged::Skip, &run.cancel.child()).await {
                Ok(Some(r)) if r.uploaded => report.uploaded += 1,
                Ok(Some(_)) => report.unchanged += 1,
                Ok(None) | Err(AppError::Conflict(_)) => report.skipped += 1,
                Err(err @ (AppError::AuthRequired | AppError::GoogleClientMissing)) => return Err(err),
                Err(AppError::Cancelled) if run.cancel.is_cancelled() => {
                    report.stopped = true;
                    break;
                }
                Err(AppError::Cancelled) => report.cancelled += 1,
                Err(_) => report.failed += 1,
            }
        }
        Ok(report)
    }

    /// Stops the game's backup, running or waiting. `false`: there was none.
    pub fn cancel_backup(&self, game_id: &str) -> bool {
        let stopped = self.jobs.cancel_backup(game_id);
        tracing::info!(%game_id, stopped, "cancel of a backup asked for");
        stopped
    }

    /// Stops "back up all" and every other backup, running or waiting.
    pub fn cancel_all_backups(&self) -> bool {
        let stopped = self.jobs.cancel_all_backups();
        tracing::info!(stopped, "cancel of all backups asked for");
        stopped
    }

    /// One game's backup under its lock, with progress/bus events and the
    /// error recorded. `None` = nothing to back up (no location / no files).
    /// `Err(Cancelled)` = `cancel` went on before the new copy was verified.
    async fn run_backup(&self, game: &GameRef, unchanged: Unchanged, cancel: &CancelToken) -> AppResult<Option<BackupResult>> {
        let _job = self.jobs.begin_backup(game, cancel)?;
        let began = unix_now();
        // No `changed()` here: the row learns of the start from its progress
        // event, and every view that lists games would read them all again.
        let result = self.backup_locked(game, unchanged, cancel).await;
        if matches!(result, Ok(_) | Err(AppError::Cancelled)) {
            self.settle(game, began).await;
        }
        match &result {
            Ok(Some(r)) => {
                if let Some(snapshot) = &r.snapshot {
                    self.progress(game, SyncPhase::Done, Some(1.0), None);
                    self.bus.publish(DomainEvent::SaveSynced { game_id: game.id.clone(), snapshot_id: snapshot.id.clone() });
                } else {
                    self.progress(game, SyncPhase::Unchanged, None, None);
                }
            }
            Ok(None) => self.progress(game, SyncPhase::Unchanged, None, Some("Yedeklenecek kayıt dosyası yok".into())),
            Err(AppError::Cancelled) => {
                tracing::info!(game_id = %game.id, "backup cancelled");
                self.progress(game, SyncPhase::Cancelled, None, None);
            }
            Err(err) => {
                let message = err.to_string();
                tracing::warn!(error = %message, game_id = %game.id, "backup failed");
                let (id, stored) = (game.id.clone(), message.clone());
                if let Err(db_err) = self.db.run(move |c| repo::set_backup_error(c, &id, &stored, unix_now())).await {
                    tracing::warn!(error = %db_err, "could not record the backup error");
                }
                // A quiet try only repeats a failure that was told. A lost
                // authorisation is news: nothing is backed up from here on.
                if !self.quiet || matches!(err, AppError::AuthRequired) {
                    self.show(game, SyncPhase::Failed, None, Some(message.clone()));
                    self.bus.publish(DomainEvent::SaveSyncFailed { game_id: game.id.clone(), reason: message });
                }
                self.note_failure(err).await;
            }
        }
        drop(_job);
        self.changed();
        result
    }

    async fn backup_locked(&self, game: &GameRef, unchanged: Unchanged, cancel: &CancelToken) -> AppResult<Option<BackupResult>> {
        cancel.check()?;
        self.require_connected().await?;
        self.progress(game, SyncPhase::Scanning, None, None);
        let cfg = cancel.run(self.config_or_detect(game)).await?;
        if cfg.paths.is_empty() {
            return Ok(None);
        }
        let templates = cfg.templates();
        let folders = folders_for(game);
        let reading = cancel.clone();
        // Only reads: what is left of it after a cancel harms nothing.
        let read = blocking(move || {
            let collected = archive::collect(&folders, &templates)?;
            archive::require_readable(&collected)?;
            if collected.files.is_empty() {
                archive::require_drives(&collected)?;
                return Ok(None);
            }
            let digest = archive::digest(&collected, &reading)?;
            Ok(Some((collected, digest)))
        });
        let Some((collected, digest)) = cancel.run(read).await? else {
            return Ok(None);
        };
        let fingerprint = archive::fingerprint(&collected);
        let content_hash = digest.content_hash.clone();
        let game_id = game.id.clone();
        let up_to_date = BackupResult { uploaded: false, snapshot: None, pruned: 0 };
        if cancel.run(self.is_backed_up(&cfg, &content_hash, unchanged)).await? {
            self.db.run(move |c| repo::record_unchanged(c, &game_id, &fingerprint, unix_now())).await?;
            return Ok(Some(up_to_date));
        }
        // Asked only now: a game's guessed locations may be on a drive that is
        // away without any save of its there, and then nothing has changed.
        archive::require_drives(&collected)?;

        let keep = self.db.run(|c| repo::settings(c)).await?.keep_count;
        let folder_id = cancel.run(self.game_folder(game, cfg.drive_folder_id.as_deref())).await?;
        let created_at = unix_now();
        let tmp = self.tmp_dir.join(format!("{}.tar.zst", uuid::Uuid::new_v4()));
        let report = |sent: u64, total: u64| {
            let fraction = sent as f64 / total.max(1) as f64;
            self.progress(game, SyncPhase::Uploading, Some(fraction.min(1.0)), None);
        };
        let remote = DriveRemote { drive: &self.drive, progress: &report };
        let keep = usize::try_from(keep).unwrap_or(5);
        let force = unchanged == Unchanged::Upload;
        let stored = sync::store(&remote, &folder_id, &content_hash, keep, force, cancel, || {
            self.pack(game, &folder_id, Contents { collected, digest, created_at }, tmp.clone(), cancel)
        })
        .await;
        // Whatever became of it: sent, failed or cancelled half way.
        let _ = blocking(move || {
            let _ = std::fs::remove_file(&tmp);
            Ok(())
        })
        .await;

        let playtime_folder = folder_id.clone();
        let result = match stored? {
            Stored::AlreadyThere(all) => {
                let versions: Vec<Snapshot> = all.into_iter().map(|s| cached(s, &game.id, &game.title)).collect();
                let at = versions.iter().map(|s| s.created_at).max().unwrap_or(created_at);
                self.db
                    .run(move |c| {
                        let mark =
                            BackupMark { game_id: &game_id, folder_id: &folder_id, local_hash: &content_hash, fingerprint: &fingerprint, at };
                        repo::record_current(c, &mark, &versions, unix_now())
                    })
                    .await?;
                tracing::info!(game_id = %game.id, "Drive already has these saves; nothing uploaded");
                Ok(Some(up_to_date))
            }
            Stored::Uploaded(outcome) => {
                let snapshot = cached(outcome.snapshot, &game.id, &game.title);
                let pruned = u32::try_from(outcome.pruned.len()).unwrap_or(u32::MAX);
                let row = snapshot.clone();
                self.db
                    .run(move |c| {
                        let mark = BackupMark {
                            game_id: &game_id,
                            folder_id: &folder_id,
                            local_hash: &content_hash,
                            fingerprint: &fingerprint,
                            at: created_at,
                        };
                        record_upload(c, &mark, &row, &outcome.pruned, unchanged != Unchanged::Skip, unix_now())
                    })
                    .await?;
                tracing::info!(game_id = %game.id, pruned, "save snapshot uploaded");
                Ok(Some(BackupResult { uploaded: true, snapshot: Some(snapshot), pruned }))
            }
        };
        self.sync_playtime_quietly(game, &playtime_folder).await;
        result
    }

    /// Whether these saves are what was backed up last and a version of the
    /// game still holds them, as far as `unchanged` wants to know. Without
    /// one they go up again: the user may have deleted it on Drive.
    async fn is_backed_up(&self, cfg: &SaveConfig, content_hash: &str, unchanged: Unchanged) -> AppResult<bool> {
        if unchanged == Unchanged::Upload || cfg.last_local_hash.as_deref() != Some(content_hash) {
            return Ok(false);
        }
        let (id, hash) = (cfg.game_id.clone(), content_hash.to_owned());
        if !self.db.run(move |c| repo::has_version(c, &id, &hash)).await? {
            return Ok(false);
        }
        if unchanged == Unchanged::Skip {
            return Ok(true);
        }
        let Some(folder) = cfg.drive_folder_id.as_deref() else { return Ok(false) };
        Ok(self.drive.folder_owner(folder).await?.as_deref() == Some(cfg.game_id.as_str())
            && self.drive.snapshots(folder).await?.iter().any(|s| s.content_hash == content_hash))
    }

    /// The game's folder on Drive; made when there is none. Before one is
    /// made Drive is scanned once, and a folder an earlier install left for
    /// this game is taken over: a clean install gives every game a new id,
    /// and a second folder would upload everything again and never rotate
    /// the old one. A game whose folder another PC took over does not take
    /// one over again: the two would pass it back and forth.
    async fn game_folder(&self, game: &GameRef, known: Option<&str>) -> AppResult<String> {
        let mut known = known.map(str::to_owned);
        if known.is_none() {
            self.ensure_scanned().await?;
            known = self.config(&game.id).await?.drive_folder_id;
        }
        let root = self.ensure_root().await?;
        if let Some(own) = orphans::own_folder(&self.db, &self.drive, &root, known.as_deref(), &game.id).await? {
            return Ok(own);
        }
        if known.is_none()
            && let Some(folder) = self.adopt_match(game).await?
        {
            return Ok(folder);
        }
        let name = sync::folder_name(&game.title, &game.id);
        self.drive.create_game_folder(&root, &game.id, &name, &game.title).await
    }

    /// Takes over the one orphaned backup whose title is this game's alone.
    async fn adopt_match(&self, game: &GameRef) -> AppResult<Option<String>> {
        let unmatched = self.unmatched().await?;
        let Some(orphan) = sole_match(&unmatched, &game.id) else { return Ok(None) };
        let adopted = self.adopt_orphan(game, &orphan).await?;
        if adopted.is_some() {
            tracing::info!(game_id = %game.id, "took over the Drive folder an earlier install left for this game");
            self.changed();
        }
        Ok(adopted)
    }

    /// Packs the saves into `tmp`, ready to go up.
    async fn pack(
        &self,
        game: &GameRef,
        folder_id: &str,
        Contents { collected, digest, created_at }: Contents,
        tmp: PathBuf,
        cancel: &CancelToken,
    ) -> AppResult<PreparedUpload> {
        self.progress(game, SyncPhase::Packing, None, None);
        let content_hash = digest.content_hash.clone();
        let file_count = u32::try_from(digest.files.len()).unwrap_or(u32::MAX);
        let manifest = ArchiveManifest {
            format: archive::FORMAT_VERSION,
            game_id: game.id.clone(),
            game_title: game.title.clone(),
            created_at,
            content_hash: content_hash.clone(),
            roots: collected.roots.clone(),
            files: digest.files.clone(),
        };
        let path = tmp.clone();
        let packing = cancel.clone();
        // Waited for even when cancelled: the caller deletes `tmp` right after.
        let packed = blocking(move || {
            if let Some(dir) = path.parent() {
                std::fs::create_dir_all(dir)?;
            }
            archive::pack(&collected, &digest, &manifest, &path, &packing)
        })
        .await?;
        self.progress(game, SyncPhase::Uploading, Some(0.0), None);
        Ok(PreparedUpload {
            folder_id: folder_id.to_owned(),
            name: sync::snapshot_name(created_at, &content_hash),
            path: tmp,
            size: packed.size,
            sha256: packed.sha256,
            game_id: game.id.clone(),
            created_at,
            content_hash,
            file_count,
        })
    }

    // ── Drive scan ───────────────────────────────────────────────────────

    /// Rebuilds the snapshot cache from Drive (after a reinstall, or to see
    /// backups made on another PC with the same OAuth client).
    pub async fn scan_remote(&self) -> AppResult<RemoteScanReport> {
        self.require_connected().await?;
        let result = {
            let _turn = self.scanning.lock().await;
            match self.scan_remote_inner().await {
                Ok(mut report) => {
                    if !self.link_found(&[]).await.is_empty() {
                        report.unmatched = self.unmatched().await?;
                    }
                    Ok(report)
                }
                err => err,
            }
        };
        if let Err(err) = &result {
            self.note_failure(err).await;
        }
        self.changed();
        result
    }

    /// Scans Drive if it was not scanned since this account was connected,
    /// before anything decides on a game's folder (`game_folder`).
    async fn ensure_scanned(&self) -> AppResult<()> {
        let _turn = self.scanning.lock().await;
        if self.db.run(|c| repo::setting(c, repo::KEY_SCANNED_AT)).await?.is_some() {
            return Ok(());
        }
        self.scan_remote_inner().await?;
        self.changed();
        Ok(())
    }

    /// `ensure_scanned` at start-up, after connecting and when the library
    /// gains games, then the plain links (`link_found`): what a failure
    /// leaves undone, the next backup that needs a folder does. `added`: the
    /// games the library just got.
    async fn scan_once(&self, added: &[String]) {
        if !self.is_connected().await.unwrap_or(false) {
            return;
        }
        if let Err(err) = self.ensure_scanned().await {
            tracing::warn!(error = %err, "could not scan Drive for earlier backups");
            self.note_failure(&err).await;
            return;
        }
        let _turn = self.scanning.lock().await;
        self.link_found(added).await;
    }

    /// Links every orphan whose game is plain to see (`orphans::plan_links`),
    /// and a game in `added` that was deleted before (`orphans::back_again`),
    /// without touching a save on this PC, and tells the windows which games
    /// got their backups (`vanta://cloud-linked`). A game at work is skipped:
    /// its backup takes the orphan itself (`game_folder`). The caller holds
    /// the scan turn. Never fails: what it could not do waits for the next
    /// scan.
    async fn link_found(&self, added: &[String]) -> Vec<LinkedBackup> {
        let linked = match self.try_link_found(added).await {
            Ok(linked) => linked,
            Err(err) => {
                tracing::warn!(error = %err, "could not link earlier backups to their games");
                self.note_failure(&err).await;
                Vec::new()
            }
        };
        if !linked.is_empty() {
            tracing::info!(games = linked.len(), "earlier backups linked themselves to their games");
            self.changed();
            self.emit(CLOUD_LINKED_EVENT, linked.clone());
        }
        linked
    }

    async fn try_link_found(&self, added: &[String]) -> AppResult<Vec<LinkedBackup>> {
        let added = added.to_vec();
        let plan: Vec<(GameRef, Option<String>)> = self
            .db
            .run(move |c| {
                let (games, configs, counts) = (repo::games(c)?, repo::configs(c)?, repo::snapshot_counts(c)?);
                let links = orphans::plan_links(&unmatched_in(c)?, &games, &configs, &counts);
                let back = orphans::back_again(&added, &games, &configs, &counts);
                Ok(links.into_iter().map(|(g, orphan)| (g, Some(orphan))).chain(back.into_iter().map(|g| (g, None))).collect())
            })
            .await?;
        if plan.is_empty() {
            return Ok(Vec::new());
        }
        let root = self.ensure_root().await?;
        let mut linked = Vec::new();
        for (game, orphan) in plan {
            let Ok(job) = self.jobs.begin_restore(&game) else { continue };
            let result = match orphan {
                Some(orphan) => orphans::link_alone(&self.db, &self.drive, &root, &game, &orphan).await,
                None => orphans::relink(&self.db, &self.drive, &root, &game).await,
            };
            match result {
                Ok(Some(folder)) => {
                    tracing::info!(game_id = %game.id, "an earlier install's backups linked themselves to the game");
                    self.sync_playtime_quietly(&game, &folder).await;
                    linked.push(LinkedBackup { game_id: game.id.clone(), title: game.title.clone() });
                }
                Ok(None) => {}
                // The connection is gone: the rest would fail the same way.
                Err(err @ (AppError::AuthRequired | AppError::GoogleClientMissing)) => return Err(err),
                Err(err) => tracing::warn!(error = %err, game_id = %game.id, "could not link an earlier backup"),
            }
            drop(job);
        }
        Ok(linked)
    }

    async fn scan_remote_inner(&self) -> AppResult<RemoteScanReport> {
        let Some(root) = self.drive.find_root().await? else {
            // Also when the user deleted it: nothing is backed up any more.
            self.db
                .run(|c| {
                    repo::replace_snapshots(c, &[], &[], unix_now())?;
                    repo::replace_playtime(c, &[])?;
                    repo::set_setting(c, repo::KEY_SCANNED_AT, &unix_now().to_string())
                })
                .await?;
            return Ok(RemoteScanReport { folders: 0, snapshots: 0, unmatched: Vec::new() });
        };
        let root_id = root.clone();
        self.db.run(move |c| repo::set_setting(c, repo::KEY_ROOT_FOLDER, &root_id)).await?;
        let folders = self.drive.game_folders(&root).await?;
        let mut found: Vec<(Snapshot, String)> = Vec::new();
        let mut folder_of: Vec<(String, String)> = Vec::new();
        for folder in &folders {
            let Some(game_id) = folder.app_properties.get("vanta_game_id").cloned() else { continue };
            let title = folder.app_properties.get("vanta_title").cloned().unwrap_or_else(|| folder.name.clone());
            folder_of.push((game_id.clone(), folder.id.clone()));
            // After a reinstall the folder is all that remembers these saves.
            // No locations are guessed: a restore takes them from the snapshot.
            if is_standalone(&game_id) {
                let (id, name) = (game_id.clone(), title.clone());
                self.db.run(move |c| repo::upsert_standalone(c, &id, &name, &[], unix_now())).await?;
            }
            for remote in self.drive.snapshots(&folder.id).await? {
                // The folder decides the owner (an adopted folder keeps old file properties).
                found.push((cached(remote, &game_id, &title), folder.id.clone()));
            }
        }
        // Each folder's playtime as its file's properties say (no download).
        let mut played: HashMap<String, (u64, usize)> = HashMap::new();
        for file in self.drive.all_playtime_files().await? {
            let (Some(folder), Some(total)) = (file.parents.first(), file.prop("vanta_playtime").and_then(|v| v.parse::<u64>().ok())) else {
                continue;
            };
            let sessions = file.prop("vanta_sessions").and_then(|v| v.parse().ok()).unwrap_or(0);
            let kept = played.entry(folder.clone()).or_insert((total, sessions));
            if total > kept.0 {
                *kept = (total, sessions);
            }
        }
        let played: Vec<(String, u64, usize)> = played.into_iter().map(|(f, (t, n))| (f, t, n)).collect();
        let folder_count = u32::try_from(folder_of.len()).unwrap_or(u32::MAX);
        let snapshot_count = u32::try_from(found.len()).unwrap_or(u32::MAX);
        self.db
            .run(move |c| {
                let rows: Vec<SnapshotRow<'_>> = found.iter().map(|(s, f)| SnapshotRow { snapshot: s, folder_id: f }).collect();
                repo::replace_snapshots(c, &rows, &folder_of, unix_now())?;
                repo::replace_playtime(c, &played)?;
                repo::set_setting(c, repo::KEY_SCANNED_AT, &unix_now().to_string())
            })
            .await?;
        Ok(RemoteScanReport { folders: folder_count, snapshots: snapshot_count, unmatched: self.unmatched().await? })
    }

    /// Cached snapshots whose game is not in the library, one entry per game.
    pub async fn unmatched(&self) -> AppResult<Vec<UnmatchedBackup>> {
        self.db.run(|c| unmatched_in(c)).await
    }

    /// Moves the Drive backups of an orphan or of a game that is not
    /// installed to the Drive trash (`orphans::delete_backup`); the saves on
    /// this PC stay. A game of the library is refused. Returns how many
    /// versions went.
    pub async fn delete_backup(&self, game_id: String) -> AppResult<u32> {
        if !drive::valid_id(&game_id) {
            return Err(AppError::InvalidInput("Geçersiz yedek kimliği".into()));
        }
        self.require_connected().await?;
        let id = game_id.clone();
        let doomed = self.db.run(move |c| orphans::doomed(c, &id)).await?;
        let subject = GameRef { id: game_id.clone(), title: doomed.title, install_dir: String::new() };
        let job = self.jobs.begin_restore(&subject)?;
        self.changed();
        let result = orphans::delete_backup(&self.db, &self.drive, &game_id).await;
        match &result {
            Ok(_) if is_standalone(&game_id) => self.drop_archive_if_empty(&game_id).await,
            Ok(_) => {}
            Err(err) => self.note_failure(err).await,
        }
        drop(job);
        self.changed();
        result
    }

    /// An uninstalled-save entry whose last trace was on Drive goes from the
    /// list; one with saves on this PC stays, to be backed up again.
    async fn drop_archive_if_empty(&self, id: &str) {
        let id = id.to_owned();
        let db = self.db.clone();
        let dropped = blocking(move || {
            let cfg = db.run_blocking(|c| repo::config(c, &id))?;
            let templates = cfg.map(|cfg| cfg.templates()).unwrap_or_default();
            let local = !templates.is_empty()
                && archive::collect(&KnownFolders::current(), &templates)
                    .is_ok_and(|found| !found.files.is_empty() || archive::require_complete(&found).is_err());
            if !local {
                db.run_blocking(|c| repo::delete_standalone(c, &id))?;
            }
            Ok(())
        })
        .await;
        if let Err(err) = dropped {
            tracing::warn!(error = %err, "could not tidy the uninstalled-save entry");
        }
    }

    // ── Restore ──────────────────────────────────────────────────────────

    /// Restores `snapshot_id` into `game_id`'s save folders: download →
    /// SHA-256 check → safe unpack → safety backup of every file about to be
    /// overwritten (`restore-backups/`) → all files replaced at once, if the
    /// game is still closed ([`put_back`]). Nothing is deleted.
    pub async fn restore(&self, game_id: String, snapshot_id: String) -> AppResult<RestoreReport> {
        if !drive::valid_id(&snapshot_id) {
            return Err(AppError::InvalidInput("Geçersiz yedek kimliği".into()));
        }
        let game = self.game(&game_id).await?;
        self.require_connected().await?;
        let job = self.jobs.begin_restore(&game)?;
        // Not every open game is tracked (a slow Steam start, started outside
        // the app), so the processes are read too. Asked again right before
        // the first file changes.
        let (running, subject) = (self.running.clone(), game.clone());
        if !blocking(move || Ok(is_closed(&running, &subject))).await? {
            return Err(AppError::Conflict(RUNNING.into()));
        }
        self.changed();
        let result = self.restore_locked(&game, &snapshot_id).await;
        match &result {
            Ok(_) => self.progress(&game, SyncPhase::Restored, Some(1.0), None),
            Err(err) => {
                self.progress(&game, SyncPhase::Failed, None, Some(err.to_string()));
                self.note_failure(err).await;
            }
        }
        drop(job);
        self.changed();
        result
    }

    async fn restore_locked(&self, game: &GameRef, snapshot_id: &str) -> AppResult<RestoreReport> {
        let id = snapshot_id.to_owned();
        let cached = self.db.run(move |c| repo::snapshot(c, &id)).await?;
        let (expected_sha, owner) = match &cached {
            Some(s) if !s.sha256.is_empty() => (s.sha256.clone(), s.game_id.clone()),
            _ => {
                let file = self.drive.get(snapshot_id).await?;
                let remote = file.to_snapshot().ok_or_else(|| AppError::NotFound("Vanta Deck yedeği".into()))?;
                let sha = file
                    .sha256_checksum
                    .clone()
                    .or(remote.sha256)
                    .ok_or_else(|| AppError::Integrity("Yedeğin SHA-256 özeti bilinmiyor".into()))?;
                (sha, remote.game_id)
            }
        };
        let (from, to) = (owner.clone(), game.id.clone());
        self.db.run(move |c| check_restore_owner(c, &from, &to)).await?;

        self.progress(game, SyncPhase::Downloading, None, None);
        let work = self.tmp_dir.join(format!("restore-{}", uuid::Uuid::new_v4()));
        let work_dir = work.clone();
        blocking(move || Ok(std::fs::create_dir_all(&work_dir)?)).await?;
        let outcome = self.download_and_put_back(&game.id, snapshot_id, &expected_sha, &owner, &work).await;
        let _ = blocking(move || {
            let _ = std::fs::remove_dir_all(&work);
            Ok(())
        })
        .await;
        let (game, restored) = outcome?;
        // The saves are back: a failure to note it is not a failed restore.
        if let Err(err) = self.note_restored(&game, &owner, &restored.manifest).await {
            tracing::warn!(error = %err, game_id = %game.id, "could not record what was restored");
        }
        let id = snapshot_id.to_owned();
        if let Ok(Some(folder)) = self.db.run(move |c| repo::folder_of_snapshot(c, &id)).await {
            self.sync_playtime_quietly(&game, &folder).await;
        }
        tracing::info!(game_id = %game.id, files = restored.files, "snapshot restored");
        Ok(RestoreReport {
            files_restored: u32::try_from(restored.files).unwrap_or(u32::MAX),
            safety_backup: restored.safety.map(|p| p.display().to_string()),
        })
    }

    /// Returns the game as it is after the download, and what was put back.
    async fn download_and_put_back(
        &self,
        game_id: &str,
        snapshot_id: &str,
        expected_sha: &str,
        owner: &str,
        work: &Path,
    ) -> AppResult<(GameRef, Restored)> {
        let archive = work.join("snapshot.tar.zst");
        self.drive.download(snapshot_id, &archive, MAX_DOWNLOAD_BYTES).await?;
        // That may have taken minutes: the game may have been moved or
        // removed, or its locations changed.
        let game = self.game(game_id).await?;
        self.progress(&game, SyncPhase::Restoring, None, None);
        let safety_name = format!("{}.tar.zst", sync::utc_stamp(unix_now()));
        let folder_name = sync::folder_name(&game.title, &game.id);
        let job = PutBack {
            folders: folders_for(&game),
            allowed: self.config(game_id).await?.templates(),
            archive,
            expected_sha: expected_sha.to_ascii_lowercase(),
            staging: work.join("staging"),
            safety: self.backups_dir.join(&folder_name).join(safety_name),
            mark: self.marks_dir.join(format!("{folder_name}.json")),
            from: (owner != game.id).then(|| owner.to_owned()),
            game: game.clone(),
        };
        let writing = Writing::begin(&self.writing);
        let (running, stopping) = (self.running.clone(), self.stopping.clone());
        let restored = blocking(move || {
            let _writing = writing;
            put_back(&job, &|| !stopping.load(Ordering::SeqCst) && is_closed(&running, &job.game))
        })
        .await?;
        Ok((game, restored))
    }

    /// Remembers what a restore taught about `game`: an orphan's Drive folder
    /// it took over, its save locations when it had none, and that the saves
    /// now are what is on Drive.
    async fn note_restored(&self, game: &GameRef, owner: &str, manifest: &ArchiveManifest) -> AppResult<()> {
        let cfg = self.config(&game.id).await?;
        // Adopt an orphaned backup (made before a reinstall) for this game.
        let adopted = if owner != game.id && cfg.drive_folder_id.is_none() {
            self.adopt_orphan(game, owner).await.unwrap_or_else(|err| {
                tracing::warn!(error = %err, "could not adopt the backup folder");
                None
            })
        } else {
            None
        };
        // If local saves now equal the snapshot, the next backup has nothing to
        // upload; a snapshot that stayed in another folder is no backup of this game.
        let own = owner == game.id || adopted.is_some();
        let templates = if cfg.paths.is_empty() { manifest.roots.clone() } else { cfg.templates() };
        let folders = folders_for(game);
        let local = blocking(move || {
            let collected = archive::collect(&folders, &templates)?;
            archive::require_complete(&collected)?;
            Ok((archive::digest(&collected, &CancelToken::default())?.content_hash, archive::fingerprint(&collected)))
        })
        .await;
        let same = local.ok().filter(|(hash, _)| own && *hash == manifest.content_hash);
        let roots = manifest.roots.clone();
        self.update_config(&game.id, move |cfg| {
            // Also of an earlier restore that was cut off.
            cfg.last_error = None;
            if adopted.is_some() {
                cfg.drive_folder_id = adopted;
            }
            if cfg.paths.is_empty() {
                cfg.paths = roots.into_iter().map(|template| SavePath { template, source: PathSource::Manual }).collect();
            }
            if let Some((hash, fingerprint)) = same {
                cfg.last_local_hash = Some(hash);
                cfg.last_fingerprint = Some(fingerprint);
            }
        })
        .await?;
        Ok(())
    }

    /// Re-labels the orphan's Drive folder for `game`; returns it, or `None`
    /// when the orphan has none any more.
    async fn adopt_orphan(&self, game: &GameRef, orphan_id: &str) -> AppResult<Option<String>> {
        orphans::adopt(&self.db, &self.drive, game, orphan_id).await
    }

    // ── Linking ──────────────────────────────────────────────────────────

    /// Links an orphaned backup to a library game without touching the saves
    /// on this PC: the game takes over the orphan's folder, or, when it has a
    /// folder already, the orphan's versions move into it and the emptied
    /// folder goes. Rotation then keeps the newest ones.
    pub async fn link_backup(&self, game_id: String, orphan_id: String) -> AppResult<()> {
        if is_standalone(&game_id) || orphan_id == game_id {
            return Err(AppError::InvalidInput("Bu yedek bu oyuna bağlanamaz".into()));
        }
        let game = self.game(&game_id).await?;
        self.require_connected().await?;
        let (from, to) = (orphan_id.clone(), game.id.clone());
        self.db.run(move |c| check_restore_owner(c, &from, &to)).await?;
        let job = self.jobs.begin_restore(&game)?;
        self.changed();
        let result = self.link_locked(&game, &orphan_id).await;
        if let Err(err) = &result {
            self.note_failure(err).await;
        }
        drop(job);
        self.changed();
        result
    }

    async fn link_locked(&self, game: &GameRef, orphan_id: &str) -> AppResult<()> {
        let orphan_folder =
            orphans::orphan_folder(&self.db, &self.drive, &game.id, orphan_id).await?.ok_or_else(|| AppError::NotFound("Bulut yedeği".into()))?;
        let known = self.config(&game.id).await?.drive_folder_id;
        let root = self.ensure_root().await?;
        let own = orphans::own_folder(&self.db, &self.drive, &root, known.as_deref(), &game.id).await?;
        let folder = match own {
            Some(own) if own != orphan_folder => {
                let mut moved = 0usize;
                for snapshot in self.drive.snapshots(&orphan_folder).await? {
                    self.drive.move_file(&snapshot.id, &orphan_folder, &own).await?;
                    moved += 1;
                }
                // Its playtime file goes along; the sync below makes one of two.
                for file in self.drive.playtime_files(&orphan_folder).await? {
                    self.drive.move_file(&file.id, &orphan_folder, &own).await?;
                }
                // Whatever else is in it stays, and so does the folder.
                if self.drive.is_empty(&orphan_folder).await? {
                    self.drive.delete(&orphan_folder).await?;
                }
                let (from, to, title, into) = (orphan_id.to_owned(), game.id.clone(), game.title.clone(), own.clone());
                self.db.run(move |c| repo::move_snapshots(c, &from, &to, &title, Some(&into))).await?;
                tracing::info!(game_id = %game.id, moved, "merged an earlier install's backups into the game's folder");
                own
            }
            _ => self.adopt_orphan(game, orphan_id).await?.ok_or_else(|| AppError::NotFound("Bulut yedeği".into()))?,
        };
        let linked = folder.clone();
        self.update_config(&game.id, move |cfg| cfg.drive_folder_id = Some(linked)).await?;
        self.sync_playtime_quietly(game, &folder).await;
        Ok(())
    }

    // ── Playtime ─────────────────────────────────────────────────────────

    /// Best effort: saves are what a backup is for, and the next sync
    /// catches up on what this one missed.
    async fn sync_playtime_quietly(&self, game: &GameRef, folder: &str) {
        if let Err(err) = self.sync_playtime(game, folder).await {
            tracing::warn!(error = %err, game_id = %game.id, "could not sync playtime with Drive");
        }
    }

    /// Brings the game's sessions and its folder's `playtime.json` together:
    /// what Drive has and this PC lacks goes to the library
    /// (`PlaySessionsFound`), and the union goes up when it says more than Drive.
    /// What other PCs' folders know of the game is part of the union.
    async fn sync_playtime(&self, game: &GameRef, folder: &str) -> AppResult<()> {
        // An uninstalled-save entry has no sessions; its file waits for the game.
        if is_standalone(&game.id) {
            return Ok(());
        }
        let id = game.id.clone();
        let local = self.db.run(move |c| repo::local_sessions(c, &id)).await?;
        let files = self.drive.playtime_files(folder).await?;
        let mut remote: Vec<PlaySpan> = Vec::new();
        let mut in_first: Option<Vec<PlaySpan>> = None;
        let mut unreadable = false;
        for (i, file) in files.iter().enumerate() {
            let bytes = self.drive.read_small(&file.id, playtime::MAX_BYTES).await?;
            match playtime::decode(&bytes) {
                Ok(spans) => {
                    remote = playtime::union(&remote, &spans);
                    if i == 0 {
                        in_first = Some(spans);
                    }
                }
                // Maybe a newer format: read what can be, overwrite nothing.
                Err(err) => {
                    tracing::warn!(error = %err, "a playtime file on Drive could not be read");
                    unreadable = true;
                }
            }
        }
        let elsewhere = orphans::played_elsewhere(&self.db, &self.drive, game, folder).await?;
        let merged = playtime::union(&playtime::union(&remote, &elsewhere), &local);
        let found = playtime::missing(&local, &merged);
        if !found.is_empty() {
            tracing::info!(game_id = %game.id, sessions = found.len(), "play sessions found on Drive");
            self.bus.publish(DomainEvent::PlaySessionsFound { game_id: game.id.clone(), sessions: found });
        }
        let (total, count) = (playtime::total_secs(&merged), merged.len());
        if !unreadable && count > 0 && (files.len() > 1 || in_first.as_ref() != Some(&merged)) {
            let body = playtime::encode(&game.title, &merged)?;
            let (total_text, count_text) = (total.to_string(), count.to_string());
            let props = [("vanta_kind", "playtime"), ("vanta_playtime", total_text.as_str()), ("vanta_sessions", count_text.as_str())];
            self.drive.write_json(files.first().map(|f| f.id.as_str()), folder, playtime::FILE_NAME, &props, &body).await?;
            for extra in files.iter().skip(1) {
                self.drive.delete(&extra.id).await?;
            }
        }
        let folder_id = folder.to_owned();
        self.db.run(move |c| repo::set_folder_playtime(c, &folder_id, total, count)).await?;
        Ok(())
    }
}

/// What a backup does with saves that are what was backed up last.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Unchanged {
    /// Nothing, while this PC knows a version that holds them.
    Skip,
    /// Nothing, while Drive still has that version (the user asked).
    SkipIfStored,
    /// Uploads them again.
    Upload,
}

/// The saves as one backup found them.
struct Contents {
    collected: Collected,
    digest: ContentDigest,
    created_at: i64,
}

/// A downloaded snapshot and where it goes.
struct PutBack {
    game: GameRef,
    folders: KnownFolders,
    /// The game's own save locations.
    allowed: Vec<String>,
    archive: PathBuf,
    /// Lower-case hex.
    expected_sha: String,
    staging: PathBuf,
    /// Where the files about to be overwritten are saved first.
    safety: PathBuf,
    /// The note that says a restore is changing files (`cut_off`).
    mark: PathBuf,
    /// Whose backup it is, when it is not the game's own.
    from: Option<String>,
}

#[derive(Debug)]
struct Restored {
    manifest: ArchiveManifest,
    files: usize,
    /// `None`: nothing was there to overwrite.
    safety: Option<PathBuf>,
}

/// Checks a downloaded snapshot and puts it over the saves, all files or
/// none. `may_write` is asked once, when everything slow is done and the next
/// step is the first that changes a save. Blocking.
fn put_back(job: &PutBack, may_write: &dyn Fn() -> bool) -> AppResult<Restored> {
    if archive::sha256_file(&job.archive)? != job.expected_sha {
        return Err(AppError::Integrity("İndirilen yedek bozuk (SHA-256 tutmuyor); hiçbir dosyaya dokunulmadı".into()));
    }
    let manifest = archive::unpack(&job.archive, &job.staging)?;
    let targets = archive::restore_targets(&manifest, &job.folders, &job.allowed, &job.staging)?;
    let existing = archive::existing_targets(&manifest, &targets)?;
    let safety = if existing.files.is_empty() { None } else { Some(save_first(job, &existing)?) };

    // From here on there is a safety backup: every failure says where.
    let safe = safety.as_deref();
    let files = targets.iter().map(|t| (t.staged.as_path(), t.target.as_path()));
    let swap = Swap::prepare(files).map_err(|err| stopped(&err.into(), &[], safe))?;
    // Gone again when this ends, well or not; a power cut leaves it.
    let restore = CutOff { game_id: job.game.id.clone(), title: job.game.title.clone(), safety: safety.clone(), from: job.from.clone() };
    let _mark = Mark::leave(&job.mark, &restore).map_err(|err| stopped(&err, &[], safe))?;
    if !may_write() {
        return Err(stopped(&AppError::Conflict(STARTED_MEANWHILE.into()), &[], safe));
    }
    let files = swap.commit().map_err(|err| stopped(&err.cause.into(), &err.stuck, safe))?;
    Ok(Restored { manifest, files, safety })
}

/// Packs the files a restore is about to overwrite.
fn save_first(job: &PutBack, existing: &Collected) -> AppResult<PathBuf> {
    if let Some(dir) = job.safety.parent() {
        std::fs::create_dir_all(dir)?;
    }
    // Part of a restore, which is not cancelled (`jobs`).
    let go = CancelToken::default();
    let digest = archive::digest(existing, &go)?;
    let manifest = ArchiveManifest {
        format: archive::FORMAT_VERSION,
        game_id: job.game.id.clone(),
        game_title: job.game.title.clone(),
        created_at: unix_now(),
        content_hash: digest.content_hash.clone(),
        roots: existing.roots.clone(),
        files: digest.files.clone(),
    };
    if let Err(err) = archive::pack(existing, &digest, &manifest, &job.safety, &go) {
        // Half an archive is no backup.
        let _ = std::fs::remove_file(&job.safety);
        return Err(err);
    }
    Ok(job.safety.clone())
}

/// Why a restore stopped after its safety backup was made, what became of the
/// saves (`stuck`: files that did not get their old contents back) and where
/// that backup is.
fn stopped(cause: &AppError, stuck: &[PathBuf], safety: Option<&Path>) -> AppError {
    let cause = cause.to_string();
    let saves = match stuck {
        [] => "Kayıt dosyaların değişmedi".to_owned(),
        [only] => format!("Bu dosya eski hâline döndürülemedi: {}", only.display()),
        [first, rest @ ..] => format!("{} dosya eski hâline döndürülemedi: {} ve diğerleri", rest.len() + 1, first.display()),
    };
    let backup = safety.map(|path| format!(" Üzerine yazılacak dosyaların yedeği: {}", path.display())).unwrap_or_default();
    AppError::RestoreFailed(format!("{}. {saves}.{backup}", cause.trim_end_matches('.')))
}

/// The game's row says that its restore was cut off, at `at`. A backup owed
/// from before is dropped: the mixed saves would go up as the newest version,
/// the very one the user is about to restore. An exit since then owes one, also
/// while the note waits for a main window over several starts.
fn note_cut_off(c: &rusqlite::Connection, restore: &CutOff, at: i64, now: i64) -> AppResult<()> {
    let safety = restore.safety.as_deref().map(|path| path.display().to_string());
    let cut = SaveError::RestoreCut { safety, from: restore.from.clone() };
    repo::settle_backup(c, &restore.game_id, at)?;
    repo::update_config(c, &restore.game_id, now, |cfg| cfg.last_error = Some(cut))?;
    Ok(())
}

/// A snapshot on Drive as the local cache keeps it.
fn cached(remote: RemoteSnapshot, game_id: &str, title: &str) -> Snapshot {
    Snapshot {
        id: remote.id,
        game_id: game_id.to_owned(),
        game_title: title.to_owned(),
        file_name: remote.name,
        created_at: remote.created_at,
        size_bytes: remote.size,
        file_count: remote.file_count,
        sha256: remote.sha256.unwrap_or_default(),
        content_hash: remote.content_hash,
    }
}

/// Opens Google's consent page in the default browser. Only that host.
fn open_consent_page(url: &str) -> AppResult<()> {
    let parsed = reqwest::Url::parse(url).map_err(|e| AppError::InvalidInput(e.to_string()))?;
    if parsed.scheme() != "https" || parsed.host_str() != Some(oauth::AUTH_HOST) {
        return Err(AppError::InvalidInput("Beklenmeyen yetkilendirme adresi".into()));
    }
    tauri_plugin_opener::open_url(url, None::<&str>).map_err(|err| {
        tracing::warn!(error = %err, "could not open the browser");
        consent::browser_not_opened()
    })
}

/// A snapshot restores into its own game, or a library game adopts an orphan
/// (its game is not in the library, e.g. after a reinstall or because the
/// store removed it). It never goes into
/// another game, and uninstalled-save entries only take their own.
fn check_restore_owner(c: &rusqlite::Connection, owner: &str, target: &str) -> AppResult<()> {
    if owner == target {
        return Ok(());
    }
    if is_standalone(target) {
        return Err(AppError::Conflict("Bu yedek başka bir oyunun kayıtlarına ait".into()));
    }
    if !repo::in_library(c, owner)? {
        return Ok(());
    }
    let other = repo::library_game(c, owner)?;
    Err(AppError::Conflict(format!("Bu yedek kütüphanedeki başka bir oyuna ait: {}", other.title)))
}

fn manifest_paths(templates: &[String]) -> Vec<SavePath> {
    templates.iter().map(|t| SavePath { template: t.clone(), source: PathSource::Manifest }).collect()
}

/// Cached snapshots whose game is not in the library, one entry per game;
/// the archives have their own section.
fn unmatched_in(c: &rusqlite::Connection) -> AppResult<Vec<UnmatchedBackup>> {
    let mut orphans = repo::orphan_snapshots(c)?;
    let archives = visible_archives(c)?;
    orphans.retain(|s| !archives.iter().any(|a| a.id == s.game_id));
    let played = repo::playtime_by_game(c)?;
    let mut grouped = group_unmatched(&orphans, &repo::games(c)?);
    for backup in &mut grouped {
        backup.playtime_secs = played.get(&backup.game_id).copied();
    }
    Ok(grouped)
}

/// Standalone entries to show: one whose game is in the library again is that
/// game's business (its backups then show as unmatched, with a suggestion).
fn visible_archives(c: &rusqlite::Connection) -> AppResult<Vec<GameRef>> {
    let games = repo::games(c)?;
    let configs = repo::configs(c)?;
    let owned: HashSet<String> = games
        .iter()
        .map(|g| manifest::normalize_title(&g.title))
        .chain(games.iter().filter_map(|g| Path::new(&g.install_dir).file_name()).map(|n| manifest::normalize_title(&n.to_string_lossy())))
        .chain(configs.values().filter_map(|cfg| cfg.manifest_name.as_deref().map(manifest::normalize_title)))
        .collect();
    Ok(repo::standalones(c)?.into_iter().filter(|a| !owned.contains(&manifest::normalize_title(&a.title))).collect())
}

/// Whether a restore of the game was cut off and nothing has settled it since.
fn is_cut_off(c: &rusqlite::Connection, game_id: &str) -> AppResult<bool> {
    Ok(repo::config(c, game_id)?.is_some_and(|cfg| matches!(cfg.last_error, Some(SaveError::RestoreCut { .. }))))
}

/// An upload went through. After a restore that was cut off, only a backup
/// `asked` for this game ends the warning: one made by itself after the game
/// closed says nothing about whether the saves are still mixed.
fn record_upload(c: &mut rusqlite::Connection, mark: &BackupMark<'_>, uploaded: &Snapshot, pruned: &[String], asked: bool, now: i64) -> AppResult<()> {
    let cut = repo::config(c, mark.game_id)?.and_then(|cfg| cfg.last_error).filter(|error| !asked && matches!(error, SaveError::RestoreCut { .. }));
    repo::record_backup(c, mark, uploaded, pruned, now)?;
    if cut.is_some() {
        repo::update_config(c, mark.game_id, now, |cfg| cfg.last_error = cut)?;
    }
    Ok(())
}

/// What "back up all" covers: every library game the user has not ignored,
/// and the uninstalled saves backed up before.
fn backup_all_subjects(c: &rusqlite::Connection) -> AppResult<Vec<GameRef>> {
    auto_ignore_known(c, unix_now())?;
    let configs = repo::configs(c)?;
    let mut subjects = repo::games(c)?;
    subjects.retain(|g| !configs.get(&g.id).is_some_and(|cfg| cfg.ignored));
    let counts = repo::snapshot_counts(c)?;
    for archive in visible_archives(c)? {
        // A snapshot on Drive counts: after a reinstall there is no local backup date.
        if counts.contains_key(&archive.id) || repo::config(c, &archive.id)?.is_some_and(|cfg| cfg.last_backup_at.is_some()) {
            subjects.push(archive);
        }
    }
    Ok(subjects)
}

/// Whether nothing of the game runs, tracked by the library or not. Blocking.
fn is_closed(running: &Mutex<HashSet<String>>, game: &GameRef) -> bool {
    !lock(running).contains(&game.id) && !is_open(&game.install_dir)
}

/// `true` when a running process lives in `install_dir`. Blocking.
fn is_open(install_dir: &str) -> bool {
    use sysinfo::{ProcessRefreshKind, ProcessesToUpdate, UpdateKind};
    let Ok(mut system) = sysinfo::System::new() else {
        return false;
    };
    system.refresh_processes_specifics(
        ProcessesToUpdate::All,
        true,
        ProcessRefreshKind::nothing().with_exe(UpdateKind::OnlyIfNotSet),
    );
    system.processes().values().filter_map(|p| p.exe()).any(|exe| is_inside(exe, install_dir))
}

/// Case-insensitive, by whole path components. A drive root or an empty
/// folder contains nothing.
fn is_inside(exe: &Path, dir: &str) -> bool {
    let lower = |p: &str| PathBuf::from(p.replace('/', "\\").to_lowercase());
    let exe = exe.to_string_lossy();
    let dir = lower(dir.trim());
    dir.parent().is_some() && lower(exe.strip_prefix(r"\\?\").unwrap_or(&exe)).starts_with(&dir)
}

/// Whether `game_id` is backed up on its own: both switches are on (a rule's
/// request skips them) and the game is not ignored.
fn backs_up_itself(c: &rusqlite::Connection, game_id: &str, requested: bool) -> AppResult<bool> {
    auto_ignore_known(c, unix_now())?;
    let cfg = repo::config(c, game_id)?.unwrap_or_else(|| SaveConfig::new(game_id));
    Ok(!cfg.ignored && (requested || (cfg.auto_backup && repo::settings(c)?.auto_backup)))
}

/// Owes the game a backup when it is backed up on its own and an account is
/// connected or was until Google ended it. `true`: it is owed one now.
fn owe_if_automatic(c: &rusqlite::Connection, game_id: &str, requested: bool, now: i64) -> AppResult<bool> {
    if !repo::wants_backups(c)? || !backs_up_itself(c, game_id, requested)? {
        return Ok(false);
    }
    repo::owe_backup(c, game_id, requested, now)?;
    Ok(true)
}

/// Applies the built-in list of online games to the library.
fn auto_ignore_known(c: &rusqlite::Connection, now: i64) -> AppResult<()> {
    for game in repo::games(c)? {
        if online::is_known_online(&game.title) {
            repo::auto_ignore(c, &game.id, now)?;
        }
    }
    Ok(())
}

/// Excludes a Steam game its store page shows to be online only. A store that
/// cannot be reached decides nothing.
async fn exclude_if_online(db: &Db, store: &impl StoreCategories, game_id: &str) -> AppResult<bool> {
    let id = game_id.to_owned();
    let Some(app_id) = db.run(move |c| repo::steam_app_id(c, &id)).await? else {
        return Ok(false);
    };
    let categories = match store.categories(app_id).await {
        Ok(categories) => categories,
        Err(err) => {
            tracing::warn!(error = %err, "store categories unavailable");
            return Ok(false);
        }
    };
    if !categories.is_some_and(|c| online::is_online_only(&c)) {
        return Ok(false);
    }
    let id = game_id.to_owned();
    db.run(move |c| repo::auto_ignore(c, &id, unix_now())).await
}

/// Replaces manifest-sourced paths with `entry`'s; manual ones stay.
fn apply_manifest_entry(cfg: &mut SaveConfig, entry: &manifest::IndexedGame) {
    cfg.paths.retain(|p| p.source == PathSource::Manual);
    for template in &entry.paths {
        if !cfg.paths.iter().any(|p| p.template.eq_ignore_ascii_case(template)) {
            cfg.paths.push(SavePath { template: template.clone(), source: PathSource::Manifest });
        }
    }
    cfg.manifest_name = Some(entry.name.clone());
    cfg.last_local_hash = None;
}

/// The UI row of one game (walks its save folders: call off the runtime).
fn view(game: &GameRef, cfg: Option<&SaveConfig>, folders: &KnownFolders, snapshot_count: u32, busy: bool) -> CloudGame {
    let default = SaveConfig::new(&game.id);
    let cfg = cfg.unwrap_or(&default);
    let paths: Vec<SavePathView> = cfg
        .paths
        .iter()
        .map(|p| SavePathView {
            template: p.template.clone(),
            source: p.source,
            resolved: folders.resolve(&p.template).ok().map(|r| r.display().to_string()),
            found: archive::template_matches(folders, &p.template),
        })
        .collect();
    let collected = if cfg.paths.is_empty() { None } else { archive::collect(folders, &cfg.templates()).ok() };
    let (local_files, local_bytes) = collected.as_ref().map_or((0, 0), |c| (u32::try_from(c.files.len()).unwrap_or(u32::MAX), c.total_bytes()));
    let state = match &collected {
        _ if cfg.paths.is_empty() => SaveState::NoPaths,
        None => SaveState::NoFiles,
        // With a link nobody read there may be saves, and none of them is
        // backed up. A backed-up game whose drive is away has not lost them.
        Some(c) if c.files.is_empty() && c.links.is_empty() && (c.away.is_empty() || cfg.last_local_hash.is_none()) => SaveState::NoFiles,
        Some(_) if snapshot_count == 0 || cfg.last_local_hash.is_none() => SaveState::NeverBackedUp,
        Some(c) if c.links.is_empty() && cfg.last_fingerprint.as_deref() == Some(archive::fingerprint(c).as_str()) => SaveState::UpToDate,
        Some(_) => SaveState::Changed,
    };
    CloudGame {
        game_id: game.id.clone(),
        title: game.title.clone(),
        manifest_name: cfg.manifest_name.clone(),
        paths,
        auto_backup: cfg.auto_backup,
        state,
        local_files,
        local_bytes,
        last_backup_at: cfg.last_backup_at,
        last_error: cfg.last_error.as_ref().map(|error| error.message().to_owned()),
        last_error_code: cfg.last_error.as_ref().and_then(SaveError::code),
        last_error_safety: cfg.last_error.as_ref().and_then(SaveError::safety).map(str::to_owned),
        last_error_from: cfg.last_error.as_ref().and_then(SaveError::from).map(str::to_owned),
        snapshot_count,
        busy,
        ignored: cfg.ignored,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_process_counts_only_when_it_runs_from_inside_the_game_folder() {
        let exe = Path::new(r"D:\Games\Hades\x64\Hades.exe");
        assert!(is_inside(exe, r"d:\games\hades") && is_inside(exe, "D:/Games/Hades/"));
        assert!(!is_inside(exe, r"D:\Games\Had") && !is_inside(exe, r"D:\") && !is_inside(exe, ""));
    }

    /// A game with three save files on this PC, and a snapshot of older ones
    /// already downloaded.
    struct Scene {
        base: PathBuf,
        job: PutBack,
    }

    impl Scene {
        fn new(name: &str) -> AppResult<Self> {
            let base = crate::core::test_support::scratch(name)?;
            let saves = base.join("Roaming").join("Hades");
            let folders = KnownFolders { app_data: Some(base.join("Roaming")), ..KnownFolders::default() };
            let templates = vec!["%APPDATA%/Hades".to_owned()];
            std::fs::create_dir_all(&saves)?;
            for (file, text) in [("a.sav", "old a"), ("b.sav", "old b"), ("c.sav", "old c")] {
                std::fs::write(saves.join(file), text)?;
            }
            let archive = base.join("snapshot.tar.zst");
            let collected = archive::collect(&folders, &templates)?;
            let digest = archive::digest(&collected, &CancelToken::default())?;
            let manifest = ArchiveManifest {
                format: archive::FORMAT_VERSION,
                game_id: "g".into(),
                game_title: "Hades".into(),
                created_at: 1,
                content_hash: digest.content_hash.clone(),
                roots: collected.roots.clone(),
                files: digest.files.clone(),
            };
            let packed = archive::pack(&collected, &digest, &manifest, &archive, &CancelToken::default())?;
            // Played on since.
            for (file, text) in [("a.sav", "new a"), ("b.sav", "new b"), ("c.sav", "new c")] {
                std::fs::write(saves.join(file), text)?;
            }
            let job = PutBack {
                game: game("g", "Hades"),
                folders,
                allowed: templates,
                archive,
                expected_sha: packed.sha256,
                staging: base.join("staging"),
                safety: base.join("restore-backups").join("Hades [g]").join("1.tar.zst"),
                mark: base.join("restore-marks").join("Hades [g].json"),
                from: Some("old".into()),
            };
            Ok(Self { base, job })
        }

        fn saves(&self) -> PathBuf {
            self.base.join("Roaming").join("Hades")
        }

        /// The contents of `a`, `b`, `c` and the number of files in the folder.
        fn now(&self) -> AppResult<(Vec<String>, usize)> {
            let texts = ["a.sav", "b.sav", "c.sav"].iter().map(|f| Ok(std::fs::read_to_string(self.saves().join(f))?)).collect::<AppResult<_>>()?;
            Ok((texts, std::fs::read_dir(self.saves())?.count()))
        }

        fn clean(self) -> AppResult<()> {
            Ok(std::fs::remove_dir_all(self.base)?)
        }
    }

    fn texts(of: &str) -> (Vec<String>, usize) {
        (["a", "b", "c"].iter().map(|f| format!("{of} {f}")).collect(), 3)
    }

    #[test]
    fn a_restore_puts_every_file_back_and_saves_the_overwritten_ones_first() -> AppResult<()> {
        let scene = Scene::new("restore-ok")?;
        let asked = std::cell::Cell::new(0);
        let restored = put_back(&scene.job, &|| {
            asked.set(asked.get() + 1);
            // The slow part is over, and not one save has changed yet.
            scene.now().is_ok_and(|(now, _)| now == texts("new").0) && scene.job.safety.is_file()
        })?;
        assert_eq!((restored.files, asked.get()), (3, 1), "asked once, at the last moment");
        assert_eq!(scene.now()?, texts("old"));
        let safety = restored.safety.ok_or_else(|| AppError::NotFound("safety".into()))?;
        let kept = archive::unpack(&safety, &scene.base.join("check"))?;
        assert_eq!(kept.files.len(), 3);
        assert_eq!(std::fs::read_to_string(scene.base.join("check").join("0").join("a.sav"))?, "new a");
        scene.clean()
    }

    /// The power may fail from the first file that changes until the last.
    #[test]
    fn a_restore_is_noted_as_long_as_its_files_change_places() -> AppResult<()> {
        let scene = Scene::new("restore-noted")?;
        let noted = || cut_off::left_behind(&scene.base.join("restore-marks"));
        let last_moment = || {
            noted().is_ok_and(|found| {
                found.first().is_some_and(|(_, r)| r.game_id == "g" && r.safety.as_ref() == Some(&scene.job.safety) && r.from == scene.job.from)
            })
        };
        assert!(put_back(&scene.job, &|| !last_moment()).is_err(), "refused, so the note was there");
        assert_eq!(noted()?, [], "nothing changed, nothing to tell");
        put_back(&scene.job, &last_moment)?;
        assert_eq!(noted()?, [], "it ended well");
        scene.clean()
    }

    /// The download takes minutes; only its start used to be checked.
    #[test]
    fn a_game_started_during_the_download_keeps_its_saves() -> AppResult<()> {
        let scene = Scene::new("restore-running")?;
        let running = Mutex::new(HashSet::new());
        assert!(is_closed(&running, &scene.job.game), "closed when the restore began");
        lock(&running).insert("g".to_owned());
        let refused = put_back(&scene.job, &|| is_closed(&running, &scene.job.game));
        let Err(AppError::RestoreFailed(text)) = refused else { return Err(AppError::Conflict(format!("{refused:?}"))) };
        assert!(text.contains("oyun açıldı") && text.contains("Kayıt dosyaların değişmedi."), "{text}");
        assert!(text.contains(&scene.job.safety.display().to_string()), "names the safety backup: {text}");
        assert_eq!(scene.now()?, texts("new"), "untouched, and no temporary file is left");
        scene.clean()
    }

    #[test]
    fn a_locked_save_stops_the_whole_restore_and_names_the_safety_backup() -> AppResult<()> {
        use std::os::windows::fs::OpenOptionsExt;
        let scene = Scene::new("restore-locked")?;
        // Readable (so it can be saved first) but not replaceable.
        let held = std::fs::OpenOptions::new().read(true).share_mode(0x1).open(scene.saves().join("b.sav"))?;
        let failed = put_back(&scene.job, &|| true);
        drop(held);
        let Err(AppError::RestoreFailed(text)) = failed else { return Err(AppError::Conflict(format!("{failed:?}"))) };
        assert!(text.contains(&scene.job.safety.display().to_string()) && text.contains("değişmedi"), "{text}");
        assert_eq!(scene.now()?, texts("new"), "not a mix of two saves");
        assert!(scene.job.safety.is_file());
        scene.clean()
    }

    #[test]
    fn a_damaged_download_touches_nothing_at_all() -> AppResult<()> {
        let mut scene = Scene::new("restore-damaged")?;
        scene.job.expected_sha = "0".repeat(64);
        assert!(matches!(put_back(&scene.job, &|| true), Err(AppError::Integrity(_))));
        assert_eq!(scene.now()?, texts("new"));
        assert!(!scene.job.safety.exists(), "no safety backup for nothing");
        scene.clean()
    }

    #[test]
    fn a_stopped_restore_says_which_files_it_could_not_put_back() {
        let stuck = [PathBuf::from(r"C:\S\a.sav"), PathBuf::from(r"C:\S\b.sav")];
        let AppError::RestoreFailed(text) = stopped(&AppError::Conflict("Dosya kullanımda.".into()), &stuck, Some(Path::new(r"C:\B\1.tar.zst"))) else {
            return;
        };
        assert_eq!(
            text,
            r"Dosya kullanımda. 2 dosya eski hâline döndürülemedi: C:\S\a.sav ve diğerleri. Üzerine yazılacak dosyaların yedeği: C:\B\1.tar.zst"
        );
    }

    fn game(id: &str, title: &str) -> GameRef {
        GameRef { id: id.into(), title: title.into(), install_dir: String::new() }
    }

    fn snap(id: &str, game_id: &str, title: &str, at: i64) -> Snapshot {
        Snapshot {
            id: id.into(),
            game_id: game_id.into(),
            game_title: title.into(),
            file_name: String::new(),
            created_at: at,
            size_bytes: 7,
            file_count: 1,
            sha256: String::new(),
            content_hash: String::new(),
        }
    }

    fn database_with_game(id: &str, title: &str) -> AppResult<Db> {
        let db = Db::open_in_memory()?;
        db.run_blocking(|c| {
            c.execute(
                "INSERT INTO games (id, title, exe_path, install_dir, added_at, updated_at)
                 VALUES (?1, ?2, 'C:\\G\\g.exe', 'C:\\G', 0, 0)",
                [id, title],
            )?;
            Ok(())
        })?;
        Ok(db)
    }

    fn ids(games: &[GameRef]) -> Vec<&str> {
        games.iter().map(|g| g.id.as_str()).collect()
    }

    struct FakeStore(Option<Vec<u64>>);

    impl StoreCategories for FakeStore {
        async fn categories(&self, _: u32) -> AppResult<Option<Vec<u64>>> {
            Ok(self.0.clone())
        }
    }

    fn ignored(db: &Db, id: &str) -> AppResult<bool> {
        db.run_blocking(|c| Ok(repo::config(c, id)?.is_some_and(|cfg| cfg.ignored)))
    }

    #[test]
    fn known_online_games_are_excluded_once_and_the_user_has_the_last_word() -> AppResult<()> {
        let db = database_with_game("g", "League of Legends")?;
        db.run_blocking(|c| auto_ignore_known(c, 1))?;
        assert!(ignored(&db, "g")?);
        db.run_blocking(|c| repo::set_ignored(c, "g", false, 2))?;
        db.run_blocking(|c| auto_ignore_known(c, 3))?;
        assert!(!ignored(&db, "g")?, "re-enabled by hand stays enabled");
        Ok(())
    }

    #[test]
    fn a_game_with_save_paths_is_never_excluded() -> AppResult<()> {
        let db = database_with_game("g", "Rocket League")?;
        db.run_blocking(|c| {
            let mut cfg = SaveConfig::new("g");
            cfg.paths.push(SavePath { template: "%APPDATA%/RL".into(), source: PathSource::Manual });
            repo::save_config(c, &cfg, 1)?;
            auto_ignore_known(c, 2)
        })?;
        assert!(!ignored(&db, "g")?);
        Ok(())
    }

    #[tokio::test]
    async fn steam_categories_exclude_only_online_only_apps() -> AppResult<()> {
        let db = database_with_game("g", "Some Arena")?;
        let online = FakeStore(Some(vec![1, 36]));
        assert!(!exclude_if_online(&db, &online, "g").await?, "no app id, nothing to ask");
        db.run_blocking(|c| Ok(c.execute("UPDATE games SET steam_app_id = 42", [])?))?;
        assert!(!exclude_if_online(&db, &FakeStore(Some(vec![2, 1])), "g").await?);
        assert!(!exclude_if_online(&db, &FakeStore(None), "g").await?);
        assert!(exclude_if_online(&db, &online, "g").await?);
        assert!(ignored(&db, "g")?);
        Ok(())
    }

    /// The app closes while the game runs: no exit is ever seen, and only
    /// what was written down as the game started is left.
    #[test]
    fn a_game_is_owed_its_backup_from_the_moment_it_starts() -> AppResult<()> {
        let db = database_with_game("g", "Hades")?;
        db.run_blocking(|c| {
            assert!(!owe_if_automatic(c, "g", false, 10)?, "no account, nowhere to back up to");
            repo::set_setting(c, repo::KEY_ACCOUNT_EMAIL, "a@b.c")?;
            assert!(owe_if_automatic(c, "g", false, 10)?);
            assert_eq!(repo::owed_backups(c)?, [("g".to_owned(), false)]);

            // Settled by the backup of an exit that was seen; then switched off.
            repo::settle_backup(c, "g", 20)?;
            repo::update_config(c, "g", 20, |cfg| cfg.auto_backup = false)?;
            assert!(!owe_if_automatic(c, "g", false, 30)?);
            assert_eq!(repo::owed_backups(c)?, []);
            assert!(owe_if_automatic(c, "g", true, 30)?, "a rule asks past the switches");
            assert_eq!(repo::owed_backups(c)?, [("g".to_owned(), true)]);
            Ok(())
        })
    }

    fn add_game(c: &rusqlite::Connection, id: &str) -> AppResult<()> {
        c.execute(
            "INSERT INTO games (id, title, exe_path, install_dir, added_at, updated_at) VALUES (?1, ?1, 'C:\\X\\x.exe', 'C:\\X', 0, 0)",
            [id],
        )?;
        Ok(())
    }

    /// They used to be neither backed up nor noted.
    #[test]
    fn games_closed_after_google_ended_the_connection_are_backed_up_once_it_is_back() -> AppResult<()> {
        let db = database_with_game("a", "Hades")?;
        db.run_blocking(|c| {
            add_game(c, "b")?;
            repo::connect_account(c, "a@b.c", 1)?;
            repo::lose_connection(c)?;
            assert_eq!(repo::setting(c, repo::KEY_ACCOUNT_EMAIL)?, None);
            assert!(owe_if_automatic(c, "a", false, 10)? && owe_if_automatic(c, "b", false, 20)?);
            repo::lose_connection(c)?;
            assert!(repo::wants_backups(c)?, "told twice, lost once");

            repo::connect_account(c, "a@b.c", 30)?;
            assert_eq!(repo::owed_backups(c)?, [("a".to_owned(), false), ("b".to_owned(), false)], "what `catch_up` takes after the connect");
            assert_eq!(repo::setting(c, repo::KEY_CONNECTION_LOST)?, None);
            Ok(())
        })
    }

    #[test]
    fn nothing_is_noted_after_the_user_disconnected() -> AppResult<()> {
        let db = database_with_game("a", "Hades")?;
        db.run_blocking(|c| {
            repo::connect_account(c, "a@b.c", 1)?;
            repo::clear_remote_state(c)?;
            // An upload that was still at work learns only now that its token is gone.
            repo::lose_connection(c)?;
            assert!(!owe_if_automatic(c, "a", false, 10)? && !owe_if_automatic(c, "a", true, 10)?);

            // Lost first, then taken away by the user.
            repo::connect_account(c, "a@b.c", 20)?;
            repo::lose_connection(c)?;
            repo::clear_remote_state(c)?;
            assert!(!owe_if_automatic(c, "a", false, 30)?);
            repo::connect_account(c, "a@b.c", 40)?;
            assert_eq!(repo::owed_backups(c)?, []);
            Ok(())
        })
    }

    /// The mix of old and new saves would go up as the newest version, the one
    /// the notice asks the user to restore.
    #[test]
    fn a_game_whose_restore_was_cut_off_is_not_caught_up_on() -> AppResult<()> {
        let db = database_with_game("g", "Hades")?;
        db.run_blocking(|c| {
            repo::owe_backup(c, "g", false, 10)?;
            let restore = CutOff { game_id: "g".into(), title: "Hades".into(), safety: Some(PathBuf::from(r"C:\safe.tar.zst")), from: Some("old".into()) };
            note_cut_off(c, &restore, 15, 20)?;
            assert_eq!(repo::owed_backups(c)?, []);
            // Played since, and the note still waits at the next start.
            repo::owe_backup(c, "g", false, 30)?;
            note_cut_off(c, &restore, 15, 40)?;
            assert_eq!(repo::owed_backups(c)?.len(), 1);
            let cut = Some(SaveError::RestoreCut { safety: Some(r"C:\safe.tar.zst".into()), from: Some("old".into()) });
            assert_eq!(repo::config(c, "g")?.and_then(|cfg| cfg.last_error), cut);
            // A backup that fails does not unmix the saves; one that goes through is the user's answer.
            repo::set_backup_error(c, "g", "Ağ yok", 50)?;
            assert_eq!(repo::config(c, "g")?.and_then(|cfg| cfg.last_error), cut);
            repo::record_unchanged(c, "g", "f", 60)?;
            repo::set_backup_error(c, "g", "Ağ yok", 70)?;
            assert_eq!(repo::config(c, "g")?.and_then(|cfg| cfg.last_error), Some(SaveError::Text("Ağ yok".into())));
            Ok(())
        })
    }

    #[test]
    fn only_a_backup_the_user_asked_for_ends_the_warning_of_a_cut_off_restore() -> AppResult<()> {
        let db = database_with_game("g", "Hades")?;
        db.run_blocking(|c| {
            assert!(!is_cut_off(c, "g")?);
            let restore = CutOff { game_id: "g".into(), title: "Hades".into(), safety: None, from: None };
            note_cut_off(c, &restore, 15, 20)?;
            let mark = BackupMark { game_id: "g", folder_id: "f", local_hash: "h", fingerprint: "p", at: 30 };
            record_upload(c, &mark, &snap("s1", "g", "Hades", 30), &[], false, 30)?;
            assert!(is_cut_off(c, "g")?, "backed up by itself after the game closed");
            assert_eq!(repo::config(c, "g")?.and_then(|cfg| cfg.last_backup_at), Some(30));
            record_upload(c, &mark, &snap("s2", "g", "Hades", 40), &[], true, 40)?;
            assert!(!is_cut_off(c, "g")?);
            // Any other failure ends with the next upload, whoever asked.
            repo::set_backup_error(c, "g", "Ağ yok", 50)?;
            record_upload(c, &mark, &snap("s3", "g", "Hades", 60), &[], false, 60)?;
            assert_eq!(repo::config(c, "g")?.and_then(|cfg| cfg.last_error), None);
            Ok(())
        })
    }

    #[test]
    fn back_up_all_skips_ignored_games() -> AppResult<()> {
        let db = database_with_game("g", "Hades")?;
        db.run_blocking(|c| {
            assert_eq!(ids(&backup_all_subjects(c)?), ["g"]);
            let stale = SaveConfig::new("g");
            repo::save_config(c, &stale, 1)?;
            repo::set_ignored(c, "g", true, 2)?;
            // A backup that loaded the config before the user ignored the game.
            repo::save_config(c, &stale, 3)?;
            assert!(backup_all_subjects(c)?.is_empty());
            assert!(repo::config(c, "g")?.is_some_and(|cfg| cfg.ignored));
            Ok(())
        })
    }

    #[test]
    fn uninstalled_saves_use_the_same_config_and_snapshot_records() -> AppResult<()> {
        let db = database_with_game("g", "Hades")?;
        let id = discovery::standalone_id("Kingdom Come: Deliverance II");
        db.run_blocking(|c| {
            let paths = manifest_paths(&["%USERPROFILE%/Saved Games/kingdomcome2/saves".to_owned()]);
            repo::upsert_standalone(c, &id, "Kingdom Come: Deliverance II", &paths, 1)?;
            assert_eq!(repo::game(c, &id)?.install_dir, "");
            assert!(matches!(repo::library_game(c, &id), Err(AppError::NotFound(_))));

            let cfg = repo::config(c, &id)?.ok_or_else(|| AppError::NotFound("cfg".into()))?;
            assert_eq!(cfg.paths, paths);
            assert!(backup_all_subjects(c)?.iter().all(|s| s.id != id), "never backed up yet");

            // A verified upload is recorded without any row in `games`.
            let snapshot = snap("drive1", &id, "Kingdom Come: Deliverance II", 9);
            let mark = BackupMark { game_id: &id, folder_id: "f", local_hash: "h", fingerprint: "p", at: 9 };
            repo::record_backup(c, &mark, &snapshot, &[], 9)?;
            assert_eq!(repo::config(c, &id)?.and_then(|cfg| cfg.last_backup_at), Some(9));
            assert_eq!(repo::snapshot_counts(c)?.get(&id), Some(&1));
            assert_eq!(ids(&backup_all_subjects(c)?), ["g", id.as_str()]);

            // A rescan that no longer sees the files keeps what has a backup.
            repo::prune_standalones(c, &[])?;
            assert_eq!(ids(&repo::standalones(c)?), [id.as_str()]);
            // A rescan with no locations (from a Drive folder) keeps the known ones.
            repo::upsert_standalone(c, &id, "Kingdom Come: Deliverance II", &[], 10)?;
            assert_eq!(repo::config(c, &id)?.map(|cfg| cfg.paths), Some(paths.clone()));
            Ok(())
        })
    }

    #[test]
    fn an_archive_steps_aside_once_its_game_is_in_the_library() -> AppResult<()> {
        let db = database_with_game("g", "Hades")?;
        db.run_blocking(|c| {
            repo::upsert_standalone(c, &discovery::standalone_id("Hades"), "Hades", &[], 1)?;
            repo::upsert_standalone(c, &discovery::standalone_id("Celeste"), "Celeste", &[], 1)?;
            let shown: Vec<String> = visible_archives(c)?.into_iter().map(|a| a.title).collect();
            assert_eq!(shown, ["Celeste"]);
            Ok(())
        })
    }

    #[test]
    fn a_snapshot_only_restores_into_its_own_game_or_adopts_an_orphan() -> AppResult<()> {
        let db = database_with_game("g", "Hades")?;
        let (a, b) = (discovery::standalone_id("A"), discovery::standalone_id("B"));
        db.run_blocking(|c| {
            assert!(check_restore_owner(c, &a, &a).is_ok());
            assert!(check_restore_owner(c, &a, "g").is_ok(), "a reinstalled game adopts its archive");
            assert!(check_restore_owner(c, "gone", "g").is_ok());
            assert!(matches!(check_restore_owner(c, &b, &a), Err(AppError::Conflict(_))));
            assert!(matches!(check_restore_owner(c, "g", &a), Err(AppError::Conflict(_))));
            Ok(())
        })
    }

    #[test]
    fn manifest_detection_replaces_only_manifest_paths() {
        let mut cfg = SaveConfig::new("g");
        cfg.paths = vec![
            SavePath { template: "%APPDATA%/Old".into(), source: PathSource::Manifest },
            SavePath { template: "D:/Mine".into(), source: PathSource::Manual },
        ];
        cfg.last_local_hash = Some("h".into());
        let entry = manifest::IndexedGame { steam_id: None, name: "Game".into(), paths: vec!["%APPDATA%/New".into(), "D:/mine".into()] };
        apply_manifest_entry(&mut cfg, &entry);
        let templates: Vec<&str> = cfg.paths.iter().map(|p| p.template.as_str()).collect();
        assert_eq!(templates, vec!["D:/Mine", "%APPDATA%/New"]);
        assert_eq!(cfg.manifest_name.as_deref(), Some("Game"));
        assert_eq!(cfg.last_local_hash, None, "new locations force the next upload");
    }

    #[test]
    fn view_reports_states_from_the_disk() -> AppResult<()> {
        let dir = std::env::temp_dir().join(format!("vanta-view-test-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(dir.join("Roaming").join("G"))?;
        std::fs::write(dir.join("Roaming").join("G").join("a.sav"), b"x")?;
        let folders = KnownFolders { app_data: Some(dir.join("Roaming")), ..KnownFolders::default() };
        let g = game("g", "G");
        assert_eq!(view(&g, None, &folders, 0, false).state, SaveState::NoPaths);

        let mut cfg = SaveConfig::new("g");
        cfg.paths = vec![
            SavePath { template: "%APPDATA%/G".into(), source: PathSource::Manifest },
            SavePath { template: "%APPDATA%/Missing".into(), source: PathSource::Manifest },
        ];
        let row = view(&g, Some(&cfg), &folders, 0, false);
        assert_eq!((row.state, row.local_files), (SaveState::NeverBackedUp, 1));
        assert_eq!(row.paths.iter().map(|p| p.found).collect::<Vec<_>>(), vec![true, false]);

        let collected = archive::collect(&folders, &cfg.templates())?;
        cfg.last_local_hash = Some("h".into());
        cfg.last_fingerprint = Some(archive::fingerprint(&collected));
        assert_eq!(view(&g, Some(&cfg), &folders, 1, false).state, SaveState::UpToDate);
        assert_eq!(view(&g, Some(&cfg), &folders, 0, false).state, SaveState::NeverBackedUp, "no version of it is left on Drive");
        let link = dir.join("Roaming").join("G").join("Linked");
        crate::core::test_support::junction(&link, &dir.join("Roaming"))?;
        assert_eq!(view(&g, Some(&cfg), &folders, 1, false).state, SaveState::Changed, "what is behind a link is in no backup");
        std::fs::remove_dir(&link)?;
        std::fs::write(dir.join("Roaming").join("G").join("b.sav"), b"y")?;
        assert_eq!(view(&g, Some(&cfg), &folders, 1, false).state, SaveState::Changed);
        std::fs::remove_dir_all(&dir)?;
        Ok(())
    }

    /// A store game that is not installed any more is in no list, but used to
    /// keep its backups from the copy the user has now.
    #[test]
    fn a_game_set_aside_does_not_hold_on_to_its_backups() -> AppResult<()> {
        let db = database_with_game("old", "Hades")?;
        db.run_blocking(|c| {
            c.execute(
                "INSERT INTO games (id, title, exe_path, install_dir, added_at, updated_at) VALUES ('g', 'Hades GOTY', 'C:\\H\\h.exe', 'C:\\H', 0, 0)",
                [],
            )?;
            assert!(matches!(check_restore_owner(c, "old", "g"), Err(AppError::Conflict(_))), "both are in the library");
            c.execute("UPDATE games SET gone_at = 5 WHERE id = 'old'", [])?;
            check_restore_owner(c, "old", "g")
        })
    }
}
