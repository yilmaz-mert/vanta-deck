//! Cloud save behaviour behind the IPC commands. Every command is a
//! one-line call into [`CloudSave`]. Owns the per-game job lock, progress
//! events and the `GameExited` subscription; keeps SQLite, the file system
//! and Credential Manager off the async workers.

use std::collections::{HashMap, HashSet};
use std::net::Ipv4Addr;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use tauri::{AppHandle, Emitter};
use tokio::net::TcpListener;
use tokio::sync::Notify;
use tokio::sync::broadcast::error::RecvError;

use super::archive::{self, ArchiveManifest};
use super::discovery::{self, is_standalone};
use super::drive::{self, Drive, DriveRemote};
use super::manifest::{self, ManifestStore};
use super::model::{
    BackupAllReport, BackupResult, CloudGame, CloudGameDetail, CloudSettings, CloudStatus, GameRef, ManifestRefresh, ManifestStatus,
    PathSource, RemoteScanReport, RestoreReport, SaveConfig, SavePath, SavePathView, SaveState, Snapshot, SyncPhase,
    SyncProgress, UnmatchedBackup,
};
use super::oauth::{self, ClientCredentials, GoogleAuth, Pkce};
use super::online::{self, SteamStore, StoreCategories};
use super::paths::KnownFolders;
use super::repo::{self, SnapshotRow};
use super::sync::{self, PreparedUpload};
use crate::core::clock::unix_now;
use crate::core::db::Db;
use crate::core::error::{AppError, AppResult};
use crate::core::event_bus::{DomainEvent, EventBus};

/// Progress of one game's backup/restore. Payload: [`SyncProgress`].
pub const CLOUD_SYNC_EVENT: &str = "vanta://cloud-sync";
/// Connection, settings or snapshot list changed. Payload: none.
pub const CLOUD_CHANGED_EVENT: &str = "vanta://cloud-changed";
const CONSENT_TIMEOUT: Duration = Duration::from_secs(5 * 60);
/// Compressed snapshots are never larger than the saves plus framing.
const MAX_DOWNLOAD_BYTES: u64 = archive::MAX_TOTAL_BYTES + 256 * 1024 * 1024;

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

/// Releases the per-game lock when the job ends, however it ends.
struct JobGuard {
    jobs: Arc<Mutex<HashSet<String>>>,
    id: String,
}

impl Drop for JobGuard {
    fn drop(&mut self) {
        lock(&self.jobs).remove(&self.id);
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
    /// Games with a backup or restore in flight (per-game lock).
    jobs: Arc<Mutex<HashSet<String>>>,
    /// Games running right now, from `GameLaunched` / `GameExited`.
    running: Arc<Mutex<HashSet<String>>>,
    /// Cancels the consent flow that is waiting, if any.
    consent: Arc<Mutex<Option<Arc<Notify>>>>,
}

pub struct Dirs {
    pub cache: PathBuf,
    pub tmp: PathBuf,
    pub backups: PathBuf,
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
            jobs: Arc::new(Mutex::new(HashSet::new())),
            running: Arc::new(Mutex::new(HashSet::new())),
            consent: Arc::new(Mutex::new(None)),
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
        self.emit(
            CLOUD_SYNC_EVENT,
            SyncProgress { game_id: game.id.clone(), title: game.title.clone(), phase, progress, message },
        );
    }

    fn begin_job(&self, game_id: &str) -> AppResult<JobGuard> {
        let mut jobs = lock(&self.jobs);
        if !jobs.insert(game_id.to_owned()) {
            return Err(AppError::Conflict("Bu oyun için bir yedekleme ya da geri yükleme zaten sürüyor".into()));
        }
        Ok(JobGuard { jobs: self.jobs.clone(), id: game_id.to_owned() })
    }

    fn active_jobs(&self) -> Vec<String> {
        let mut jobs: Vec<String> = lock(&self.jobs).iter().cloned().collect();
        jobs.sort();
        jobs
    }

    async fn game(&self, id: &str) -> AppResult<GameRef> {
        let id = id.to_owned();
        self.db.run(move |c| repo::game(c, &id)).await
    }

    async fn config(&self, game_id: &str) -> AppResult<SaveConfig> {
        let id = game_id.to_owned();
        Ok(self.db.run(move |c| repo::config(c, &id)).await?.unwrap_or_else(|| SaveConfig::new(game_id)))
    }

    async fn save_config(&self, cfg: SaveConfig) -> AppResult<()> {
        self.db.run(move |c| repo::save_config(c, &cfg, unix_now())).await
    }

    // ── Startup ──────────────────────────────────────────────────────────

    /// Clears temp leftovers, loads the manifest cache, and refreshes it in
    /// the background when connected and stale.
    pub fn start_background(&self) {
        let service = self.clone();
        tauri::async_runtime::spawn(async move {
            let tmp = service.tmp_dir.clone();
            let store = service.manifest.clone();
            let loaded = blocking(move || {
                if tmp.exists() {
                    let _ = std::fs::remove_dir_all(&tmp);
                }
                std::fs::create_dir_all(&tmp)?;
                store.load_cached()
            })
            .await;
            if let Err(err) = loaded {
                tracing::warn!(error = %err, "cloud save startup failed");
            }
            let connected = service.is_connected().await.unwrap_or(false);
            let checked = service.manifest.checked_at().await.ok().flatten();
            let stale = checked.is_none_or(|at| unix_now() - at > manifest::STALE_AFTER_SECS);
            if connected && stale && let Err(err) = service.manifest.refresh(unix_now()).await {
                tracing::warn!(error = %err, "background manifest refresh failed");
            }
        });
    }

    /// Follows game launches/exits; schedules a backup after each exit.
    pub fn spawn_exit_listener(&self) {
        let service = self.clone();
        let mut rx = self.bus.subscribe();
        tauri::async_runtime::spawn(async move {
            loop {
                match rx.recv().await {
                    Ok(DomainEvent::GameLaunched { game_id, .. }) => {
                        lock(&service.running).insert(game_id);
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

    async fn auto_backup(&self, game_id: &str, requested: bool) -> AppResult<()> {
        let settings = self.db.run(|c| repo::settings(c)).await?;
        if (!requested && !settings.auto_backup) || !self.is_connected().await? {
            return Ok(());
        }
        let game = self.game(game_id).await?;
        self.db.run(|c| auto_ignore_known(c, unix_now())).await?;
        let cfg = self.config(game_id).await?;
        if (!requested && !cfg.auto_backup) || cfg.ignored {
            return Ok(());
        }
        self.progress(&game, SyncPhase::Queued, None, None);
        // Let the game finish writing (and cloud launchers settle).
        tokio::time::sleep(Duration::from_secs(u64::from(settings.backup_delay_secs))).await;
        if lock(&self.running).contains(game_id) {
            // Relaunched during the delay: its next exit backs up.
            self.progress(&game, SyncPhase::Unchanged, None, Some("Oyun yeniden başlatıldı".into()));
            return Ok(());
        }
        if lock(&self.jobs).contains(game_id) {
            // A manual backup (which covers this exit) or a restore is running;
            // settle the queued state instead of leaving it hanging.
            self.progress(&game, SyncPhase::Unchanged, None, Some("Bu oyun için başka bir işlem sürüyordu".into()));
            return Ok(());
        }
        self.run_backup(&game, false).await.map(|_| ())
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
        let (settings, email, last_sync) = self
            .db
            .run(|c| {
                Ok((
                    repo::settings(c)?,
                    repo::setting(c, repo::KEY_ACCOUNT_EMAIL)?,
                    repo::setting(c, repo::KEY_LAST_SYNC)?.and_then(|v| v.parse().ok()),
                ))
            })
            .await?;
        let client_configured = blocking(|| Ok(ClientCredentials::load()?.is_some())).await?;
        let index = self.manifest.current();
        let manifest_checked = self.manifest.checked_at().await?;
        Ok(CloudStatus {
            connected: email.is_some(),
            connecting: lock(&self.consent).is_some(),
            client_configured,
            account_email: email,
            last_sync_at: last_sync,
            active_jobs: self.active_jobs(),
            settings,
            manifest: ManifestStatus {
                available: index.is_some(),
                fetched_at: manifest_checked,
                games: index.map_or(0, |i| u32::try_from(i.len()).unwrap_or(u32::MAX)),
            },
        })
    }

    pub async fn update_settings(&self, settings: CloudSettings) -> AppResult<CloudStatus> {
        self.db.run(move |c| repo::save_settings(c, &settings)).await?;
        self.changed();
        self.status().await
    }

    pub async fn refresh_manifest(&self) -> AppResult<ManifestRefresh> {
        let refreshed = self.manifest.refresh(unix_now()).await?;
        self.changed();
        Ok(ManifestRefresh { not_modified: refreshed.not_modified, status: self.status().await? })
    }

    pub async fn search_manifest(&self, query: String) -> AppResult<Vec<String>> {
        let index = self.manifest.ensure(unix_now()).await?;
        Ok(index.search(&query, 20))
    }

    // ── Connecting ───────────────────────────────────────────────────────

    /// Runs the browser consent flow. Empty id/secret reuse the stored client.
    pub async fn connect(&self, client_id: String, client_secret: String) -> AppResult<CloudStatus> {
        let client = if client_id.trim().is_empty() && client_secret.trim().is_empty() {
            blocking(ClientCredentials::load)
                .await?
                .ok_or_else(|| AppError::InvalidInput("Client ID ve Client Secret gerekli".into()))?
        } else {
            ClientCredentials::parse(&client_id, &client_secret)?
        };
        let cancel = Arc::new(Notify::new());
        {
            let mut slot = lock(&self.consent);
            if slot.is_some() {
                return Err(AppError::Conflict("Google onayı zaten bekleniyor".into()));
            }
            *slot = Some(cancel.clone());
        }
        self.changed();
        let result = self.consent_flow(client, &cancel).await;
        *lock(&self.consent) = None;
        self.changed();
        result?;
        self.status().await
    }

    pub fn cancel_connect(&self) {
        if let Some(cancel) = lock(&self.consent).as_ref() {
            cancel.notify_one();
        }
    }

    async fn consent_flow(&self, client: ClientCredentials, cancel: &Notify) -> AppResult<()> {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await?;
        let redirect_uri = format!("http://127.0.0.1:{}", listener.local_addr()?.port());
        let pkce = Pkce::new()?;
        let state = oauth::random_token(32)?;
        let url = oauth::authorization_url(&client.id, &redirect_uri, &pkce.challenge, &state)?;
        open_consent_page(&url)?;
        let code = oauth::wait_for_code(listener, &state, cancel, CONSENT_TIMEOUT).await?;
        let grant = self.auth.exchange(&client, &code, &pkce.verifier, &redirect_uri).await?;
        if !grant.scopes.iter().any(|s| s == oauth::SCOPE_DRIVE_FILE) {
            return Err(AppError::InvalidInput(
                "Google Drive izni verilmedi: onay ekranında Drive erişimi kutusunu işaretleyip yeniden dene".into(),
            ));
        }
        let email = self.auth.email(grant.access_token()).await?;
        self.auth.store(client, grant).await?;
        let account = email.clone();
        self.db
            .run(move |c| {
                // Another account's folder ids and snapshots mean nothing here.
                if repo::setting(c, repo::KEY_ACCOUNT_EMAIL)?.is_some_and(|prev| prev != account) {
                    repo::clear_remote_state(c)?;
                }
                repo::set_setting(c, repo::KEY_ACCOUNT_EMAIL, &account)?;
                repo::set_setting(c, repo::KEY_CONNECTED_AT, &unix_now().to_string())
            })
            .await?;
        tracing::info!("Google Drive connected");
        match self.ensure_root().await {
            Ok(_) => {}
            Err(err) => tracing::warn!(error = %err, "could not prepare the Drive folder yet"),
        }
        Ok(())
    }

    pub async fn disconnect(&self, forget_client: bool) -> AppResult<CloudStatus> {
        self.auth.disconnect(forget_client).await?;
        self.db.run(repo::clear_remote_state).await?;
        tracing::info!(forget_client, "Google Drive disconnected");
        self.changed();
        self.status().await
    }

    /// Lost authorisation (revoked / expired grant): the account is no longer connected.
    async fn note_failure(&self, err: &AppError) {
        if matches!(err, AppError::AuthRequired) {
            if let Err(clear) = self.db.run(repo::clear_remote_state).await {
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
        let jobs: HashSet<String> = lock(&self.jobs).clone();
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
        let busy = lock(&self.jobs).contains(game_id);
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
        let mut cfg = self.config(&game_id).await?;
        apply_manifest_entry(&mut cfg, &entry);
        self.save_config(cfg).await?;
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
                apply_manifest_entry(&mut cfg, entry);
                self.save_config(cfg.clone()).await?;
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
        let mut cfg = self.config(&game_id).await?;
        if !cfg.paths.iter().any(|p| p.template.eq_ignore_ascii_case(&template)) {
            cfg.paths.push(SavePath { template, source: PathSource::Manual });
        }
        self.save_config(cfg).await?;
        let id = game_id.clone();
        self.db.run(move |c| repo::mark_ignore_decided(c, &id)).await?;
        self.changed();
        self.game_view(&game_id).await
    }

    pub async fn remove_path(&self, game_id: String, template: String) -> AppResult<CloudGame> {
        let mut cfg = self.config(&game_id).await?;
        cfg.paths.retain(|p| p.template != template);
        if cfg.paths.iter().all(|p| p.source == PathSource::Manual) {
            cfg.manifest_name = None;
        }
        // Different locations, different content: the next backup must upload.
        cfg.last_local_hash = None;
        self.save_config(cfg).await?;
        let id = game_id.clone();
        self.db.run(move |c| repo::mark_ignore_decided(c, &id)).await?;
        self.changed();
        self.game_view(&game_id).await
    }

    pub async fn set_game_auto(&self, game_id: String, enabled: bool) -> AppResult<CloudGame> {
        self.game(&game_id).await?;
        let mut cfg = self.config(&game_id).await?;
        cfg.auto_backup = enabled;
        self.save_config(cfg).await?;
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
        let jobs: HashSet<String> = lock(&self.jobs).clone();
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

    /// Manual "back up now". `force` uploads even if nothing changed.
    pub async fn backup(&self, game_id: String, force: bool) -> AppResult<BackupResult> {
        let game = self.game(&game_id).await?;
        self.require_connected().await?;
        self.run_backup(&game, force).await?.ok_or_else(|| {
            AppError::NotFound("Yedeklenecek kayıt dosyası (kayıt konumu ekle ya da manifestten bul)".into())
        })
    }

    pub async fn backup_all(&self) -> AppResult<BackupAllReport> {
        self.require_connected().await?;
        let subjects = self.db.run(|c| backup_all_subjects(c)).await?;
        let mut report = BackupAllReport::default();
        for game in subjects {
            match self.run_backup(&game, false).await {
                Ok(Some(r)) if r.uploaded => report.uploaded += 1,
                Ok(Some(_)) => report.unchanged += 1,
                Ok(None) | Err(AppError::Conflict(_)) => report.skipped += 1,
                Err(err @ AppError::AuthRequired) => return Err(err),
                Err(_) => report.failed += 1,
            }
        }
        Ok(report)
    }

    /// One game's backup under its lock, with progress/bus events and the
    /// error recorded. `None` = nothing to back up (no location / no files).
    async fn run_backup(&self, game: &GameRef, force: bool) -> AppResult<Option<BackupResult>> {
        let _job = self.begin_job(&game.id)?;
        self.changed();
        let result = self.backup_locked(game, force).await;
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
            Err(err) => {
                let message = err.to_string();
                tracing::warn!(error = %message, game_id = %game.id, "backup failed");
                let (id, stored) = (game.id.clone(), message.clone());
                if let Err(db_err) = self.db.run(move |c| repo::set_error(c, &id, Some(&stored), unix_now())).await {
                    tracing::warn!(error = %db_err, "could not record the backup error");
                }
                self.progress(game, SyncPhase::Failed, None, Some(message.clone()));
                self.bus.publish(DomainEvent::SaveSyncFailed { game_id: game.id.clone(), reason: message });
                self.note_failure(err).await;
            }
        }
        drop(_job);
        self.changed();
        result
    }

    async fn backup_locked(&self, game: &GameRef, force: bool) -> AppResult<Option<BackupResult>> {
        self.require_connected().await?;
        self.progress(game, SyncPhase::Scanning, None, None);
        let mut cfg = self.config_or_detect(game).await?;
        if cfg.paths.is_empty() {
            return Ok(None);
        }
        let templates = cfg.templates();
        let folders = folders_for(game);
        let Some((collected, digest)) = blocking(move || {
            let collected = archive::collect(&folders, &templates)?;
            if collected.files.is_empty() {
                return Ok(None);
            }
            let digest = archive::digest(&collected)?;
            Ok(Some((collected, digest)))
        })
        .await?
        else {
            return Ok(None);
        };
        let fingerprint = archive::fingerprint(&collected);
        let content_hash = digest.content_hash.clone();
        if !force && cfg.last_local_hash.as_deref() == Some(content_hash.as_str()) {
            cfg.last_fingerprint = Some(fingerprint);
            cfg.last_error = None;
            self.save_config(cfg).await?;
            return Ok(Some(BackupResult { uploaded: false, snapshot: None, pruned: 0 }));
        }

        let settings = self.db.run(|c| repo::settings(c)).await?;
        let created_at = unix_now();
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
        self.progress(game, SyncPhase::Packing, None, None);
        let tmp = self.tmp_dir.join(format!("{}.tar.zst", uuid::Uuid::new_v4()));
        let tmp_path = tmp.clone();
        let packed = blocking(move || {
            if let Some(dir) = tmp_path.parent() {
                std::fs::create_dir_all(dir)?;
            }
            archive::pack(&collected, &digest, &manifest, &tmp_path)
        })
        .await;
        let uploaded = match packed {
            Ok(packed) => {
                let upload = PreparedUpload {
                    folder_id: String::new(),
                    name: sync::snapshot_name(created_at, &content_hash),
                    path: tmp.clone(),
                    size: packed.size,
                    sha256: packed.sha256,
                    game_id: game.id.clone(),
                    created_at,
                    content_hash: content_hash.clone(),
                    file_count,
                };
                self.upload(game, &cfg, upload, settings.keep_count).await
            }
            Err(err) => Err(err),
        };
        let cleanup = tmp.clone();
        let _ = blocking(move || {
            let _ = std::fs::remove_file(&cleanup);
            Ok(())
        })
        .await;
        let (snapshot, folder_id, pruned) = uploaded?;

        cfg.drive_folder_id = Some(folder_id.clone());
        cfg.last_local_hash = Some(content_hash);
        cfg.last_fingerprint = Some(fingerprint);
        cfg.last_backup_at = Some(created_at);
        cfg.last_error = None;
        let pruned_count = u32::try_from(pruned.len()).unwrap_or(u32::MAX);
        let row_snapshot = snapshot.clone();
        self.db
            .run(move |c| repo::record_backup(c, &cfg, &SnapshotRow { snapshot: &row_snapshot, folder_id: &folder_id }, &pruned, unix_now()))
            .await?;
        tracing::info!(game_id = %game.id, pruned = pruned_count, "save snapshot uploaded");
        Ok(Some(BackupResult { uploaded: true, snapshot: Some(snapshot), pruned: pruned_count }))
    }

    /// Folder → upload → verify → prune. Returns the snapshot, its folder and pruned ids.
    async fn upload(
        &self,
        game: &GameRef,
        cfg: &SaveConfig,
        mut upload: PreparedUpload,
        keep: u32,
    ) -> AppResult<(Snapshot, String, Vec<String>)> {
        let root = self.ensure_root().await?;
        let folder = self
            .drive
            .ensure_game_folder(&root, cfg.drive_folder_id.as_deref(), &game.id, &sync::folder_name(&game.title, &game.id), &game.title)
            .await?;
        upload.folder_id = folder.clone();
        self.progress(game, SyncPhase::Uploading, Some(0.0), None);
        let report = |sent: u64, total: u64| {
            let fraction = sent as f64 / total.max(1) as f64;
            self.progress(game, SyncPhase::Uploading, Some(fraction.min(1.0)), None);
        };
        let remote = DriveRemote { drive: &self.drive, progress: &report };
        let outcome = sync::upload_then_prune(&remote, &upload, usize::try_from(keep).unwrap_or(5)).await?;
        let snapshot = Snapshot {
            id: outcome.snapshot.id,
            game_id: game.id.clone(),
            game_title: game.title.clone(),
            file_name: upload.name,
            created_at: upload.created_at,
            size_bytes: upload.size,
            file_count: upload.file_count,
            sha256: upload.sha256,
            content_hash: upload.content_hash,
        };
        Ok((snapshot, folder, outcome.pruned))
    }

    // ── Drive scan ───────────────────────────────────────────────────────

    /// Rebuilds the snapshot cache from Drive (after a reinstall, or to see
    /// backups made on another PC with the same OAuth client).
    pub async fn scan_remote(&self) -> AppResult<RemoteScanReport> {
        self.require_connected().await?;
        let result = self.scan_remote_inner().await;
        if let Err(err) = &result {
            self.note_failure(err).await;
        }
        self.changed();
        result
    }

    async fn scan_remote_inner(&self) -> AppResult<RemoteScanReport> {
        let Some(root) = self.drive.find_root().await? else {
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
                let snapshot = Snapshot {
                    id: remote.id,
                    // The folder decides the owner (an adopted folder keeps old file properties).
                    game_id: game_id.clone(),
                    game_title: title.clone(),
                    file_name: remote.name,
                    created_at: remote.created_at,
                    size_bytes: remote.size,
                    file_count: remote.file_count,
                    sha256: remote.sha256.unwrap_or_default(),
                    content_hash: remote.content_hash,
                };
                found.push((snapshot, folder.id.clone()));
            }
        }
        let folder_count = u32::try_from(folder_of.len()).unwrap_or(u32::MAX);
        let snapshot_count = u32::try_from(found.len()).unwrap_or(u32::MAX);
        self.db
            .run(move |c| {
                let rows: Vec<SnapshotRow<'_>> = found.iter().map(|(s, f)| SnapshotRow { snapshot: s, folder_id: f }).collect();
                repo::replace_snapshots(c, &rows, &folder_of, unix_now())
            })
            .await?;
        Ok(RemoteScanReport { folders: folder_count, snapshots: snapshot_count, unmatched: self.unmatched().await? })
    }

    /// Cached snapshots whose game is not in the library, one entry per game.
    pub async fn unmatched(&self) -> AppResult<Vec<UnmatchedBackup>> {
        let (mut orphans, games, archives) = self
            .db
            .run(|c| Ok((repo::orphan_snapshots(c)?, repo::games(c)?, visible_archives(c)?)))
            .await?;
        // Those already have their own section.
        orphans.retain(|s| !archives.iter().any(|a| a.id == s.game_id));
        Ok(group_unmatched(&orphans, &games))
    }

    // ── Restore ──────────────────────────────────────────────────────────

    /// Restores `snapshot_id` into `game_id`'s save folders: download →
    /// SHA-256 check → safe unpack → safety backup of every file about to be
    /// overwritten (`restore-backups/`) → overwrite. Nothing is deleted.
    pub async fn restore(&self, game_id: String, snapshot_id: String) -> AppResult<RestoreReport> {
        if !drive::valid_id(&snapshot_id) {
            return Err(AppError::InvalidInput("Geçersiz yedek kimliği".into()));
        }
        let game = self.game(&game_id).await?;
        self.require_connected().await?;
        let job = self.begin_job(&game.id)?;
        // Checked under the job lock so a launch cannot slip in between.
        // Not every open game is tracked (tracking stopped by hand, a slow
        // Steam start, started outside the app), so the processes are read too.
        let tracked = lock(&self.running).contains(&game.id);
        let install_dir = game.install_dir.clone();
        if tracked || blocking(move || Ok(is_open(&install_dir))).await? {
            return Err(AppError::Conflict("Oyun çalışırken geri yükleme yapılamaz; önce oyunu kapat".into()));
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
        let archive_path = work.join("snapshot.tar.zst");
        let work_dir = work.clone();
        blocking(move || Ok(std::fs::create_dir_all(&work_dir)?)).await?;
        let outcome = self.download_and_apply(game, snapshot_id, &expected_sha, &archive_path, &work).await;
        let cleanup = work.clone();
        let _ = blocking(move || {
            let _ = std::fs::remove_dir_all(&cleanup);
            Ok(())
        })
        .await;
        let (manifest, files_restored, safety_backup) = outcome?;

        // Adopt an orphaned backup (made before a reinstall) for this game.
        let mut cfg = self.config(&game.id).await?;
        if owner != game.id && cfg.drive_folder_id.is_none() {
            self.adopt_orphan(game, &owner, &mut cfg).await;
        }
        if cfg.paths.is_empty() {
            cfg.paths = manifest.roots.iter().map(|r| SavePath { template: r.clone(), source: PathSource::Manual }).collect();
        }
        // If local saves now equal the snapshot, the next backup has nothing to upload.
        let templates = cfg.templates();
        let folders = folders_for(game);
        let local = blocking(move || {
            let collected = archive::collect(&folders, &templates)?;
            Ok((archive::digest(&collected)?.content_hash, archive::fingerprint(&collected)))
        })
        .await;
        if let Ok((hash, fingerprint)) = local
            && hash == manifest.content_hash
        {
            cfg.last_local_hash = Some(hash);
            cfg.last_fingerprint = Some(fingerprint);
        }
        self.save_config(cfg).await?;
        tracing::info!(game_id = %game.id, files_restored, "snapshot restored");
        Ok(RestoreReport {
            files_restored: u32::try_from(files_restored).unwrap_or(u32::MAX),
            safety_backup: safety_backup.map(|p| p.display().to_string()),
        })
    }

    async fn download_and_apply(
        &self,
        game: &GameRef,
        snapshot_id: &str,
        expected_sha: &str,
        archive_path: &Path,
        work: &Path,
    ) -> AppResult<(ArchiveManifest, usize, Option<PathBuf>)> {
        self.drive.download(snapshot_id, archive_path, MAX_DOWNLOAD_BYTES).await?;
        self.progress(game, SyncPhase::Restoring, None, None);
        let allowed = self.config(&game.id).await?.templates();
        let folders = folders_for(game);
        let backup_path = self
            .backups_dir
            .join(sync::folder_name(&game.title, &game.id))
            .join(format!("{}.tar.zst", sync::utc_stamp(unix_now())));
        let (archive_path, staging, expected, game_ref) =
            (archive_path.to_path_buf(), work.join("staging"), expected_sha.to_ascii_lowercase(), game.clone());
        blocking(move || {
            if archive::sha256_file(&archive_path)? != expected {
                return Err(AppError::Integrity("İndirilen yedek bozuk (SHA-256 tutmuyor); hiçbir dosyaya dokunulmadı".into()));
            }
            let manifest = archive::unpack(&archive_path, &staging)?;
            let targets = archive::restore_targets(&manifest, &folders, &allowed, &staging)?;
            let existing = archive::existing_targets(&manifest, &targets);
            let safety = if existing.files.is_empty() {
                None
            } else {
                if let Some(dir) = backup_path.parent() {
                    std::fs::create_dir_all(dir)?;
                }
                let digest = archive::digest(&existing)?;
                let backup_manifest = ArchiveManifest {
                    format: archive::FORMAT_VERSION,
                    game_id: game_ref.id.clone(),
                    game_title: game_ref.title.clone(),
                    created_at: unix_now(),
                    content_hash: digest.content_hash.clone(),
                    roots: existing.roots.clone(),
                    files: digest.files.clone(),
                };
                archive::pack(&existing, &digest, &backup_manifest, &backup_path)?;
                Some(backup_path)
            };
            let restored = archive::apply(&targets)?;
            Ok((manifest, restored, safety))
        })
        .await
    }

    /// Re-labels the orphan's Drive folder for `game` (best effort).
    async fn adopt_orphan(&self, game: &GameRef, orphan_id: &str, cfg: &mut SaveConfig) {
        let id = orphan_id.to_owned();
        let folder: AppResult<Option<String>> = self
            .db
            .run(move |c| Ok(c.query_row("SELECT folder_id FROM cloud_snapshots WHERE game_id = ?1 LIMIT 1", [id], |r| r.get(0)).ok()))
            .await;
        let Ok(Some(folder)) = folder else { return };
        let name = sync::folder_name(&game.title, &game.id);
        match self.drive.adopt_folder(&folder, &game.id, &name, &game.title).await {
            Ok(()) => {
                cfg.drive_folder_id = Some(folder);
                let (from, to, title) = (orphan_id.to_owned(), game.id.clone(), game.title.clone());
                let moved = self
                    .db
                    .run(move |c| {
                        c.execute(
                            "UPDATE cloud_snapshots SET game_id = ?2, game_title = ?3 WHERE game_id = ?1",
                            rusqlite::params![from, to, title],
                        )?;
                        Ok(())
                    })
                    .await;
                if let Err(err) = moved {
                    tracing::warn!(error = %err, "could not move adopted snapshots");
                }
                let from = orphan_id.to_owned();
                if let Err(err) = self.db.run(move |c| repo::delete_standalone(c, &from)).await {
                    tracing::warn!(error = %err, "could not drop the adopted archive entry");
                }
            }
            Err(err) => tracing::warn!(error = %err, "could not adopt the backup folder"),
        }
    }
}

/// Opens Google's consent page in the default browser. Only that host.
fn open_consent_page(url: &str) -> AppResult<()> {
    let parsed = reqwest::Url::parse(url).map_err(|e| AppError::InvalidInput(e.to_string()))?;
    if parsed.scheme() != "https" || parsed.host_str() != Some(oauth::AUTH_HOST) {
        return Err(AppError::InvalidInput("Beklenmeyen yetkilendirme adresi".into()));
    }
    tauri_plugin_opener::open_url(url, None::<&str>).map_err(|e| AppError::Remote(format!("Tarayıcı açılamadı: {e}")))
}

/// A snapshot restores into its own game, or a library game adopts an orphan
/// (its game no longer exists, e.g. after a reinstall). It never goes into
/// another game, and uninstalled-save entries only take their own.
fn check_restore_owner(c: &rusqlite::Connection, owner: &str, target: &str) -> AppResult<()> {
    if owner == target {
        return Ok(());
    }
    if is_standalone(target) {
        return Err(AppError::Conflict("Bu yedek başka bir oyunun kayıtlarına ait".into()));
    }
    match repo::library_game(c, owner) {
        Ok(other) => Err(AppError::Conflict(format!("Bu yedek kütüphanedeki başka bir oyuna ait: {}", other.title))),
        Err(AppError::NotFound(_)) => Ok(()),
        Err(err) => Err(err),
    }
}

fn manifest_paths(templates: &[String]) -> Vec<SavePath> {
    templates.iter().map(|t| SavePath { template: t.clone(), source: PathSource::Manifest }).collect()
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

/// Applies the built-in list of online games to the library.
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
        Some(c) if c.files.is_empty() => SaveState::NoFiles,
        Some(_) if cfg.last_local_hash.is_none() => SaveState::NeverBackedUp,
        Some(c) if cfg.last_fingerprint.as_deref() == Some(archive::fingerprint(c).as_str()) => SaveState::UpToDate,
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
        last_error: cfg.last_error.clone(),
        snapshot_count,
        busy,
        ignored: cfg.ignored,
    }
}

/// Groups orphan snapshots (newest first) by game, suggesting a library
/// game with the same normalized title.
fn group_unmatched(orphans: &[Snapshot], games: &[GameRef]) -> Vec<UnmatchedBackup> {
    let by_title: HashMap<String, &str> = games.iter().map(|g| (manifest::normalize_title(&g.title), g.id.as_str())).collect();
    let mut out: Vec<UnmatchedBackup> = Vec::new();
    for s in orphans {
        if let Some(entry) = out.iter_mut().find(|u| u.game_id == s.game_id) {
            entry.snapshot_count += 1;
            continue;
        }
        out.push(UnmatchedBackup {
            game_id: s.game_id.clone(),
            title: s.game_title.clone(),
            snapshot_count: 1,
            latest_snapshot_id: s.id.clone(),
            latest_at: s.created_at,
            latest_size_bytes: s.size_bytes,
            suggested_game_id: by_title.get(&manifest::normalize_title(&s.game_title)).map(|id| (*id).to_owned()),
        });
    }
    out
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

    #[test]
    fn orphans_group_per_game_with_a_title_suggestion() {
        let orphans = vec![snap("s3", "old1", "Hades", 3), snap("s2", "old2", "Celeste", 2), snap("s1", "old1", "Hades", 1)];
        let games = vec![game("new1", "HADES"), game("x", "Other")];
        let grouped = group_unmatched(&orphans, &games);
        assert_eq!(grouped.len(), 2);
        assert_eq!((grouped[0].game_id.as_str(), grouped[0].snapshot_count, grouped[0].latest_snapshot_id.as_str()), ("old1", 2, "s3"));
        assert_eq!(grouped[0].suggested_game_id.as_deref(), Some("new1"));
        assert_eq!(grouped[1].suggested_game_id, None);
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

            let mut cfg = repo::config(c, &id)?.ok_or_else(|| AppError::NotFound("cfg".into()))?;
            assert_eq!(cfg.paths, paths);
            assert!(backup_all_subjects(c)?.iter().all(|s| s.id != id), "never backed up yet");

            // A verified upload is recorded without any row in `games`.
            cfg.last_backup_at = Some(9);
            let snapshot = snap("drive1", &id, "Kingdom Come: Deliverance II", 9);
            repo::record_backup(c, &cfg, &SnapshotRow { snapshot: &snapshot, folder_id: "f" }, &[], 9)?;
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
        std::fs::write(dir.join("Roaming").join("G").join("b.sav"), b"y")?;
        assert_eq!(view(&g, Some(&cfg), &folders, 1, false).state, SaveState::Changed);
        std::fs::remove_dir_all(&dir)?;
        Ok(())
    }
}
