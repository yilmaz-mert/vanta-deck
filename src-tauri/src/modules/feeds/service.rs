//! Orchestration of the feeds module: subscriptions, refreshing, pictures,
//! reading state. The network and file work happens here; parsing, matching
//! and SQL live in their own files.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use tauri::{AppHandle, Emitter};
use tokio::sync::{Mutex, Notify};

use super::filter::{self, MIN_KEY_CHARS, Matcher};
use super::images;
use super::pages::{self, PageCache, PageKey};
use super::model::{
    Feed, FeedItem, FeedSettings, INTERVALS, ItemFilter, ItemPage, MAX_BLOCKED, MAX_TERM_CHARS, RefreshReport,
};
use super::parse::{self, ParsedFeed};
use super::search::{self, RemoteResults};
use super::repo::{self, FeedRow, KEEP_ITEMS};
use crate::core::clock::unix_now;
use crate::core::db::Db;
use crate::core::error::{AppError, AppResult};
use crate::core::event_bus::{DomainEvent, DownloadSource, EventBus};
use crate::core::magnet;
use crate::core::title::normalize_title;
use crate::core::net::{self, Validators};

/// Pushed to every window whenever sources or items change.
pub const FEEDS_CHANGED_EVENT: &str = "vanta://feeds-changed";
/// A card's cover finished downloading: `{ id, imagePath }` for a result id.
pub const COVER_READY_EVENT: &str = "vanta://feed-cover-ready";

const MAX_FEED_BYTES: usize = 5 * 1024 * 1024;
const MAX_IMAGE_BYTES: usize = 2 * 1024 * 1024;
/// Pictures fetched per source per refresh.
const IMAGES_PER_REFRESH: u32 = 20;
/// The scheduler looks at the clock this often.
const TICK: Duration = Duration::from_secs(60);
/// First automatic refresh after start-up.
const FIRST_REFRESH_DELAY: Duration = Duration::from_secs(20);
const MAX_ERROR_CHARS: usize = 200;
/// Source-search covers downloaded in parallel.
const COVER_DOWNLOADS_AT_ONCE: usize = 5;
/// Covers of the page after the one on screen that are fetched ahead.
const PREFETCH_COVERS: usize = 12;

#[derive(Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct CoverReady {
    id: i64,
    image_path: String,
}

/// Cheap `Clone` handle; all clones share state.
#[derive(Clone)]
pub struct Feeds {
    inner: Arc<Inner>,
}

struct Inner {
    app: AppHandle,
    db: Db,
    bus: EventBus,
    http: reqwest::Client,
    images_dir: PathBuf,
    /// One refresh at a time; a second caller waits for the first.
    refreshing: Mutex<()>,
    /// Woken when the settings change, so a new interval applies at once.
    wake: Notify,
    /// The latest "search the source" results: in memory only, never stored.
    remote: std::sync::Mutex<RemoteResults>,
    /// One search or page request at a time.
    searching: Mutex<()>,
    /// `$APPDATA/feed-search-cache/`: covers of searches and live pages, at
    /// most [`pages::MAX_COVER_FILES`] (least recently used go first).
    search_cache_dir: PathBuf,
    /// The last few live listing pages, in memory only.
    pages: std::sync::Mutex<PageCache<(FeedItem, search::Remote)>>,
    /// Bumped by every answer: covers still downloading for an older one stop.
    cover_generation: std::sync::atomic::AtomicU64,
}

impl Feeds {
    pub fn new(app: AppHandle, db: Db, bus: EventBus, images_dir: PathBuf, search_cache_dir: PathBuf) -> AppResult<Self> {
        let http = net::client(concat!("VantaDeck/", env!("CARGO_PKG_VERSION")))?;
        Ok(Self { inner: Arc::new(Inner { app, db, bus, http, images_dir, refreshing: Mutex::new(()), wake: Notify::new(), remote: Default::default(), searching: Mutex::new(()), search_cache_dir, pages: std::sync::Mutex::new(PageCache::new(pages::PAGE_CACHE, pages::PAGE_TTL)), cover_generation: Default::default() }) })
    }

    fn db(&self) -> &Db {
        &self.inner.db
    }

    fn pages(&self) -> std::sync::MutexGuard<'_, PageCache<(FeedItem, search::Remote)>> {
        self.inner.pages.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    fn changed(&self) {
        self.pages().clear(); // sources or items changed: fetched pages may be stale
        if let Err(err) = self.inner.app.emit(FEEDS_CHANGED_EVENT, ()) {
            tracing::warn!(error = %err, "could not emit feeds-changed");
        }
    }

    // ── Reading ──────────────────────────────────────────────────────────

    pub async fn list(&self) -> AppResult<Vec<Feed>> {
        self.db().run(|c| repo::feeds(c)).await
    }

    pub async fn items(&self, filter: ItemFilter) -> AppResult<ItemPage> {
        self.db()
            .run(move |c| {
                let settings = repo::settings(c)?;
                let matcher = Matcher::new(&repo::library_titles(c)?, &settings.blocked);
                let rows = repo::items(c, filter.feed_id)?;
                Ok(filter::select_page(rows, &matcher, &filter))
            })
            .await
    }

    pub async fn settings(&self) -> AppResult<FeedSettings> {
        self.db().run(|c| repo::settings(c)).await
    }

    pub async fn set_settings(&self, settings: FeedSettings) -> AppResult<FeedSettings> {
        let settings = validated(settings)?;
        let stored = settings.clone();
        self.db().run(move |c| repo::set_settings(c, &stored)).await?;
        self.inner.wake.notify_one();
        self.changed();
        Ok(settings)
    }

    // ── Subscriptions ────────────────────────────────────────────────────

    /// Fetches `url` once to make sure it is a feed, then subscribes.
    pub async fn add(&self, url: String, search_template: Option<String>) -> AppResult<Feed> {
        let url = net::parse_https_url(&url)?.to_string();
        let template = match search_template {
            Some(raw) => search::validated_template(&url, &raw)?,
            None => None,
        };
        let fetched = net::fetch(&self.inner.http, &url, MAX_FEED_BYTES, &Validators::default()).await?;
        let body = fetched.body.ok_or_else(|| AppError::Remote("Sunucu boş yanıt verdi".into()))?;
        let parsed = blocking_parse(body).await?;
        let title = if parsed.title.is_empty() { host_of(&url) } else { parsed.title.clone() };
        let (stored_url, stored_title) = (url.clone(), title.clone());
        let id = self.db().run(move |c| repo::insert_feed(c, &stored_url, &stored_title, template.as_deref(), unix_now())).await?;
        let row = FeedRow { id, url, etag: None, last_modified: None };
        if let Err(err) = self.ingest(&row, parsed, fetched.etag, fetched.last_modified).await {
            // A source that could not be stored must not linger half-added.
            if let Err(undo) = self.db().run(move |c| repo::delete_feed(c, id)).await {
                tracing::warn!(error = %undo, "could not undo a failed feed add");
            }
            return Err(err);
        }
        self.top_up_stored(&row).await;
        self.changed();
        // Pictures arrive afterwards so adding a source does not wait for them.
        let feeds = self.clone();
        tauri::async_runtime::spawn(async move {
            feeds.fetch_images(id).await;
            feeds.changed();
        });
        self.db().run(move |c| repo::feeds(c)?.into_iter().find(|f| f.id == id).ok_or_else(|| AppError::NotFound("Haber kaynağı".into()))).await
    }

    /// Sets (or, when blank, clears) the address that searches this source's own site.
    pub async fn set_search_template(&self, id: i64, raw: String) -> AppResult<Feed> {
        self.db()
            .run(move |c| {
                let template = search::validated_template(&repo::feed_url(c, id)?, &raw)?;
                repo::set_search_template(c, id, template.as_deref())?;
                repo::feeds(c)?.into_iter().find(|f| f.id == id).ok_or_else(|| AppError::NotFound("Haber kaynağı".into()))
            })
            .await
            .inspect(|_| self.changed())
    }

    /// Searches the sources that have a search address (or just `feed_id`)
    /// through their own site. The answer goes through the same parser and the
    /// same hiding rules as the stored list, is ranked by relevance and kept
    /// only in memory. The cards come back at once; their covers follow as
    /// `vanta://feed-cover-ready` events.
    pub async fn search_remote(&self, query: String, feed_id: Option<i64>) -> AppResult<Vec<FeedItem>> {
        let query = search::clean_query(&query)?;
        let _one_at_a_time = self.inner.searching.lock().await;
        let (sources, matcher) = self
            .db()
            .run(move |c| {
                let settings = repo::settings(c)?;
                let matcher = Matcher::new(&repo::library_titles(c)?, &settings.blocked);
                Ok((repo::searchable(c, feed_id)?, matcher))
            })
            .await?;
        if sources.is_empty() {
            return Err(AppError::InvalidInput("Aranabilecek bir kaynak yok; Ayarlar > Repack Oyunlar'da kaynağa arama adresi ekleyin".into()));
        }
        let mut found = Vec::new();
        let mut last_error = None;
        for (id, title, feed_url, template) in sources {
            match self.search_one(&query, id, &title, &feed_url, &template, &matcher).await {
                Ok(mut cards) => found.append(&mut cards),
                Err(err) => {
                    tracing::info!(feed_id = id, error = %err, "source search failed");
                    last_error = Some(err);
                }
            }
        }
        if found.is_empty()
            && let Some(err) = last_error
        {
            return Err(err);
        }
        Ok(self.publish(search::ranked(found, &query)))
    }

    /// One source: the query exactly as typed, so a server that sorts by
    /// relevance keeps its own order.
    async fn search_one(
        &self,
        query: &str,
        id: i64,
        title: &str,
        feed_url: &str,
        template: &str,
        matcher: &Matcher,
    ) -> AppResult<Vec<(FeedItem, search::Remote)>> {
        let client = source_client(feed_url)?;
        let parsed = self.fetch_answer(&client, template, query).await?;
        Ok(search::cards(parsed, id, title, matcher))
    }

    /// Page `page` (2 to 50) of the sources' own listing (all sources when
    /// `feed_id` is `None`): fetched live, never stored. Exactly
    /// [`pages::PAGE_SIZE`] downloadable cards (fewer only where the listing
    /// ends), none of them on page 1 or an earlier page: the page is a slice of
    /// the deduplicated live stream (`pages`). Cards come back at once with the
    /// covers already cached; the rest follow as events, and the next page is
    /// fetched ahead.
    pub async fn fetch_page(&self, feed_id: Option<i64>, page: u32) -> AppResult<Vec<FeedItem>> {
        search::check_page(page)?;
        let _one_at_a_time = self.inner.searching.lock().await;
        let (sources, matcher, shown) = self
            .db()
            .run(move |c| {
                let settings = repo::settings(c)?;
                let matcher = Matcher::new(&repo::library_titles(c)?, &settings.blocked);
                let sources: Vec<Feed> = repo::feeds(c)?.into_iter().filter(|f| feed_id.is_none_or(|id| id == f.id)).collect();
                let shown = first_page_keys(c, feed_id, &matcher)?;
                Ok((sources, matcher, shown))
            })
            .await?;
        if sources.is_empty() {
            return Err(AppError::NotFound("Haber kaynağı".into()));
        }
        let (sources, matcher, shown) = (Arc::new(sources), Arc::new(matcher), Arc::new(shown));
        let stream = self.stream(&sources, &matcher, feed_id, &shown, pages::needed_for(page)).await?;
        let list = pages::slice_page(&stream, page);
        self.prefetch(sources, matcher, shown, feed_id, page);
        Ok(self.publish(list))
    }

    /// The live listing after page 1 until it holds `need` cards (or the
    /// listing ends): source pages 1, 2, 3… in order, without what page 1
    /// shows and without repeats. A failing first source page is an error;
    /// a later one ends the listing.
    async fn stream(
        &self,
        sources: &[Feed],
        matcher: &Matcher,
        feed_id: Option<i64>,
        shown: &HashSet<(i64, String)>,
        need: usize,
    ) -> AppResult<Vec<(FeedItem, search::Remote)>> {
        let mut seen = shown.clone();
        let mut stream = Vec::new();
        let mut empty_in_a_row = 0;
        for number in 1..=search::MAX_PAGE {
            if stream.len() >= need {
                break;
            }
            let cards = match self.page_base(sources, matcher, (feed_id, number)).await {
                Ok(cards) => cards,
                Err(err) if number == 1 => return Err(err),
                Err(err) => {
                    tracing::debug!(page = number, error = %err, "the listing ends here");
                    break;
                }
            };
            let before = stream.len();
            pages::extend_unique(&mut stream, &mut seen, &cards, |(item, remote)| (item.feed_id, remote.guid.clone()));
            // Pages with nothing new (only sticky posts or repeats) three times running: the listing is over.
            empty_in_a_row = if stream.len() == before { empty_in_a_row + 1 } else { 0 };
            if empty_in_a_row >= 3 {
                break;
            }
        }
        Ok(stream)
    }

    /// One source page as cards (downloadable, not hidden), from the page
    /// cache or the sources. A source that fails is left out; all failing is an error.
    async fn page_base(&self, sources: &[Feed], matcher: &Matcher, key: PageKey) -> AppResult<Arc<Vec<(FeedItem, search::Remote)>>> {
        if let Some(hit) = self.pages().get(key, std::time::Instant::now()) {
            return Ok(hit);
        }
        let mut found = Vec::new();
        let mut last_error = None;
        for source in sources {
            match self.page_one(source, key.1, matcher).await {
                Ok(mut cards) => found.append(&mut cards),
                Err(err) => {
                    tracing::info!(feed_id = source.id, page = key.1, error = %err, "source page failed");
                    last_error = Some(err);
                }
            }
        }
        if found.is_empty()
            && let Some(err) = last_error
        {
            return Err(err);
        }
        Ok(self.pages().put(key, std::time::Instant::now(), found))
    }

    async fn page_one(&self, source: &Feed, page: u32, matcher: &Matcher) -> AppResult<Vec<(FeedItem, search::Remote)>> {
        let parsed = self.fetch_listing(&source.url, page).await?;
        Ok(search::cards(parsed, source.id, &source.title, matcher))
    }

    /// Source page `page` of a source's listing, parsed.
    async fn fetch_listing(&self, feed_url: &str, page: u32) -> AppResult<ParsedFeed> {
        let url = search::listing_url(feed_url, page)?;
        let client = source_client(feed_url)?;
        let fetched = net::fetch(&client, url.as_str(), MAX_FEED_BYTES, &Validators::default()).await?;
        let body = fetched.body.ok_or_else(|| AppError::Remote("Sunucu boş yanıt verdi".into()))?;
        blocking_parse(body).await
    }

    /// Quietly warms the cache with the source pages the next page needs and
    /// downloads that page's covers, so the next click opens at once.
    fn prefetch(&self, sources: Arc<Vec<Feed>>, matcher: Arc<Matcher>, shown: Arc<HashSet<(i64, String)>>, feed_id: Option<i64>, page: u32) {
        if page >= search::MAX_PAGE {
            return;
        }
        let feeds = self.clone();
        tauri::async_runtime::spawn(async move {
            let next = page + 1;
            let stream = match feeds.stream(&sources, &matcher, feed_id, &shown, pages::needed_for(next)).await {
                Ok(stream) => stream,
                Err(err) => {
                    tracing::debug!(page = next, error = %err, "prefetch stopped");
                    return;
                }
            };
            let jobs: Vec<_> = pages::slice_page(&stream, next)
                .into_iter()
                .take(PREFETCH_COVERS)
                .filter(|(_, r)| !r.image_candidates.is_empty() && feeds.cached_cover(&r.image_candidates).is_none())
                .map(|(_, r)| (None, r.image_candidates))
                .collect();
            feeds.download_covers(jobs, None).await;
        });
    }

    /// Numbers `cards` as the current results (older ones expire), gives each
    /// the cover that is already cached, and fetches the others in the background.
    fn publish(&self, mut cards: Vec<(FeedItem, search::Remote)>) -> Vec<FeedItem> {
        for (item, remote) in &mut cards {
            item.image_path = self.cached_cover(&remote.image_candidates);
        }
        let mut store = self.inner.remote.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let items = store.replace(cards);
        let jobs: Vec<(Option<i64>, Vec<String>)> = items
            .iter()
            .filter(|i| i.image_path.is_none())
            .filter_map(|i| store.get(i.id).ok().filter(|r| !r.image_candidates.is_empty()).map(|r| (Some(i.id), r.image_candidates.clone())))
            .collect();
        drop(store);
        let generation = self.inner.cover_generation.fetch_add(1, std::sync::atomic::Ordering::Relaxed) + 1;
        if !jobs.is_empty() {
            let feeds = self.clone();
            tauri::async_runtime::spawn(async move { feeds.download_covers(jobs, Some(generation)).await });
        }
        items
    }

    /// The cached file of the first candidate that has one (and marks it used).
    fn cached_cover(&self, candidates: &[String]) -> Option<String> {
        candidates.iter().find_map(|url| {
            let path = self.cover_path(url);
            path.is_file().then(|| {
                pages::touch(&path);
                path.to_string_lossy().into_owned()
            })
        })
    }

    fn cover_path(&self, url: &str) -> PathBuf {
        self.inner.search_cache_dir.join(format!("{}.jpg", images::file_stem(url)))
    }

    /// Downloads covers a few at a time into the cache folder (same size and
    /// decoding checks as stored pictures); for a result id the finished one
    /// is announced. A generation that is no longer current stops early.
    async fn download_covers(&self, jobs: Vec<(Option<i64>, Vec<String>)>, generation: Option<u64>) {
        if jobs.is_empty() {
            return;
        }
        if let Err(err) = tokio::fs::create_dir_all(&self.inner.search_cache_dir).await {
            tracing::warn!(error = %err, "could not create the search cover cache");
            return;
        }
        let permits = Arc::new(tokio::sync::Semaphore::new(COVER_DOWNLOADS_AT_ONCE));
        let mut tasks = tokio::task::JoinSet::new();
        for (id, candidates) in jobs {
            let (feeds, permits) = (self.clone(), permits.clone());
            tasks.spawn(async move {
                let _slot = permits.acquire().await.ok()?;
                if generation.is_some_and(|g| feeds.inner.cover_generation.load(std::sync::atomic::Ordering::Relaxed) != g) {
                    return None;
                }
                let path = match feeds.cached_cover(&candidates) {
                    Some(path) => path,
                    None => {
                        let (url, jpeg) = feeds.first_cover(&candidates).await?;
                        let file = feeds.cover_path(&url);
                        tokio::fs::write(&file, jpeg).await.ok()?;
                        file.to_string_lossy().into_owned()
                    }
                };
                if let Some(id) = id
                    && let Err(err) = feeds.inner.app.emit(COVER_READY_EVENT, CoverReady { id, image_path: path })
                {
                    tracing::warn!(error = %err, "could not emit feed-cover-ready");
                }
                Some(())
            });
        }
        while tasks.join_next().await.is_some() {}
        let dir = self.inner.search_cache_dir.clone();
        if let Err(err) = tauri::async_runtime::spawn_blocking(move || pages::prune_files(&dir, pages::MAX_COVER_FILES)).await {
            tracing::debug!(error = %err, "cover cache pruning failed");
        }
    }

    async fn fetch_answer(&self, client: &reqwest::Client, template: &str, words: &str) -> AppResult<ParsedFeed> {
        let url = search::expand(template, words)?;
        let fetched = net::fetch(client, url.as_str(), MAX_FEED_BYTES, &Validators::default()).await?;
        let body = fetched.body.ok_or_else(|| AppError::Remote("Sunucu boş yanıt verdi".into()))?;
        blocking_parse(body).await
    }

    /// The first candidate that downloads and decodes, with the address that worked.
    async fn first_cover(&self, candidates: &[String]) -> Option<(String, Vec<u8>)> {
        images::first_working(candidates, |url| async move { self.cover_jpeg(&url).await }).await
    }

    async fn cover_jpeg(&self, url: &str) -> AppResult<Vec<u8>> {
        let fetched = net::fetch_accepting(&self.inner.http, url, MAX_IMAGE_BYTES, &Validators::default(), Some(images::ACCEPT)).await?;
        let body = fetched.body.ok_or_else(|| AppError::Remote("Boş görsel yanıtı".into()))?;
        tauri::async_runtime::spawn_blocking(move || images::shrink(&body)).await?
    }

    /// Removes every search cover (start-up, and when the app closes).
    pub fn clear_search_cache(&self) {
        clear_dir(&self.inner.search_cache_dir);
    }

    pub async fn remove(&self, id: i64) -> AppResult<()> {
        let paths = self.db().run(move |c| repo::delete_feed(c, id)).await?;
        self.delete_images(&paths).await;
        let dir = self.inner.images_dir.join(id.to_string());
        if let Err(err) = tokio::fs::remove_dir_all(&dir).await
            && err.kind() != std::io::ErrorKind::NotFound
        {
            tracing::warn!(error = %err, "could not remove a source's pictures");
        }
        self.changed();
        Ok(())
    }

    // ── Opening ──────────────────────────────────────────────────────────

    /// Opens an item's page in the browser (the address stays in Rust).
    pub async fn open_item(&self, id: i64) -> AppResult<()> {
        if id < 0 {
            let page = self.remote_result(id)?.page_url.ok_or_else(|| AppError::NotFound("Haber bağlantısı".into()))?;
            return self.open_page(&page).await;
        }
        let url = self.db().run(move |c| repo::item_url(c, id)).await?;
        self.open_page(&url).await
    }

    async fn open_page(&self, url: &str) -> AppResult<()> {
        let url = net::parse_https_url(url)?.to_string();
        tauri::async_runtime::spawn_blocking(move || {
            tauri_plugin_opener::open_url(url, None::<&str>).map_err(|e| AppError::Remote(format!("Bağlantı açılamadı: {e}")))
        })
        .await??;
        Ok(())
    }

    fn remote_result(&self, id: i64) -> AppResult<search::Remote> {
        self.inner.remote.lock().unwrap_or_else(std::sync::PoisonError::into_inner).get(id).cloned()
    }

    /// Asks the torrent client (through the event bus) to preview the item's
    /// download. The webview sends only the id; the address stays here.
    pub async fn download(&self, id: i64) -> AppResult<()> {
        if id < 0 {
            let r = self.remote_result(id)?;
            self.inner.bus.publish(download_request(r.title, r.magnet.as_deref(), r.torrent_url.as_deref())?);
            return Ok(());
        }
        let (title, magnet, url) = self.db().run(move |c| repo::download_source(c, id)).await?;
        self.inner.bus.publish(download_request(title, magnet.as_deref(), url.as_deref())?);
        Ok(())
    }

    // ── Refreshing ───────────────────────────────────────────────────────

    /// Refreshes every source in turn. A failing source records its error and
    /// does not stop the others.
    pub async fn refresh_all(&self) -> RefreshReport {
        let _one_at_a_time = self.inner.refreshing.lock().await;
        let rows = match self.db().run(|c| repo::feed_rows(c)).await {
            Ok(rows) => rows,
            Err(err) => {
                tracing::warn!(error = %err, "could not list feeds");
                return RefreshReport::default();
            }
        };
        let mut report = RefreshReport::default();
        for row in rows {
            report.feeds += 1;
            match self.refresh_one(&row).await {
                Ok(new) => report.new_items += new,
                Err(err) => {
                    report.failed += 1;
                    tracing::info!(feed_id = row.id, error = %err, "feed refresh failed");
                    let message: String = err.to_string().chars().take(MAX_ERROR_CHARS).collect();
                    let id = row.id;
                    if let Err(err) = self.db().run(move |c| repo::set_error(c, id, &message, unix_now())).await {
                        tracing::warn!(error = %err, "could not record a feed error");
                    }
                }
            }
        }
        self.changed();
        report
    }

    async fn refresh_one(&self, row: &FeedRow) -> AppResult<u32> {
        let new_items = self.fetch_and_ingest(row).await? + self.top_up_stored(row).await;
        self.fetch_images(row.id).await;
        Ok(new_items)
    }

    /// When the stored list cannot fill page 1 with [`pages::PAGE_SIZE`]
    /// downloadable releases (e.g. 7 of the 10 newest posts have a link), the
    /// source's second page is stored too. Returns the new items; a failure
    /// only leaves page 1 short.
    async fn top_up_stored(&self, row: &FeedRow) -> u32 {
        let id = row.id;
        let stored = self
            .db()
            .run(move |c| {
                let settings = repo::settings(c)?;
                let matcher = Matcher::new(&repo::library_titles(c)?, &settings.blocked);
                Ok(filter::select_page(repo::items(c, Some(id))?, &matcher, &first_page_filter(Some(id))).total)
            })
            .await;
        match stored {
            Ok(total) if pages::first_page_short(total) => {}
            Ok(_) => return 0,
            Err(err) => {
                tracing::warn!(error = %err, "could not count stored releases");
                return 0;
            }
        }
        let added = async {
            let mut parsed = self.fetch_listing(&row.url, 2).await?;
            parse::newest_first(&mut parsed.items, KEEP_ITEMS as usize);
            let (new_items, stale) = self
                .db()
                .run(move |c| {
                    let new_items = repo::upsert_items(c, id, &parsed.items, unix_now())?;
                    Ok((new_items, repo::prune(c, id, KEEP_ITEMS)?))
                })
                .await?;
            self.delete_images(&stale).await;
            Ok::<_, AppError>(new_items)
        };
        added.await.unwrap_or_else(|err| {
            tracing::debug!(feed_id = id, error = %err, "second source page not stored");
            0
        })
    }

    async fn fetch_and_ingest(&self, row: &FeedRow) -> AppResult<u32> {
        let validators = Validators { etag: row.etag.clone(), last_modified: row.last_modified.clone() };
        let fetched = net::fetch(&self.inner.http, &row.url, MAX_FEED_BYTES, &validators).await?;
        let Some(body) = fetched.body else {
            let (id, etag, modified) = (row.id, fetched.etag.or_else(|| row.etag.clone()), fetched.last_modified.or_else(|| row.last_modified.clone()));
            self.db().run(move |c| repo::set_fetched(c, id, None, etag.as_deref(), modified.as_deref(), unix_now())).await?;
            return Ok(0);
        };
        let parsed = blocking_parse(body).await?;
        self.ingest(row, parsed, fetched.etag, fetched.last_modified).await
    }

    /// Stores a parsed feed, trims the old items and fetches new pictures.
    async fn ingest(&self, row: &FeedRow, parsed: ParsedFeed, etag: Option<String>, modified: Option<String>) -> AppResult<u32> {
        let id = row.id;
        let title = parsed.title.clone();
        let mut parsed = parsed;
        parse::newest_first(&mut parsed.items, KEEP_ITEMS as usize);
        let (new_items, stale) = self
            .db()
            .run(move |c| {
                let now = unix_now();
                let new_items = repo::upsert_items(c, id, &parsed.items, now)?;
                let stale = repo::prune(c, id, KEEP_ITEMS)?;
                repo::set_fetched(c, id, Some(&title), etag.as_deref(), modified.as_deref(), now)?;
                Ok((new_items, stale))
            })
            .await?;
        self.delete_images(&stale).await;
        Ok(new_items)
    }

    async fn fetch_images(&self, feed_id: i64) {
        let wanted = match self.db().run(move |c| repo::items_missing_image(c, feed_id, IMAGES_PER_REFRESH)).await {
            Ok(wanted) => wanted,
            Err(err) => {
                tracing::warn!(error = %err, "could not list pictures to fetch");
                return;
            }
        };
        for (item_id, url) in wanted {
            match self.store_image(feed_id, &url).await {
                Ok(path) => {
                    let path = path.to_string_lossy().into_owned();
                    if let Err(err) = self.db().run(move |c| repo::set_image_path(c, item_id, &path)).await {
                        tracing::warn!(error = %err, "could not record a picture");
                    }
                }
                Err(err) => {
                    tracing::debug!(error = %err, "feed picture skipped");
                    if let Err(err) = self.db().run(move |c| repo::mark_image_failed(c, item_id)).await {
                        tracing::warn!(error = %err, "could not record a failed picture");
                    }
                }
            }
        }
    }

    async fn store_image(&self, feed_id: i64, url: &str) -> AppResult<PathBuf> {
        let jpeg = self.cover_jpeg(url).await?;
        let dir = self.inner.images_dir.join(feed_id.to_string());
        tokio::fs::create_dir_all(&dir).await?;
        let path = dir.join(format!("{}.jpg", images::file_stem(url)));
        tokio::fs::write(&path, jpeg).await?;
        Ok(path)
    }

    /// Deletes picture files, but only inside the pictures folder.
    async fn delete_images(&self, paths: &[String]) {
        for path in paths {
            let path = Path::new(path);
            let escapes = path.components().any(|c| matches!(c, std::path::Component::ParentDir));
            if escapes || !path.starts_with(&self.inner.images_dir) {
                continue;
            }
            if let Err(err) = tokio::fs::remove_file(path).await
                && err.kind() != std::io::ErrorKind::NotFound
            {
                tracing::debug!(error = %err, "could not remove a picture");
            }
        }
    }

    // ── Scheduler ────────────────────────────────────────────────────────

    /// Refreshes on the configured interval for as long as the app lives.
    pub fn spawn_scheduler(&self) {
        let feeds = self.clone();
        tauri::async_runtime::spawn(async move {
            tokio::time::sleep(FIRST_REFRESH_DELAY).await;
            let mut last: Option<i64> = None;
            loop {
                match feeds.settings().await {
                    Ok(s) if s.interval_mins > 0 => {
                        let every = i64::from(s.interval_mins) * 60;
                        if last.is_none_or(|t| unix_now() - t >= every) {
                            feeds.refresh_all().await;
                            last = Some(unix_now());
                        }
                    }
                    Ok(_) => {}
                    Err(err) => tracing::warn!(error = %err, "could not read feed settings"),
                }
                tokio::select! {
                    () = tokio::time::sleep(TICK) => {}
                    () = feeds.inner.wake.notified() => {}
                }
            }
        });
    }
}

/// The stored list's page 1: its first [`pages::PAGE_SIZE`] downloadable,
/// not hidden releases (the same filter the page uses with an empty search).
fn first_page_filter(feed_id: Option<i64>) -> ItemFilter {
    ItemFilter { feed_id, downloadable_only: true, limit: u32::try_from(pages::PAGE_SIZE).unwrap_or(8), ..ItemFilter::default() }
}

/// `(source, guid)` of what page 1 shows, so live pages never repeat it.
fn first_page_keys(c: &rusqlite::Connection, feed_id: Option<i64>, matcher: &Matcher) -> AppResult<HashSet<(i64, String)>> {
    let page = filter::select_page(repo::items(c, feed_id)?, matcher, &first_page_filter(feed_id));
    let ids: Vec<i64> = page.items.iter().map(|i| i.id).collect();
    Ok(repo::item_keys(c, &ids)?.into_iter().collect())
}

/// A client for one source's own host (redirects stay on it).
fn source_client(feed_url: &str) -> AppResult<reqwest::Client> {
    let host = net::parse_https_url(feed_url)?.host_str().map(str::to_owned).unwrap_or_default();
    net::host_client(concat!("VantaDeck/", env!("CARGO_PKG_VERSION")), &host)
}

/// Deletes what is inside `dir` (the folder itself stays). Missing is fine.
fn clear_dir(dir: &Path) {
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    for entry in entries.flatten() {
        let path = entry.path();
        let removed = if path.is_dir() { std::fs::remove_dir_all(&path) } else { std::fs::remove_file(&path) };
        if let Err(err) = removed {
            tracing::debug!(error = %err, "could not remove a cached cover");
        }
    }
}

async fn blocking_parse(body: Vec<u8>) -> AppResult<ParsedFeed> {
    tauri::async_runtime::spawn_blocking(move || parse::parse(&body)).await?
}

fn host_of(url: &str) -> String {
    reqwest::Url::parse(url).ok().and_then(|u| u.host_str().map(str::to_owned)).unwrap_or_else(|| url.to_owned())
}

/// Settings the page may send: a known interval and a few short phrases to hide.
fn validated(settings: FeedSettings) -> AppResult<FeedSettings> {
    if !INTERVALS.contains(&settings.interval_mins) {
        return Err(AppError::InvalidInput("Geçersiz yenileme aralığı".into()));
    }
    let blocked = clean_terms(settings.blocked, MAX_BLOCKED, "Gizlenecek ifade", "gizlenecek ifade")?;
    Ok(FeedSettings { interval_mins: settings.interval_mins, blocked })
}

/// Trims, drops blanks and case-insensitive duplicates, and enforces the limits.
fn clean_terms(raw: Vec<String>, max_count: usize, singular: &str, plural: &str) -> AppResult<Vec<String>> {
    let mut terms: Vec<String> = Vec::new();
    for raw in raw {
        let word = raw.split_whitespace().collect::<Vec<_>>().join(" ");
        if word.is_empty() || terms.iter().any(|k| k.eq_ignore_ascii_case(&word)) {
            continue;
        }
        if word.chars().count() > MAX_TERM_CHARS {
            return Err(AppError::InvalidInput(format!("{singular} en fazla {MAX_TERM_CHARS} karakter olabilir")));
        }
        // Shorter ones are too common to match anything (see `filter::MIN_KEY_CHARS`).
        if normalize_title(&word).chars().count() < MIN_KEY_CHARS {
            return Err(AppError::InvalidInput(format!("{singular} en az {MIN_KEY_CHARS} harf ya da rakam içermeli")));
        }
        terms.push(word);
    }
    if terms.len() > max_count {
        return Err(AppError::InvalidInput(format!("En fazla {max_count} {plural} eklenebilir")));
    }
    Ok(terms)
}

/// The event asking for an item's download: its magnet when it has one,
/// otherwise its `.torrent` address. Both are checked again on the way out.
fn download_request(title: String, magnet: Option<&str>, url: Option<&str>) -> AppResult<DomainEvent> {
    let source = match (magnet, url) {
        (Some(link), _) => DownloadSource::Magnet(magnet::parse(link)?),
        (None, Some(url)) => DownloadSource::TorrentUrl(net::parse_https_url(url)?.to_string()),
        (None, None) => return Err(AppError::InvalidInput("Bu haberde indirilebilir bir bağlantı yok".into())),
    };
    Ok(DomainEvent::DownloadRequested { source, title })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn a_download_request_reaches_the_bus_with_the_magnet_first() -> AppResult<()> {
        let bus = EventBus::new(4);
        let mut rx = bus.subscribe();
        let link = "magnet:?xt=urn:btih:0123456789abcdef0123456789abcdef01234567";
        bus.publish(download_request("Game".into(), Some(link), Some("https://a.test/g.torrent"))?);
        let got = rx.recv().await.map_err(|e| AppError::Remote(e.to_string()))?;
        assert_eq!(got, DomainEvent::DownloadRequested { source: DownloadSource::Magnet(link.into()), title: "Game".into() });

        let file = download_request("Game".into(), None, Some("https://a.test/g.torrent"))?;
        assert_eq!(
            file,
            DomainEvent::DownloadRequested { source: DownloadSource::TorrentUrl("https://a.test/g.torrent".into()), title: "Game".into() }
        );
        assert!(download_request("Game".into(), None, None).is_err(), "nothing to download");
        assert!(download_request("Game".into(), None, Some("http://a.test/g.torrent")).is_err(), "https only");
        assert!(download_request("Game".into(), Some("magnet:?dn=x"), None).is_err(), "no info hash");
        Ok(())
    }

    fn settings(interval: u32) -> FeedSettings {
        FeedSettings { interval_mins: interval, blocked: vec![] }
    }

    #[test]
    fn hidden_phrases_are_cleaned_and_bounded() -> AppResult<()> {
        let with = |blocked: Vec<String>| FeedSettings { interval_mins: 30, blocked };
        let ok = validated(with(vec!["  daily   deal ".into(), "Daily Deal".into(), "".into(), "weather".into()]))?;
        assert_eq!(ok.blocked, ["daily deal", "weather"]);
        assert!(validated(with(vec!["x".repeat(61)])).is_err());
        assert!(validated(with(vec!["AI".into()])).is_err(), "too short to ever match");
        assert!(validated(with((0..31).map(|n| format!("rule{n}")).collect())).is_err());
        Ok(())
    }

    #[test]
    fn only_known_intervals_are_accepted() {
        assert!(validated(settings(30)).is_ok());
        assert!(validated(settings(0)).is_ok());
        assert!(validated(settings(7)).is_err());
    }

    #[test]
    fn clearing_the_cover_cache_empties_it_and_keeps_the_folder() -> AppResult<()> {
        let dir = std::env::temp_dir().join(format!("vd-search-cache-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("sub"))?;
        std::fs::write(dir.join("a.jpg"), b"x")?;
        std::fs::write(dir.join("sub").join("b.jpg"), b"y")?;
        clear_dir(&dir);
        assert!(dir.is_dir() && std::fs::read_dir(&dir)?.next().is_none());
        clear_dir(&dir.join("missing"));
        std::fs::remove_dir_all(&dir)?;
        Ok(())
    }

    #[test]
    fn a_source_without_a_title_is_named_after_its_host() {
        assert_eq!(host_of("https://news.example.com/feed.xml"), "news.example.com");
    }
}
