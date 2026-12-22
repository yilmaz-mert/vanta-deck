//! Hardware and fans (Phase 3B): live temperatures, loads and clocks, and —
//! with the optional Windows service `VantaDeckHw`
//! (`crates/vanta-hw-service`) — the motherboard's fans.
//!
//! # Interface
//! - [`init`] manages the [`Hardware`] state the `commands` use, puts right
//!   what a crash left behind and follows `DomainEvent::HardwareFanAutomation`.
//! - [`shutdown`] undoes the profile an automation rule still holds (app exit).
//! - `commands::*` are the IPC surface (registered in `lib.rs`), `main` window
//!   only.
//!
//! Without the service the page works too: the graphics card, the processor's
//! load, memory and drives need no driver and no administrator
//! (`driverless`). Measurements flow through a `watch` channel, once a second
//! and only while a page asks (`telemetry`) — never over the event bus.
//!
//! Vanta Deck itself is never elevated and never touches the driver.
//! Installing, removing and "start with Windows" (off until the user asks for
//! it) are one fixed script behind one UAC prompt each; everything else needs
//! none, because the installation gives this Windows
//! user exactly the rights for it: start, stop and query on the service, its
//! pipe, and one config file. Programs lie in
//! `%ProgramFiles%\Vanta Deck\hardware\`, where only administrators may write.
//! The PawnIO driver is shared with other programs: an installed one is left
//! as it is and never removed.
//!
//! Inside: `model` (types, coded errors) · `lock` (pins, staging) · `installer`
//! (scripts) · `machine` (this computer, behind a trait) · `client` (the
//! service's pipe) · `service` (what each action means, blocking, tested
//! without a service) · `telemetry` (the `watch` channel) · `driverless` (what
//! the app measures itself) · `repo` (SQL, the service's config).

mod client;
pub mod commands;
mod driverless;
mod installer;
mod lock;
mod machine;
mod model;
mod repo;
mod service;
mod telemetry;

use std::sync::Arc;
use std::time::Duration;

use tauri::{AppHandle, Manager};
use tokio::sync::OwnedMutexGuard;
use tokio::sync::broadcast::error::RecvError;

use vanta_hw_service::model::FanId;
use vanta_hw_service::pins::Download;
use vanta_hw_service::protocol::Snapshot;

use crate::core::db::Db;
use crate::core::error::AppResult;
use crate::core::event_bus::{DomainEvent, EventBus, FanCommand};
use crate::core::net::{self, Validators};
use crate::core::win_service::{WindowsService, program_data};
use driverless::LocalSensors;
use lock::Downloads;
use machine::{Machine, SERVICE};
use model::{FanChanges, HardwareError, HardwareState, Telemetry, UninstallReport};
use service::{Engine, SERVICE_WAIT};
use telemetry::{Feed, Measured, Source, TICK};

/// Under the app's local data; emptied at every start.
const STAGING_DIR: &str = "hardware-setup";
const DOWNLOAD_TIMEOUT: Duration = Duration::from_secs(120);
/// A second click waits for the first; an installation is not waited for.
const TURN_WAIT: Duration = Duration::from_secs(3);

/// Cheap `Clone` handle; all clones share state.
#[derive(Clone)]
pub struct Hardware {
    engine: Arc<Engine<WindowsService>>,
    /// One change (and one UAC prompt) at a time.
    changing: Arc<tokio::sync::Mutex<()>>,
    feed: Feed,
}

/// The service when it runs, the app itself when not.
struct Sensors<M> {
    engine: Arc<Engine<M>>,
    local: LocalSensors,
}

impl<M: Machine> Source for Sensors<M> {
    fn measure(&mut self) -> Measured {
        let volumes = self.local.volumes();
        match self.engine.snapshot() {
            Some(mut snapshot) => {
                self.local.rest();
                Measured { readings: std::mem::take(&mut snapshot.readings), volumes, service: Some(snapshot.into()) }
            }
            None => Measured { readings: self.local.read(), volumes, service: None },
        }
    }
}

pub fn init(app: &AppHandle, db: Db, bus: &EventBus) -> AppResult<()> {
    let staging = app.path().app_local_data_dir()?.join(STAGING_DIR);
    let engine = Arc::new(Engine::new(db, SERVICE, program_data("hardware"), staging, SERVICE_WAIT));
    let measured = Arc::clone(&engine);
    let feed = Feed::new(TICK, move || Box::new(Sensors { engine: Arc::clone(&measured), local: LocalSensors::default() }));
    let hardware = Hardware { engine, changing: Arc::default(), feed };
    hardware.follow(bus);
    app.manage(hardware);
    Ok(())
}

/// Called once on `RunEvent::Exit`. The service goes on without the app: it
/// must not keep a rule's profile.
pub fn shutdown(app: &AppHandle) {
    if let Some(hardware) = app.try_state::<Hardware>()
        && let Err(err) = hardware.engine.restore(false)
    {
        tracing::warn!(error = %err, "could not undo a rule's fan profile at exit");
    }
}

impl Hardware {
    /// Settles once, then carries out automation's requests in their order.
    fn follow(&self, bus: &EventBus) {
        let (hardware, mut rx) = (self.clone(), bus.subscribe());
        tauri::async_runtime::spawn(async move {
            let first = hardware.changing.clone().lock_owned().await;
            if let Err(err) = hardware.with(first, Engine::settle).await {
                tracing::warn!(error = %err, "could not settle the hardware service");
            }
            loop {
                match rx.recv().await {
                    Ok(DomainEvent::HardwareFanAutomation { command }) => hardware.automation(command).await,
                    Ok(_) => {}
                    Err(RecvError::Lagged(skipped)) => tracing::warn!(skipped, "fan automation listener lagged"),
                    Err(RecvError::Closed) => break,
                }
            }
        });
    }

    async fn automation(&self, command: FanCommand) {
        // Waits for its turn: a rule that comes during an installation is not lost.
        let turn = self.changing.clone().lock_owned().await;
        match self.with(turn, move |engine| engine.automation(&command)).await {
            Ok(after) => self.show(after),
            Err(err) => tracing::warn!(error = %err, "the hardware service did not do what a rule asked"),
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

    async fn turn(&self) -> Result<OwnedMutexGuard<()>, HardwareError> {
        let turn = Arc::clone(&self.changing).lock_owned();
        tokio::time::timeout(TURN_WAIT, turn).await.map_err(|_| HardwareError::SetupBusy)
    }

    /// What the service answered is on the page at once, not a second later.
    fn show(&self, after: Option<Snapshot>) {
        if let Some(snapshot) = after {
            self.feed.show(snapshot);
        }
    }

    async fn tell(&self, work: impl FnOnce(&Engine<WindowsService>) -> AppResult<Option<Snapshot>> + Send + 'static) -> AppResult<()> {
        let after = self.with(self.turn().await?, work).await?;
        self.show(after);
        Ok(())
    }

    pub async fn state(&self) -> AppResult<HardwareState> {
        let engine = Arc::clone(&self.engine);
        blocking(move || engine.state()).await
    }

    pub async fn next_telemetry(&self, after: Option<u64>) -> AppResult<Arc<Telemetry>> {
        Ok(self.feed.next(after).await?)
    }

    pub async fn install(&self) -> AppResult<HardwareState> {
        let turn = self.turn().await?;
        // Before the downloads: without it there is nothing to install.
        let service = blocking(lock::service_binary).await?;
        let pins = lock::pins()?;
        let client = net::client(concat!("VantaDeck/", env!("CARGO_PKG_VERSION")))?;
        let fetch = async |download: &Download| {
            let fetched = net::fetch_within(&client, &download.url, lock::max_bytes(download), &Validators::default(), DOWNLOAD_TIMEOUT).await?;
            AppResult::Ok(fetched.body.unwrap_or_default())
        };
        // An installed PawnIO belongs to whoever installed it.
        let setup = if self.engine.has_pawnio() { None } else { Some(fetch(&pins.setup).await?) };
        let downloads = Downloads { modules: fetch(&pins.modules.archive).await?, setup };
        self.with(turn, move |engine| engine.install(&downloads, &pins, &service)).await?;
        self.state().await
    }

    pub async fn uninstall(&self) -> AppResult<UninstallReport> {
        self.with(self.turn().await?, Engine::uninstall).await
    }

    pub async fn start(&self) -> AppResult<HardwareState> {
        self.with(self.turn().await?, Engine::start).await?;
        self.state().await
    }

    pub async fn stop(&self) -> AppResult<HardwareState> {
        self.with(self.turn().await?, Engine::stop).await?;
        self.state().await
    }

    pub async fn set_profile(&self, profile: String) -> AppResult<HardwareState> {
        self.tell(move |engine| engine.set_profile(&profile)).await?;
        self.state().await
    }

    pub async fn set_fans(&self, profile: String, changes: FanChanges) -> AppResult<HardwareState> {
        self.tell(move |engine| engine.set_fans(&profile, &changes)).await?;
        self.state().await
    }

    pub async fn set_label(&self, fan: FanId, name: Option<String>, hidden: bool) -> AppResult<HardwareState> {
        self.with(self.turn().await?, move |engine| engine.set_label(&fan, name.as_deref(), hidden)).await?;
        self.state().await
    }

    pub async fn set_order(&self, fans: Vec<FanId>) -> AppResult<HardwareState> {
        self.with(self.turn().await?, move |engine| engine.set_order(&fans)).await?;
        self.state().await
    }

    pub async fn set_protected(&self, fan: FanId, on: bool) -> AppResult<HardwareState> {
        self.tell(move |engine| engine.set_protected(&fan, on)).await?;
        self.state().await
    }

    pub async fn set_start_on_boot(&self, on: bool) -> AppResult<HardwareState> {
        self.with(self.turn().await?, move |engine| engine.set_start_on_boot(on)).await?;
        self.state().await
    }

    pub async fn boost(&self, seconds: u32) -> AppResult<()> {
        self.tell(move |engine| engine.boost(seconds)).await
    }

    pub async fn identify(&self, fan: FanId) -> AppResult<()> {
        self.tell(move |engine| engine.identify(fan)).await
    }

    pub async fn calibrate(&self, fans: Vec<FanId>) -> AppResult<()> {
        self.tell(move |engine| engine.calibrate(fans)).await
    }
}

async fn blocking<T: Send + 'static>(f: impl FnOnce() -> AppResult<T> + Send + 'static) -> AppResult<T> {
    tauri::async_runtime::spawn_blocking(f).await?
}
