//! Network (Phase 3A): encrypted DNS through Windows' own DNS client (no
//! driver, no service, nothing running in the background) and, in [`dpi`], the
//! optional DPI engine with a Windows service of its own.
//!
//! # Interface
//! - [`init`] manages the [`Network`] and [`dpi::Dpi`] states the `commands` use.
//! - [`shutdown`] undoes what an automation rule still holds (app exit).
//! - `commands::*` and `dpi::commands::*` are the IPC surface (registered in
//!   `lib.rs`), `main` window only — except `network_service_status`, which the
//!   tray widget may read.
//!
//! Reading needs no admin rights. A change is one fixed PowerShell script
//! behind one Windows UAC prompt (`core::elevate::run_elevated_script`), built
//! only from parsed values; Vanta Deck itself is never elevated. What an
//! adapter used before is stored first, so going back always works.
//!
//! Inside: `model` (types, strict input checks) · `doh_presets` (the
//! providers) · `dns` (read and judge, scripts) · `service` (remember → run →
//! read back) · `probe` (answer times) · `repo` (SQL). Depends only on `core`.

pub mod commands;
pub mod dpi;
mod dns;
mod doh_presets;
mod model;
mod probe;
mod repo;
mod service;

use std::sync::Arc;
use std::time::Duration;

use tauri::{AppHandle, Manager};

use crate::core::clock::unix_now;
use crate::core::db::Db;
use crate::core::error::AppResult;
use crate::core::event_bus::EventBus;
use dns::System;
use dpi::DohWatch;
use model::{CustomInput, DnsChange, DnsError, DnsProfile, DnsState, ProbeReport, ProfileId};

/// Windows' own "is there DNS?" name.
const CHECK_NAME: &str = "dns.msftncsi.com:80";
const CHECK_TRIES: usize = 2;
const CHECK_TIMEOUT: Duration = Duration::from_secs(5);

pub struct Network {
    db: Db,
    /// One change (and one UAC prompt) at a time.
    changing: Arc<tokio::sync::Mutex<()>>,
    /// Every answer about DNS seen here saves the DPI page a question.
    doh: DohWatch,
}

pub fn init(app: &AppHandle, db: Db, bus: &EventBus) -> AppResult<()> {
    let doh = DohWatch::default();
    app.manage(Network { db: db.clone(), changing: Arc::default(), doh: doh.clone() });
    dpi::init(app, db, bus, doh)
}

/// Called once on `RunEvent::Exit`.
pub fn shutdown(app: &AppHandle) {
    dpi::shutdown(app);
}

impl Network {
    pub async fn state(&self) -> AppResult<DnsState> {
        let db = self.db.clone();
        let state = blocking(move || service::state(&db, &System)).await?;
        self.doh.note(&state);
        Ok(state)
    }

    pub async fn apply(&self, index: u32, id: ProfileId, custom: Option<CustomInput>) -> AppResult<DnsChange> {
        let profile = chosen(id, custom)?;
        let db = self.db.clone();
        self.change(move || service::apply(&db, &System, index, &profile, unix_now())).await
    }

    pub async fn reset(&self, index: u32) -> AppResult<DnsChange> {
        let db = self.db.clone();
        self.change(move || service::reset(&db, &System, index)).await
    }

    async fn change(&self, work: impl FnOnce() -> AppResult<DnsChange> + Send + 'static) -> AppResult<DnsChange> {
        let one_at_a_time = Arc::clone(&self.changing).try_lock_owned().map_err(|_| DnsError::Busy)?;
        let mut change = blocking(move || {
            // Held by the work itself: the page may stop waiting for it.
            let _one_at_a_time = one_at_a_time;
            work()
        })
        .await?;
        self.doh.note(&change.state);
        change.resolves = resolves().await;
        Ok(change)
    }

    pub async fn probe(&self) -> AppResult<ProbeReport> {
        let (_, custom) = self.db.run(|c| repo::settings(c)).await?;
        let mut profiles = doh_presets::all();
        profiles.extend(custom);
        Ok(probe::run(profiles).await)
    }
}

/// The checked profile the webview asked for.
fn chosen(id: ProfileId, custom: Option<CustomInput>) -> Result<DnsProfile, DnsError> {
    match doh_presets::find(id) {
        Some(preset) => Ok(preset),
        None => custom.ok_or(DnsError::Ipv4)?.checked(),
    }
}

/// Whether Windows can look a name up now.
async fn resolves() -> bool {
    for _ in 0..CHECK_TRIES {
        let lookup = tokio::time::timeout(CHECK_TIMEOUT, tokio::net::lookup_host(CHECK_NAME)).await;
        if lookup.is_ok_and(|found| found.is_ok_and(|mut addresses| addresses.next().is_some())) {
            return true;
        }
    }
    false
}

async fn blocking<T: Send + 'static>(f: impl FnOnce() -> AppResult<T> + Send + 'static) -> AppResult<T> {
    tauri::async_runtime::spawn_blocking(f).await?
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_preset_ignores_typed_servers_and_custom_needs_them() {
        let typed = || Some(CustomInput { ipv4: vec!["10.0.0.1".into()], ipv6: vec![], doh_template: None });
        assert_eq!(chosen(ProfileId::Google, typed()).ok(), doh_presets::find(ProfileId::Google));
        assert_eq!(chosen(ProfileId::Custom, typed()).map(|p| p.id), Ok(ProfileId::Custom));
        assert_eq!(chosen(ProfileId::Custom, None), Err(DnsError::Ipv4));
    }
}
