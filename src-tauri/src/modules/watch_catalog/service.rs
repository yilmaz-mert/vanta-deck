//! Orchestration of the watch catalog: when its source is read, what the page
//! gets, and sending an entry to the torrent client.

use std::path::PathBuf;
use std::sync::Arc;

use serde::Serialize;
use tauri::AppHandle;

use super::covers::Covers;
use super::model::{WatchDetail, WatchEntry, WatchRefresh, WatchSourceState, WatchStep};
use super::repo;
use super::source::{self, Source};
use crate::core::busy::Busy;
use crate::core::clock::unix_now;
use crate::core::db::Db;
use crate::core::error::{AppError, AppResult};
use crate::core::event_bus::{DomainEvent, DownloadSource, EventBus};
use crate::core::source_tool::{Outcome, Step, Why, Windows};
use crate::core::{magnet, net, shell};

/// The list or the state of its source is another one: ask again.
const CHANGED_EVENT: &str = "vanta://watch-catalog-changed";
/// As a run goes on; `null` at its end.
const TOOL_EVENT: &str = "vanta://watch-catalog-tool";
/// A cover has come, or there is none.
const COVER_EVENT: &str = "vanta://watch-catalog-cover";

const MAX_COVERS: usize = 60;

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct CoverCame<'a> {
    id: &'a str,
    cover_path: Option<&'a str>,
}

/// Cheap `Clone` handle; all clones share state.
#[derive(Clone)]
pub struct WatchCatalog {
    app: AppHandle,
    db: Db,
    bus: EventBus,
    covers: Covers,
    source: Arc<Source<Windows>>,
}

impl WatchCatalog {
    /// `source_dir`: where the program and its database are kept.
    pub fn new(app: AppHandle, db: Db, bus: EventBus, images_dir: PathBuf, source_dir: PathBuf) -> AppResult<Self> {
        let http = net::client(concat!("VantaDeck/", env!("CARGO_PKG_VERSION")))?;
        let (window, page) = (app.clone(), app.clone());
        let covers = Covers::new(db.clone(), http, images_dir, Box::new(move |id, cover_path| shell::emit_to_main(&window, COVER_EVENT, CoverCame { id, cover_path })));
        let tell = move |step: Option<Step>| shell::emit_to_main(&page, TOOL_EVENT, step.map(WatchStep::from));
        let source = Arc::new(source::open(db.clone(), source::machine(), source_dir, source::signed, Box::new(tell)));
        Ok(Self { app, db, bus, covers, source })
    }

    pub async fn state(&self) -> AppResult<WatchSourceState> {
        let row = self.db.run(|c| repo::source_row(c)).await?;
        Ok(WatchSourceState {
            connected: self.source.connected().await?,
            step: self.source.step().map(Into::into),
            ready: row.first_read_at.is_some(),
            last_error: row.last_error,
            last_error_code: row.last_error_code,
        })
    }

    pub async fn page_opened(&self) -> AppResult<WatchSourceState> {
        if self.source.page_opened().await? {
            let catalog = self.clone();
            tauri::async_runtime::spawn(async move { catalog.run(Why::Page).await });
        }
        self.state().await
    }

    pub async fn refresh(&self) -> WatchRefresh {
        self.run(Why::User).await.into()
    }

    async fn run(&self, why: Why) -> Outcome {
        let outcome = self.source.run(why).await;
        self.after_run();
        outcome
    }

    fn after_run(&self) {
        shell::emit_to_main(&self.app, CHANGED_EVENT, ());
        let covers = self.covers.clone();
        tauri::async_runtime::spawn(async move {
            if let Err(err) = covers.sweep().await {
                tracing::warn!(error = %err, "covers nobody needs are still there");
            }
        });
    }

    pub fn follow_the_day(&self, busy: Busy, may_ask: fn(&AppHandle) -> bool) {
        let (app, catalog) = (self.app.clone(), self.clone());
        self.source.follow_the_day(busy, move || may_ask(&app), move || catalog.after_run());
    }

    /// The app ends: the program must not outlive it.
    pub fn close(&self) {
        self.source.close();
    }

    pub async fn list(&self) -> AppResult<Vec<WatchEntry>> {
        self.db.run(|c| repo::list(c, unix_now())).await
    }

    pub async fn detail(&self, id: String) -> AppResult<WatchDetail> {
        self.db.run(move |c| repo::detail(c, &id)).await
    }

    pub async fn covers(&self, ids: Vec<String>) -> AppResult<()> {
        if ids.len() > MAX_COVERS {
            return Err(AppError::InvalidInput(format!("En fazla {MAX_COVERS} afiş birden istenebilir")));
        }
        self.covers.show(ids);
        Ok(())
    }

    pub async fn download(&self, id: String, season: Option<u32>, episode: Option<u32>) -> AppResult<()> {
        let (link, title) = self.db.run(move |c| repo::download(c, &id, season, episode)).await?;
        self.bus.publish(DomainEvent::DownloadRequested { source: DownloadSource::Magnet(magnet::parse(&link)?), title });
        Ok(())
    }
}
