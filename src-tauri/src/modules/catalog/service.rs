//! Orchestration of the catalog module: adding and refreshing sources
//! (network → parse → one transaction), when the catalog's own source is
//! read (`tool`), the local search, sending an entry
//! to the torrent client and opening its links. Parsing, cleaning, matching
//! and SQL live in their own files. A source behind Cloudflare's browser
//! check falls back to an isolated verification window (`browser_fetch`).

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use tauri::{AppHandle, Emitter};
use tokio::sync::Mutex;

use super::browser_fetch::{self, BrowserFetcher};
use super::covers::Covers;
use super::model::{
    CatalogPage, CatalogQuery, CatalogRefreshProgress, CatalogRefreshReport, CatalogSource, CoverResolved, DEFAULT_PAGE_SIZE,
    MAX_COVER_TITLES, MAX_PAGE_SIZE,
};
use super::parse::{self, ParsedCatalog};
use super::repo::{self, Prepared, SourceRow};
use super::suggested::{self, SuggestedCatalog};
use super::tool::model::{CatalogToolState, ToolStep};
use super::tool::{Outcome, Tool, Why, Windows};
use crate::core::busy::{Busy, BusyKind};
use crate::core::clock::unix_now;
use crate::core::db::Db;
use crate::core::error::{AppError, AppResult};
use crate::core::event_bus::{DomainEvent, DownloadSource, EventBus};
use crate::core::magnet;
use crate::core::net::{self, Fetched, NetError, Validators};
use crate::core::title::normalize_title;

/// Pushed to every window when sources or entries change.
pub const CATALOG_CHANGED_EVENT: &str = "vanta://catalog-changed";
/// Pushed as a refresh moves from one source to the next.
pub const CATALOG_REFRESH_EVENT: &str = "vanta://catalog-refresh-progress";
/// Pushed as a run of the catalog's own source goes on; `null` at its end. To
/// whoever listens now: a page that opens later asks for the state itself.
pub const CATALOG_TOOL_EVENT: &str = "vanta://catalog-tool";

/// How soon after the start, and how often, it is seen whether the daily run is due.
const FIRST_CHECK: Duration = Duration::from_secs(2 * 60);
const CHECK_EVERY: Duration = Duration::from_secs(10 * 60);

/// Whether the user lets Vanta Deck look for updates by itself.
pub type MayAsk = fn(&AppHandle) -> bool;

/// Catalogs can be large: up to this much JSON per source (either path).
const MAX_CATALOG_BYTES: usize = browser_fetch::MAX_CATALOG_BYTES as usize;
/// …and this long to arrive.
const CATALOG_TIMEOUT: Duration = Duration::from_secs(120);
const MAX_URL_CHARS: usize = 2_048;
const MAX_ERROR_CHARS: usize = 200;
const MAX_QUERY_CHARS: usize = 200;
const MAX_PAGE: u32 = 10_000;

/// Cheap `Clone` handle; all clones share state.
#[derive(Clone)]
pub struct Catalog {
    inner: Arc<Inner>,
}

struct Inner {
    app: AppHandle,
    db: Db,
    bus: EventBus,
    http: reqwest::Client,
    covers: Covers,
    /// The Cloudflare fallback (one verification window at a time).
    browser: BrowserFetcher,
    /// One add or refresh of a JSON catalog at a time.
    busy: Mutex<()>,
    /// The catalog's own source. It has its own turn: the first run takes minutes.
    tool: Arc<Tool<Windows>>,
}

impl Catalog {
    /// `tool_dir`: where the tool and its database are kept.
    pub fn new(app: AppHandle, db: Db, bus: EventBus, images_dir: PathBuf, browser: BrowserFetcher, tool_dir: PathBuf) -> AppResult<Self> {
        let http = net::client(concat!("VantaDeck/", env!("CARGO_PKG_VERSION")))?;
        let covers = Covers::new(app.clone(), db.clone(), http.clone(), images_dir);
        let window = app.clone();
        let tell = move |step: Option<ToolStep>| {
            if let Err(err) = window.emit(CATALOG_TOOL_EVENT, step) {
                tracing::warn!(error = %err, "could not emit catalog-tool");
            }
        };
        let tool = Arc::new(Tool::open(db.clone(), tool_dir, Box::new(tell))?);
        Ok(Self { inner: Arc::new(Inner { app, db, bus, http, covers, browser, busy: Mutex::new(()), tool }) })
    }

    fn db(&self) -> &Db {
        &self.inner.db
    }

    fn changed(&self) {
        if let Err(err) = self.inner.app.emit(CATALOG_CHANGED_EVENT, ()) {
            tracing::warn!(error = %err, "could not emit catalog-changed");
        }
    }

    /// Brings entries an older version of the app stored up to today's title
    /// cleaning: once per source, in the background (a "not modified" refresh
    /// would never touch them).
    pub fn reclean_in_background(&self) {
        let catalog = self.clone();
        tauri::async_runtime::spawn(async move {
            if let Err(err) = catalog.reclean().await {
                tracing::warn!(error = %err, "could not clean the stored catalog titles again");
            }
        });
    }

    async fn reclean(&self) -> AppResult<()> {
        let ids = self.db().run(|c| repo::sources_to_reclean(c)).await?;
        if ids.is_empty() {
            return Ok(());
        }
        let _one_at_a_time = self.inner.busy.lock().await;
        for id in ids {
            let stored = self.db().run(move |c| repo::stored_titles(c, id)).await?;
            let changed = tauri::async_runtime::spawn_blocking(move || repo::reclean(stored)).await?;
            tracing::info!(source_id = id, titles = changed.len(), "catalog titles cleaned again");
            self.db().run(move |c| repo::store_recleaned(c, id, &changed)).await?;
        }
        self.changed();
        Ok(())
    }

    pub async fn tool_state(&self) -> AppResult<CatalogToolState> {
        self.inner.tool.state().await
    }

    /// The catalog's page is open: the first reading begins (or goes on where
    /// it was cut short).
    pub async fn page_opened(&self) -> AppResult<CatalogToolState> {
        if self.inner.tool.page_opened().await? {
            self.run_tool_in_background(Why::Page);
        }
        self.tool_state().await
    }

    fn run_tool_in_background(&self, why: Why) {
        let catalog = self.clone();
        tauri::async_runtime::spawn(async move { catalog.run_tool(why).await });
    }

    async fn run_tool(&self, why: Why) -> Outcome {
        let outcome = self.inner.tool.run(why).await;
        self.changed();
        outcome
    }

    /// Runs the tool once a day, not while a game runs. As long as the app
    /// lives, also in the tray.
    pub fn follow_the_day(&self, busy: Busy, may_ask: MayAsk) {
        let catalog = self.clone();
        tauri::async_runtime::spawn(async move {
            tokio::time::sleep(FIRST_CHECK).await;
            loop {
                let playing = || busy.current().iter().any(|item| item.kind == BusyKind::Game);
                match catalog.inner.tool.due().await {
                    Ok(true) if !playing() => {
                        catalog.run_tool(Why::Daily { may_ask: may_ask(&catalog.inner.app) }).await;
                    }
                    Ok(_) => {}
                    Err(err) => tracing::warn!(error = %err, "could not see whether the catalog's daily run is due"),
                }
                tokio::time::sleep(CHECK_EVERY).await;
            }
        });
    }

    pub async fn forget_switched_off(&self) -> AppResult<()> {
        self.db().run(|c| repo::forget_switched_off(c)).await
    }

    /// The app ends: the tool must not outlive it, or an update's installer
    /// finds its file in use.
    pub fn close(&self) {
        self.inner.tool.close();
    }

    /// The suggested catalogs, read from their fixed address (`suggested::LIST_URL`) now.
    pub async fn suggested(&self) -> AppResult<Vec<SuggestedCatalog>> {
        let fetched = net::fetch(&self.inner.http, suggested::LIST_URL, suggested::MAX_LIST_BYTES, &Validators::default()).await?;
        let body = fetched.body.ok_or_else(|| AppError::Remote("Sunucu boş yanıt verdi".into()))?;
        suggested::parse(&body)
    }

    pub async fn sources(&self) -> AppResult<Vec<CatalogSource>> {
        self.db().run(|c| repo::sources(c)).await
    }

    /// Downloads `url` once, checks it is a catalog with at least one usable
    /// entry, and stores the source and its entries together, switched on or off.
    pub async fn add_source(&self, url: String, enabled: bool) -> AppResult<CatalogSource> {
        let url = net::parse_https_url(&url)?.to_string();
        if url.chars().count() > MAX_URL_CHARS {
            return Err(AppError::InvalidInput("Adres çok uzun".into()));
        }
        let _one_at_a_time = self.inner.busy.lock().await;
        let checked = url.clone();
        if self.db().run(move |c| repo::source_exists(c, &checked)).await? {
            return Err(AppError::Conflict("Bu katalog zaten ekli".into()));
        }
        let fetched = self.fetch_catalog(&url, &Validators::default()).await?;
        let body = fetched.body.ok_or_else(|| AppError::Remote("Sunucu boş yanıt verdi".into()))?;
        let (parsed, items) = read(body).await?;
        let name = name_of(&parsed, &url);
        let id = self
            .db()
            .run(move |c| repo::insert_source(c, repo::NewSource { url: &url, name: &name, enabled }, &items, fetched.etag.as_deref(), fetched.last_modified.as_deref(), unix_now()))
            .await?;
        self.changed();
        self.db().run(move |c| repo::source(c, id)).await
    }

    pub async fn remove_source(&self, id: i64) -> AppResult<()> {
        self.db().run(move |c| repo::delete_source(c, id)).await?;
        self.changed();
        Ok(())
    }

    /// Switching the catalog's own source off ends its run, too.
    pub async fn toggle_source(&self, id: i64, enabled: bool) -> AppResult<CatalogSource> {
        let source = self
            .db()
            .run(move |c| {
                repo::set_enabled(c, id, enabled)?;
                repo::source(c, id)
            })
            .await?;
        if id == self.inner.tool.source_id() {
            if !enabled {
                self.inner.tool.stop();
            } else if self.inner.tool.page_opened().await? {
                self.run_tool_in_background(Why::Page);
            }
        }
        self.changed();
        Ok(source)
    }

    /// Refreshes `only` (even when switched off), or every enabled source in
    /// turn, the catalog's own one beside them. A failing source records its
    /// error and does not stop the rest.
    pub async fn refresh(&self, only: Option<i64>) -> AppResult<CatalogRefreshReport> {
        let tool = self.inner.tool.source_id();
        let of_tool = async { if only.is_none_or(|id| id == tool) { Some(self.run_tool(Why::User).await) } else { None } };
        let of_json = async { if only == Some(tool) { Ok(CatalogRefreshReport::default()) } else { self.refresh_json(only).await } };
        let (outcome, report) = tokio::join!(of_tool, of_json);
        let mut report = report?;
        match outcome {
            Some(Outcome::Updated(added)) => {
                report.updated += 1;
                report.added += added;
            }
            Some(Outcome::Unchanged) => report.unchanged += 1,
            Some(Outcome::Failed) => report.failed += 1,
            None | Some(Outcome::Stopped) => return Ok(report),
        }
        report.sources += 1;
        Ok(report)
    }

    async fn refresh_json(&self, only: Option<i64>) -> AppResult<CatalogRefreshReport> {
        let _one_at_a_time = self.inner.busy.lock().await;
        let rows = self.db().run(move |c| repo::source_rows(c, only)).await?;
        if only.is_some() && rows.is_empty() {
            return Err(AppError::NotFound("Katalog kaynağı".into()));
        }
        let mut report = CatalogRefreshReport::default();
        let total = u32::try_from(rows.len()).unwrap_or(u32::MAX);
        for row in rows {
            report.sources += 1;
            let progress = CatalogRefreshProgress { index: report.sources, total, name: row.name.clone() };
            if let Err(err) = self.inner.app.emit(CATALOG_REFRESH_EVENT, progress) {
                tracing::warn!(error = %err, "could not emit catalog-refresh-progress");
            }
            match self.refresh_one(&row).await {
                Ok(Some(added)) => {
                    report.updated += 1;
                    report.added += added;
                }
                Ok(None) => report.unchanged += 1,
                Err(err) => {
                    report.failed += 1;
                    tracing::info!(source_id = row.id, error = %err, "catalog refresh failed");
                    let message: String = err.to_string().chars().take(MAX_ERROR_CHARS).collect();
                    let code = err.code();
                    let id = row.id;
                    if let Err(err) = self.db().run(move |c| repo::set_error(c, id, &message, code.as_ref(), unix_now())).await {
                        tracing::warn!(error = %err, "could not record a catalog error");
                    }
                }
            }
        }
        self.changed();
        Ok(report)
    }

    /// How many entries are new when the catalog changed and was stored
    /// again; `None` = not modified.
    async fn refresh_one(&self, row: &SourceRow) -> AppResult<Option<u32>> {
        let validators = Validators { etag: row.etag.clone(), last_modified: row.last_modified.clone() };
        let fetched = self.fetch_catalog(&row.url, &validators).await?;
        let id = row.id;
        let Some(body) = fetched.body else {
            let etag = fetched.etag.or_else(|| row.etag.clone());
            let modified = fetched.last_modified.or_else(|| row.last_modified.clone());
            self.db().run(move |c| repo::set_not_modified(c, id, etag.as_deref(), modified.as_deref(), unix_now())).await?;
            return Ok(None);
        };
        let (parsed, items) = read(body).await?;
        let name = name_of(&parsed, &row.url);
        let added = self
            .db()
            .run(move |c| repo::replace_items(c, id, &name, &items, fetched.etag.as_deref(), fetched.last_modified.as_deref(), unix_now()))
            .await?;
        Ok(Some(added))
    }

    /// The catalog at `url`: directly, or — when Cloudflare answers with its
    /// browser check — through the isolated verification window (no
    /// validators there: the answer is always the full document).
    async fn fetch_catalog(&self, url: &str, validators: &Validators) -> AppResult<Fetched> {
        match net::fetch_within(&self.inner.http, url, MAX_CATALOG_BYTES, validators, CATALOG_TIMEOUT).await {
            Err(AppError::Net(NetError::CloudflareChallenge)) => {
                let body = self.inner.browser.fetch(url).await?;
                Ok(Fetched { body: Some(body), etag: None, last_modified: None })
            }
            other => other,
        }
    }

    /// One page of the local search, each card marked with its library status.
    pub async fn query(&self, mut q: CatalogQuery) -> AppResult<CatalogPage> {
        q.query = q.query.chars().take(MAX_QUERY_CHARS).collect();
        q.page = q.page.clamp(1, MAX_PAGE);
        q.limit = if q.limit == 0 { DEFAULT_PAGE_SIZE } else { q.limit.min(MAX_PAGE_SIZE) };
        self.db()
            .run(move |c| {
                let fts = repo::fts_query(&q.query);
                let offset = (q.page - 1).saturating_mul(q.limit);
                let (mut items, total) = repo::query(c, &q, fts.as_deref(), offset, q.limit, unix_now())?;
                repo::mark_library(&mut items, &repo::library(c)?);
                Ok(CatalogPage { items, total, page: q.page, limit: q.limit })
            })
            .await
    }

    /// Covers of the cards on screen (clean titles from the top, at most one
    /// page): the known ones now, the rest as `vanta://catalog-covers-updated`
    /// events. What was asked for before and has not begun is let go.
    pub async fn resolve_covers(&self, titles: Vec<String>) -> AppResult<Vec<CoverResolved>> {
        if titles.len() > MAX_COVER_TITLES {
            return Err(AppError::InvalidInput(format!("En fazla {MAX_COVER_TITLES} kapak birden istenebilir")));
        }
        let mut keys: Vec<String> = Vec::new();
        for title in titles {
            let key = normalize_title(&title.chars().take(MAX_QUERY_CHARS).collect::<String>());
            if !key.is_empty() && !keys.contains(&key) {
                keys.push(key);
            }
        }
        self.inner.covers.resolve(keys).await
    }

    /// Asks the torrent client (through the event bus) to preview the
    /// entry's magnet. Only the id came from the webview.
    pub async fn download(&self, id: i64) -> AppResult<()> {
        let (title, link) = self.db().run(move |c| repo::download_source(c, id)).await?;
        let link = link.ok_or_else(|| AppError::InvalidInput("Bu kayıtta magnet bağlantısı yok".into()))?;
        self.inner.bus.publish(DomainEvent::DownloadRequested { source: DownloadSource::Magnet(magnet::parse(&link)?), title });
        Ok(())
    }

    /// Opens the entry's `index`-th `https` link in the browser.
    pub async fn open_link(&self, id: i64, index: u32) -> AppResult<()> {
        let index = usize::try_from(index).map_err(|_| AppError::NotFound("Bağlantı".into()))?;
        let link = self.db().run(move |c| repo::direct_link(c, id, index)).await?;
        let url = net::parse_https_url(&link)?.to_string();
        tauri::async_runtime::spawn_blocking(move || {
            tauri_plugin_opener::open_url(url, None::<&str>).map_err(|e| AppError::Remote(format!("Bağlantı açılamadı: {e}")))
        })
        .await??;
        Ok(())
    }
}

/// Parses and cleans a downloaded catalog off the async workers. A
/// catalog without a single usable entry is refused.
async fn read(body: Vec<u8>) -> AppResult<(ParsedCatalog, Vec<Prepared>)> {
    tauri::async_runtime::spawn_blocking(move || {
        let mut parsed = parse::parse(&body)?;
        if parsed.entries.is_empty() {
            return Err(AppError::InvalidInput("Katalogda indirme bağlantısı olan bir kayıt yok".into()));
        }
        let items = repo::prepare(std::mem::take(&mut parsed.entries));
        Ok((parsed, items))
    })
    .await?
}

/// The catalog's own name, or its host when it has none.
fn name_of(parsed: &ParsedCatalog, url: &str) -> String {
    if !parsed.name.is_empty() {
        return parsed.name.clone();
    }
    reqwest::Url::parse(url).ok().and_then(|u| u.host_str().map(str::to_owned)).unwrap_or_else(|| url.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_catalog_without_a_name_is_named_after_its_host() {
        let parsed = ParsedCatalog { name: String::new(), entries: vec![], skipped: 0 };
        assert_eq!(name_of(&parsed, "https://cdn.example.com/hydra/games.json"), "cdn.example.com");
        let named = ParsedCatalog { name: "Example".into(), ..parsed };
        assert_eq!(name_of(&named, "https://cdn.example.com/x.json"), "Example");
    }

    #[tokio::test]
    async fn an_empty_catalog_is_refused_and_a_full_one_is_prepared() -> AppResult<()> {
        assert!(read(br#"{"name":"x","downloads":[{"title":"no link","uris":[]}]}"#.to_vec()).await.is_err());
        let body = br#"{"downloads":[{"title":"Stardew Valley v1.6.8 [GOG]","uris":["magnet:?xt=urn:btih:0123456789abcdef0123456789abcdef01234567"]}]}"#;
        let (parsed, items) = read(body.to_vec()).await?;
        assert!(parsed.entries.is_empty(), "entries moved into the prepared list");
        assert_eq!(items.len(), 1);
        assert_eq!((items[0].clean_title.as_str(), items[0].cover_key.as_str()), ("Stardew Valley", "stardew valley"));
        assert_eq!(items[0].version_hint.as_deref(), Some("v1.6.8"));
        Ok(())
    }
}
