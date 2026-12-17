//! Dependency & maintenance center: which game runtimes are installed and a
//! safe cache cleaner. No admin rights; nothing runs on its own.
//!
//! # Interface
//! - [`init`] manages the [`Maintenance`] state the `commands` use.
//! - `commands::*` are the IPC surface (registered in `lib.rs`), `main` window only.
//!
//! Runtime audit is read-only (registry + system folders); a missing runtime
//! only gets its official Microsoft download page, opened by Rust from an id.
//! The cleaner removes files only in fixed cache folders it builds itself,
//! after the user picked them and confirmed (`caches`).
//!
//! `maintenance_readiness` reports Game Mode, HAGS, the active power plan
//! and the user's startup programs — read-only, never changes a setting.
//!
//! Inside: `runtimes` (detection, pure judgement) · `caches` (targets,
//! boundaries, clean) · `system` (game readiness: registry + power plan) ·
//! `stats` (lifetime freed-space counter, one row) · `walk_files` (link-free
//! walk). Depends only on `core`.

mod caches;
pub mod commands;
mod runtimes;
mod stats;
mod system;
mod walk_files;

use std::path::{Path, PathBuf};

use tauri::{AppHandle, Manager};

use crate::core::clock::unix_now;
use crate::core::db::Db;
use crate::core::error::{AppError, AppResult};
use caches::{CacheId, CacheTarget, CleanReport, Roots};
use runtimes::{RuntimeId, RuntimeStatus};
use stats::MaintenanceStats;
use system::Readiness;

pub struct Maintenance {
    db: Db,
    data_dir: PathBuf,
    /// One clean at a time.
    cleaning: tokio::sync::Mutex<()>,
}

pub fn init(app: &AppHandle, db: Db, data_dir: &Path) {
    app.manage(Maintenance { db, data_dir: data_dir.to_path_buf(), cleaning: tokio::sync::Mutex::new(()) });
}

impl Maintenance {
    fn roots(&self) -> AppResult<Roots> {
        Roots::of_this_user(&self.data_dir).ok_or_else(|| AppError::NotFound("Kullanıcı klasörleri".into()))
    }

    pub async fn runtimes(&self) -> AppResult<Vec<RuntimeStatus>> {
        blocking(|| Ok(runtimes::audit())).await
    }

    pub async fn open_runtime_download(&self, id: RuntimeId) -> AppResult<()> {
        let url = runtimes::download_url(id);
        blocking(move || {
            tauri_plugin_opener::open_url(url, None::<&str>).map_err(|_| AppError::Remote("İndirme sayfası açılamadı".into()))
        })
        .await
    }

    /// Windows' own list of installed programs: Vanta Deck removes games only,
    /// every other program is Windows' to remove.
    pub async fn open_installed_apps(&self) -> AppResult<()> {
        blocking(|| {
            tauri_plugin_opener::open_url("ms-settings:appsfeatures", None::<&str>)
                .map_err(|_| AppError::Remote("Windows Ayarları açılamadı".into()))
        })
        .await
    }

    pub async fn scan_caches(&self) -> AppResult<Vec<CacheTarget>> {
        let roots = self.roots()?;
        blocking(move || Ok(caches::scan(&roots))).await
    }

    pub async fn clean_caches(&self, ids: Vec<CacheId>) -> AppResult<CleanReport> {
        if ids.is_empty() {
            return Err(AppError::InvalidInput("Temizlenecek bir önbellek seçin".into()));
        }
        let roots = self.roots()?;
        let _one_at_a_time = self.cleaning.try_lock().map_err(|_| AppError::Conflict("Temizlik zaten sürüyor".into()))?;
        let report = blocking(move || Ok(caches::clean(&roots, &ids))).await?;
        tracing::info!(freed = report.total.freed_bytes, removed = report.total.removed_files, skipped = report.total.skipped_files, "caches cleaned");
        // The files are gone already: a counter that cannot be written must not turn the clean into an error.
        let freed = report.total.freed_bytes;
        if let Err(err) = self.db.run(move |c| stats::record_clean(c, freed, unix_now())).await {
            tracing::warn!(error = %err, "could not update the freed-space counter");
        }
        Ok(report)
    }

    /// Game Mode, HAGS, the active power plan and the startup programs (read-only).
    pub async fn readiness(&self) -> AppResult<Readiness> {
        blocking(|| Ok(system::read())).await
    }

    /// Space freed by every clean so far.
    pub async fn stats(&self) -> AppResult<MaintenanceStats> {
        self.db.run(|c| stats::read(c)).await
    }
}

async fn blocking<T: Send + 'static>(f: impl FnOnce() -> AppResult<T> + Send + 'static) -> AppResult<T> {
    tauri::async_runtime::spawn_blocking(f).await?
}
