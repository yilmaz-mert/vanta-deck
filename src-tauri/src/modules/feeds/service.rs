//! Orchestration of the feeds module: subscriptions, refreshing, pictures,
//! reading state. The network and file work happens here; parsing, matching
//! and SQL live in their own files.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use tauri::{AppHandle, Emitter};
use tokio::sync::{Mutex, Notify};

use super::filter::{self, Matcher};
use super::images;
use super::model::{
    Feed, FeedSettings, INTERVALS, ItemFilter, ItemPage, MAX_KEYWORD_CHARS, MAX_KEYWORDS, RefreshReport,
};
use super::parse::{self, ParsedFeed};
use super::repo::{self, FeedRow, KEEP_ITEMS};
use crate::core::clock::unix_now;
use crate::core::db::Db;
use crate::core::error::{AppError, AppResult};
use crate::core::net::{self, Validators};

/// Pushed to every window whenever sources, items or read marks change.
pub const FEEDS_CHANGED_EVENT: &str = "vanta://feeds-changed";

const MAX_FEED_BYTES: usize = 5 * 1024 * 1024;
const MAX_IMAGE_BYTES: usize = 2 * 1024 * 1024;
/// Pictures fetched per source per refresh.
const IMAGES_PER_REFRESH: u32 = 20;
/// The scheduler looks at the clock this often.
const TICK: Duration = Duration::from_secs(60);
/// First automatic refresh after start-up.
const FIRST_REFRESH_DELAY: Duration = Duration::from_secs(20);
const MAX_ERROR_CHARS: usize = 200;

/// Cheap `Clone` handle; all clones share state.
#[derive(Clone)]
pub struct Feeds {
    inner: Arc<Inner>,
}

struct Inner {
    app: AppHandle,
    db: Db,
    http: reqwest::Client,
    images_dir: PathBuf,
    /// One refresh at a time; a second caller waits for the first.
    refreshing: Mutex<()>,
    /// Woken when the settings change, so a new interval applies at once.
    wake: Notify,
}

impl Feeds {
    pub fn new(app: AppHandle, db: Db, images_dir: PathBuf) -> AppResult<Self> {
        let http = net::client(concat!("VantaDeck/", env!("CARGO_PKG_VERSION")))?;
        Ok(Self { inner: Arc::new(Inner { app, db, http, images_dir, refreshing: Mutex::new(()), wake: Notify::new() }) })
    }

    fn db(&self) -> &Db {
        &self.inner.db
    }

    fn changed(&self) {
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
                let matcher = Matcher::new(&repo::library_titles(c)?, &settings.keywords);
                let rows = repo::items(c, filter.feed_id, filter.unread_only)?;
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
    pub async fn add(&self, url: String) -> AppResult<Feed> {
        let url = net::parse_https_url(&url)?.to_string();
        let fetched = net::fetch(&self.inner.http, &url, MAX_FEED_BYTES, &Validators::default()).await?;
        let body = fetched.body.ok_or_else(|| AppError::Remote("Sunucu boş yanıt verdi".into()))?;
        let parsed = blocking_parse(body).await?;
        let title = if parsed.title.is_empty() { host_of(&url) } else { parsed.title.clone() };
        let (stored_url, stored_title) = (url.clone(), title.clone());
        let id = self.db().run(move |c| repo::insert_feed(c, &stored_url, &stored_title, unix_now())).await?;
        let row = FeedRow { id, url, etag: None, last_modified: None };
        if let Err(err) = self.ingest(&row, parsed, fetched.etag, fetched.last_modified).await {
            // A source that could not be stored must not linger half-added.
            if let Err(undo) = self.db().run(move |c| repo::delete_feed(c, id)).await {
                tracing::warn!(error = %undo, "could not undo a failed feed add");
            }
            return Err(err);
        }
        self.changed();
        // Pictures arrive afterwards so adding a source does not wait for them.
        let feeds = self.clone();
        tauri::async_runtime::spawn(async move {
            feeds.fetch_images(id).await;
            feeds.changed();
        });
        self.db().run(move |c| repo::feed(c, id)).await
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

    // ── Reading marks and opening ────────────────────────────────────────

    pub async fn mark_read(&self, ids: Vec<i64>) -> AppResult<()> {
        self.db().run(move |c| repo::mark_read(c, &ids, unix_now())).await?;
        self.changed();
        Ok(())
    }

    pub async fn mark_all_read(&self, feed_id: Option<i64>) -> AppResult<()> {
        self.db().run(move |c| repo::mark_all_read(c, feed_id, unix_now())).await?;
        self.changed();
        Ok(())
    }

    /// Opens an item's page in the browser (the address stays in Rust) and marks it read.
    pub async fn open_item(&self, id: i64) -> AppResult<()> {
        let url = self.db().run(move |c| repo::item_url(c, id)).await?;
        let url = net::parse_https_url(&url)?.to_string();
        tauri::async_runtime::spawn_blocking(move || {
            tauri_plugin_opener::open_url(url, None::<&str>).map_err(|e| AppError::Remote(format!("Bağlantı açılamadı: {e}")))
        })
        .await??;
        self.mark_read(vec![id]).await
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
        let new_items = self.fetch_and_ingest(row).await?;
        self.fetch_images(row.id).await;
        Ok(new_items)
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
        let fetched = net::fetch(&self.inner.http, url, MAX_IMAGE_BYTES, &Validators::default()).await?;
        let body = fetched.body.ok_or_else(|| AppError::Remote("Boş görsel yanıtı".into()))?;
        let jpeg = tauri::async_runtime::spawn_blocking(move || images::shrink(&body)).await??;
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

async fn blocking_parse(body: Vec<u8>) -> AppResult<ParsedFeed> {
    tauri::async_runtime::spawn_blocking(move || parse::parse(&body)).await?
}

fn host_of(url: &str) -> String {
    reqwest::Url::parse(url).ok().and_then(|u| u.host_str().map(str::to_owned)).unwrap_or_else(|| url.to_owned())
}

/// Settings the page may send: a known interval and a few short keywords.
fn validated(settings: FeedSettings) -> AppResult<FeedSettings> {
    if !INTERVALS.contains(&settings.interval_mins) {
        return Err(AppError::InvalidInput("Geçersiz yenileme aralığı".into()));
    }
    let mut keywords: Vec<String> = Vec::new();
    for raw in settings.keywords {
        let word = raw.split_whitespace().collect::<Vec<_>>().join(" ");
        if word.is_empty() || keywords.iter().any(|k| k.eq_ignore_ascii_case(&word)) {
            continue;
        }
        if word.chars().count() > MAX_KEYWORD_CHARS {
            return Err(AppError::InvalidInput(format!("Anahtar kelime en fazla {MAX_KEYWORD_CHARS} karakter olabilir")));
        }
        keywords.push(word);
    }
    if keywords.len() > MAX_KEYWORDS {
        return Err(AppError::InvalidInput(format!("En fazla {MAX_KEYWORDS} anahtar kelime eklenebilir")));
    }
    Ok(FeedSettings { interval_mins: settings.interval_mins, keywords })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn settings(interval: u32, words: &[&str]) -> FeedSettings {
        FeedSettings { interval_mins: interval, keywords: words.iter().map(|w| (*w).to_owned()).collect() }
    }

    #[test]
    fn only_known_intervals_are_accepted() {
        assert!(validated(settings(30, &[])).is_ok());
        assert!(validated(settings(0, &[])).is_ok());
        assert!(validated(settings(7, &[])).is_err());
    }

    #[test]
    fn keywords_are_trimmed_deduplicated_and_bounded() -> AppResult<()> {
        let ok = validated(settings(30, &["  gpu   driver ", "GPU driver", "", "patch"]))?;
        assert_eq!(ok.keywords, ["gpu driver", "patch"]);
        assert!(validated(settings(30, &[&"x".repeat(61)])).is_err());
        let many: Vec<String> = (0..31).map(|n| format!("kw{n}")).collect();
        let refs: Vec<&str> = many.iter().map(String::as_str).collect();
        assert!(validated(settings(30, &refs)).is_err());
        Ok(())
    }

    #[test]
    fn a_source_without_a_title_is_named_after_its_host() {
        assert_eq!(host_of("https://news.example.com/feed.xml"), "news.example.com");
    }
}
