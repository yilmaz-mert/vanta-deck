//! The DPI engine (Step 8.2b): installs, controls and removes our own Windows
//! service `VantaDeckDpi` (`crates/vanta-dpi-service`).
//!
//! # Interface
//! - [`init`] manages the [`Dpi`] state the `commands` use, puts right what a
//!   crash left behind and follows `DomainEvent::NetworkDpiAutomation`.
//! - [`shutdown`] undoes what an automation rule still holds (app exit).
//! - [`Dpi::status`]: the one-word answer the menu, the overview and the tray
//!   widget show.
//!
//! Vanta Deck itself is never elevated. Installing, removing and "start with
//! Windows" are one fixed script behind one UAC prompt each; everything else
//! (start, stop, settings, lists) needs none, because the installation gives
//! this Windows user exactly the rights for it: start, stop and query on the
//! service, files in `%ProgramData%\Vanta Deck\dpi\`. The programs lie in
//! `%ProgramFiles%\Vanta Deck\dpi\`, where only administrators may write.
//!
//! Inside: `model` (types, coded errors) · `lock` (pins, staging) · `installer`
//! (scripts, SDDL) · `machine` (this computer, behind a trait) · `config` (the
//! service's folder) · `service` (what each action means, blocking, tested
//! without a service) · `probe` (do the sites open) · `repo` (SQL).

pub mod commands;
mod config;
mod installer;
mod lock;
mod machine;
mod model;
mod probe;
mod repo;
mod service;

use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use tauri::{AppHandle, Manager};
use tokio::sync::OwnedMutexGuard;
use tokio::sync::broadcast::error::RecvError;

use super::dns::System;
use super::model::{DnsState, DohMode};
use super::service as dns_service;
use crate::core::db::Db;
use crate::core::error::AppResult;
use crate::core::event_bus::{DomainEvent, EventBus, NetworkDpiCommand};
use crate::core::net::{self, Validators};
use crate::core::service_status::ServiceStatus;
use crate::core::win_service::WindowsService;
use config::DataDir;
use machine::SERVICE;
use model::{AccessReport, DomainEdit, DpiSettings, DpiSetupError, DpiState, LearnedAction, ProfileSearch, ProfileTrial, Tier, UninstallReport};
use service::{Engine, Waits};

/// Under the app's local data; emptied at every start.
const STAGING_DIR: &str = "dpi-setup";
const DOWNLOAD_TIMEOUT: Duration = Duration::from_secs(60);

/// Whether Windows encrypts its DNS, remembered: asking takes a PowerShell
/// and a second or two. `None` = not asked yet, or not readable.
#[derive(Clone, Default)]
pub struct DohWatch(Arc<Mutex<(Option<Instant>, Option<bool>)>>);

const DOH_FRESH: Duration = Duration::from_secs(60);

impl DohWatch {
    /// Encrypted on every connected adapter: Windows may ask through any.
    pub fn note(&self, dns: &DnsState) {
        let active = !dns.adapters.is_empty() && dns.adapters.iter().all(|a| a.doh == DohMode::On);
        self.set(Some(active));
    }

    fn set(&self, active: Option<bool>) {
        *self.0.lock().unwrap_or_else(PoisonError::into_inner) = (Some(Instant::now()), active);
    }

    /// What is known now, and whether it is time to ask again. Says so once:
    /// whoever gets `true` is expected to.
    fn look(&self) -> (Option<bool>, bool) {
        let mut known = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let due = known.0.is_none_or(|asked| asked.elapsed() >= DOH_FRESH);
        if due {
            known.0 = Some(Instant::now());
        }
        (known.1, due)
    }
}

/// Cheap `Clone` handle; all clones share state.
#[derive(Clone)]
pub struct Dpi {
    db: Db,
    engine: Arc<Engine<WindowsService>>,
    /// One change (and one UAC prompt) at a time.
    changing: Arc<tokio::sync::Mutex<()>>,
    doh: DohWatch,
}

pub fn init(app: &AppHandle, db: Db, bus: &EventBus, doh: DohWatch) -> AppResult<()> {
    let staging = app.path().app_local_data_dir()?.join(STAGING_DIR);
    let engine = Arc::new(Engine::new(db.clone(), SERVICE, DataDir::installed(), staging, Waits::default()));
    let dpi = Dpi { db, engine, changing: Arc::default(), doh };
    dpi.follow(bus);
    app.manage(dpi);
    Ok(())
}

/// Called once on `RunEvent::Exit`. Does not wait for the service, which goes
/// on without the app: it must not keep a rule's or a trial's profile.
pub fn shutdown(app: &AppHandle) {
    if let Some(dpi) = app.try_state::<Dpi>()
        && let Err(err) = dpi.engine.restore(false).and_then(|()| dpi.engine.leave_trial())
    {
        tracing::warn!(error = %err, "could not undo a rule's DPI change at exit");
    }
}

impl Dpi {
    /// Settles once, then carries out automation's requests in their order.
    fn follow(&self, bus: &EventBus) {
        let (dpi, mut rx) = (self.clone(), bus.subscribe());
        tauri::async_runtime::spawn(async move {
            let first = dpi.changing.clone().lock_owned().await;
            if let Err(err) = dpi.with(first, Engine::settle).await {
                tracing::warn!(error = %err, "could not settle the DPI service");
            }
            loop {
                match rx.recv().await {
                    Ok(DomainEvent::NetworkDpiAutomation { command }) => dpi.automation(command).await,
                    Ok(_) => {}
                    Err(RecvError::Lagged(skipped)) => tracing::warn!(skipped, "DPI automation listener lagged"),
                    Err(RecvError::Closed) => break,
                }
            }
        });
    }

    async fn automation(&self, command: NetworkDpiCommand) {
        // Waits for its turn: a rule that comes during a test is not lost.
        let turn = self.changing.clone().lock_owned().await;
        if let Err(err) = self.with(turn, move |engine| engine.automation(command)).await {
            tracing::warn!(error = %err, ?command, "the DPI service did not do what a rule asked");
        }
    }

    /// Runs `work` while holding the turn: the page may stop waiting for it.
    async fn with<T: Send + 'static>(&self, turn: OwnedMutexGuard<()>, work: impl FnOnce(&Engine<WindowsService>) -> AppResult<T> + Send + 'static) -> AppResult<T> {
        let engine = Arc::clone(&self.engine);
        blocking(move || {
            let _turn = turn;
            work(&engine)
        })
        .await
    }

    fn turn(&self) -> Result<OwnedMutexGuard<()>, DpiSetupError> {
        Arc::clone(&self.changing).try_lock_owned().map_err(|_| DpiSetupError::Busy)
    }

    async fn change(&self, work: impl FnOnce(&Engine<WindowsService>) -> AppResult<()> + Send + 'static) -> AppResult<DpiState> {
        self.with(self.turn()?, work).await?;
        self.state().await
    }

    pub async fn status(&self) -> AppResult<ServiceStatus> {
        let engine = Arc::clone(&self.engine);
        blocking(move || Ok(engine.status())).await
    }

    pub async fn state(&self) -> AppResult<DpiState> {
        let (doh_active, due) = self.doh.look();
        if due {
            let (db, doh) = (self.db.clone(), self.doh.clone());
            // In its own time: the page asks again in a moment anyway.
            tauri::async_runtime::spawn_blocking(move || match dns_service::state(&db, &System) {
                Ok(dns) => doh.note(&dns),
                Err(err) => {
                    tracing::debug!(error = %err, "could not read whether DNS is encrypted");
                    doh.set(None);
                }
            });
        }
        let engine = Arc::clone(&self.engine);
        blocking(move || engine.state(doh_active)).await
    }

    pub async fn install(&self) -> AppResult<DpiState> {
        let turn = self.turn()?;
        // Before the download: without it there is nothing to install.
        let service = blocking(lock::service_binary).await?;
        let client = net::client(concat!("VantaDeck/", env!("CARGO_PKG_VERSION")))?;
        let fetched = net::fetch_within(&client, lock::ARCHIVE_URL, lock::ARCHIVE_MAX_BYTES, &Validators::default(), DOWNLOAD_TIMEOUT).await?;
        let archive = fetched.body.unwrap_or_default();
        self.with(turn, move |engine| engine.install(&archive, &service)).await?;
        self.state().await
    }

    pub async fn uninstall(&self) -> AppResult<UninstallReport> {
        self.with(self.turn()?, Engine::uninstall).await
    }

    pub async fn start(&self, despite_others: bool) -> AppResult<DpiState> {
        self.change(move |engine| engine.start(despite_others)).await
    }

    pub async fn stop(&self) -> AppResult<DpiState> {
        self.change(Engine::stop).await
    }

    pub async fn update(&self, settings: DpiSettings) -> AppResult<DpiState> {
        self.change(move |engine| engine.update(settings)).await
    }

    pub async fn edit_domain(&self, domain: String, tier: Tier, edit: DomainEdit) -> AppResult<DpiState> {
        self.change(move |engine| engine.edit_domain(&domain, tier, edit)).await
    }

    pub async fn manage_learned(&self, domain: String, action: LearnedAction) -> AppResult<DpiState> {
        self.change(move |engine| engine.manage_learned(&domain, action)).await
    }

    pub async fn test_access(&self) -> AppResult<AccessReport> {
        // Not while a search switches profiles under it.
        let _turn = self.turn()?;
        let engine_running = matches!(self.status().await?, ServiceStatus::Running);
        Ok(AccessReport { results: probe::test_access().await, engine_running })
    }

    /// About twenty seconds. Whatever happens on the way, the config of before
    /// is written back.
    pub async fn find_best_profile(&self) -> AppResult<ProfileSearch> {
        let _turn = self.turn()?;
        let trials = self.try_profiles().await;
        let engine = Arc::clone(&self.engine);
        blocking(move || engine.leave_trial()).await?;
        let trials = trials?;
        Ok(ProfileSearch { best: probe::best(&trials), trials })
    }

    async fn try_profiles(&self) -> AppResult<Vec<ProfileTrial>> {
        let engine = Arc::clone(&self.engine);
        let chosen = blocking(move || if engine.is_running() { engine.chosen_profile() } else { Err(DpiSetupError::NotRunning.into()) }).await?;
        let mut trials = Vec::new();
        for profile in probe::order(chosen) {
            let engine = Arc::clone(&self.engine);
            let results = if blocking(move || engine.try_profile(profile)).await? { probe::test_access().await } else { Vec::new() };
            trials.push(ProfileTrial { profile, results });
        }
        Ok(trials)
    }
}

async fn blocking<T: Send + 'static>(f: impl FnOnce() -> AppResult<T> + Send + 'static) -> AppResult<T> {
    tauri::async_runtime::spawn_blocking(f).await?
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows_is_asked_about_dns_once_a_minute_at_most() {
        let doh = DohWatch::default();
        assert_eq!(doh.look(), (None, true), "nothing known yet");
        assert_eq!(doh.look(), (None, false), "someone is already asking");
        doh.set(Some(false));
        assert_eq!(doh.clone().look(), (Some(false), false));
    }
}
