//! Orchestration of the indexer module: settings, the API key, searching and
//! handing a chosen result to the torrent client.
//!
//! Results live here only (the last search, 30 min); the webview gets ids.
//! The indexer's download links carry its API key, so they never leave Rust.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use reqwest::Url;

use super::endpoint::Endpoint;
use super::model::{
    IndexerCaps, IndexerCategory, IndexerResult, IndexerSettings, MAX_CATEGORIES, MAX_QUERY_CHARS, ResultKind,
};
use super::repo;
use super::torznab::{self, Found};
use crate::core::clock::unix_now;
use crate::core::db::Db;
use crate::core::error::{AppError, AppResult};
use crate::core::event_bus::{DomainEvent, DownloadSource, EventBus};
use crate::core::magnet;
use crate::core::net::{self, Origin, OriginAnswer};
use crate::core::secrets::{self, SecretKey};
use crate::core::title::{has_words, normalize_title};

const USER_AGENT: &str = concat!("VantaDeck/", env!("CARGO_PKG_VERSION"));
const MAX_ANSWER_BYTES: usize = 5 * 1024 * 1024;
const MAX_TORRENT_BYTES: usize = 10 * 1024 * 1024;
const CAPS_TIMEOUT: Duration = Duration::from_secs(15);
/// Searching every indexer at once (Jackett `all`) can be slow.
const SEARCH_TIMEOUT: Duration = Duration::from_secs(45);
const DOWNLOAD_TIMEOUT: Duration = Duration::from_secs(30);
const RESULTS_TTL: Duration = Duration::from_secs(30 * 60);
/// A hidden-titles rule shorter than this (normalized) is ignored, as on the news page.
const MIN_BLOCKED_CHARS: usize = 3;

/// A result as kept in Rust: what it takes to download it.
struct Kept {
    title: String,
    magnet: Option<String>,
    link: Option<String>,
}

#[derive(Default)]
struct LastSearch {
    at: Option<Instant>,
    results: HashMap<u64, Kept>,
}

/// Cheap `Clone` handle; all clones share state.
#[derive(Clone)]
pub struct Indexer {
    inner: Arc<Inner>,
}

struct Inner {
    db: Db,
    bus: EventBus,
    inbox_dir: PathBuf,
    next_id: AtomicU64,
    last: Mutex<LastSearch>,
}

impl Indexer {
    pub fn new(db: Db, bus: EventBus, inbox_dir: PathBuf) -> Self {
        Self {
            inner: Arc::new(Inner { db, bus, inbox_dir, next_id: AtomicU64::new(1), last: Mutex::new(LastSearch::default()) }),
        }
    }

    // ── Settings and key ─────────────────────────────────────────────────

    pub async fn settings(&self) -> AppResult<IndexerSettings> {
        self.inner.db.run(|c| repo::settings(c)).await
    }

    /// An empty address turns the indexer off.
    pub async fn set_settings(&self, input: IndexerSettings) -> AppResult<IndexerSettings> {
        let base_url = match input.base_url.as_deref().map(str::trim).filter(|u| !u.is_empty()) {
            Some(raw) => Some(Endpoint::parse(raw)?.as_str().to_owned()),
            None => None,
        };
        let mut categories = input.categories;
        categories.sort_unstable();
        categories.dedup();
        if categories.len() > MAX_CATEGORIES {
            return Err(AppError::InvalidInput(format!("En fazla {MAX_CATEGORIES} kategori seçilebilir")));
        }
        let settings = IndexerSettings { base_url, categories };
        let saved = settings.clone();
        self.inner.db.run(move |c| repo::set_settings(c, &saved)).await?;
        Ok(settings)
    }

    pub async fn key_stored(&self) -> AppResult<bool> {
        Ok(blocking(|| secrets::get(SecretKey::IndexerApiKey)).await?.is_some())
    }

    pub async fn set_key(&self, key: String) -> AppResult<()> {
        let key = key.trim().to_owned();
        if key.is_empty() || key.len() > 256 || !key.chars().all(|c| c.is_ascii_graphic()) {
            return Err(AppError::InvalidInput("API anahtarı biçimi geçersiz".into()));
        }
        blocking(move || secrets::set(SecretKey::IndexerApiKey, &key)).await
    }

    pub async fn delete_key(&self) -> AppResult<()> {
        blocking(|| secrets::delete(SecretKey::IndexerApiKey)).await
    }

    /// The saved address and key, or a message saying what is missing.
    async fn configured(&self) -> AppResult<(Endpoint, String)> {
        let base_url = self.settings().await?.base_url;
        let endpoint = Endpoint::parse(
            base_url.as_deref().ok_or_else(|| AppError::InvalidInput("Önce Ayarlar > İndirmeler'de indeksleyici adresini girin".into()))?,
        )?;
        let key = blocking(|| secrets::get(SecretKey::IndexerApiKey))
            .await?
            .ok_or_else(|| AppError::InvalidInput("Önce Ayarlar > İndirmeler'de indeksleyicinin API anahtarını girin".into()))?;
        Ok((endpoint, key))
    }

    // ── Talking to the indexer ───────────────────────────────────────────

    /// `t=caps` with the saved address and key.
    pub async fn test(&self) -> AppResult<IndexerCaps> {
        let (endpoint, key) = self.configured().await?;
        let xml = ask(&endpoint, endpoint.caps(&key), CAPS_TIMEOUT).await?;
        let caps = torznab::parse_caps(&xml)?;
        tracing::info!(categories = caps.categories.len(), "indexer reachable");
        Ok(IndexerCaps {
            server: caps.server,
            categories: caps.categories.into_iter().map(|(id, name)| IndexerCategory { id, name }).collect(),
        })
    }

    /// Searches in `category`, or in the saved categories when `None`.
    pub async fn search(&self, query: String, category: Option<u32>) -> AppResult<Vec<IndexerResult>> {
        let query: String = query.split_whitespace().collect::<Vec<_>>().join(" ");
        if query.is_empty() {
            return Err(AppError::InvalidInput("Aranacak bir şey yazın".into()));
        }
        if query.chars().count() > MAX_QUERY_CHARS {
            return Err(AppError::InvalidInput(format!("Arama en fazla {MAX_QUERY_CHARS} karakter olabilir")));
        }
        let (endpoint, key) = self.configured().await?;
        let categories = match category {
            Some(one) => vec![one],
            None => self.settings().await?.categories,
        };
        let blocked = self.inner.db.run(|c| repo::blocked_terms(c)).await?;
        let xml = ask(&endpoint, endpoint.search(&key, &query, &categories), SEARCH_TIMEOUT).await?;
        let found = torznab::parse_search(&xml)?;

        let hides = Blocklist::new(&blocked);
        let mut last = LastSearch { at: Some(Instant::now()), results: HashMap::with_capacity(found.len()) };
        let rows: Vec<IndexerResult> = found
            .into_iter()
            .map(|f| {
                let id = self.inner.next_id.fetch_add(1, Ordering::Relaxed);
                let row = row(id, &f, hides.hides(&f.title));
                last.results.insert(id, Kept { title: f.title, magnet: f.magnet, link: f.link });
                row
            })
            .collect();
        let hidden = rows.iter().filter(|r| r.hidden).count();
        tracing::info!(results = rows.len(), hidden, "indexer search");
        *self.lock_last()? = last;
        Ok(rows)
    }

    /// Sends result `id` of the last search to the torrent client's
    /// confirmation (through the event bus). Nothing starts on its own.
    pub async fn download(&self, id: u64) -> AppResult<()> {
        let (title, magnet, link) = {
            let last = self.lock_last()?;
            let fresh = last.at.is_some_and(|at| at.elapsed() < RESULTS_TTL);
            let kept = last.results.get(&id).filter(|_| fresh).ok_or_else(|| {
                AppError::Conflict("Bu sonuç artık geçerli değil; aramayı yenileyin".into())
            })?;
            (kept.title.clone(), kept.magnet.clone(), kept.link.clone())
        };
        let (endpoint, _) = self.configured().await?;
        let source = match route(endpoint.origin(), magnet.as_deref(), link.as_deref())? {
            Route::Ready(source) => source,
            Route::FromIndexer(url) => {
                let client = net::origin_client(endpoint.origin(), USER_AGENT, DOWNLOAD_TIMEOUT)?;
                match net::fetch_origin(&client, endpoint.origin(), url, MAX_TORRENT_BYTES).await? {
                    OriginAnswer::Redirect(location) => after_redirect(&location)?,
                    OriginAnswer::Body(bytes) => DownloadSource::TorrentFile(self.to_inbox(bytes).await?),
                }
            }
        };
        self.inner.bus.publish(DomainEvent::DownloadRequested { source, title });
        Ok(())
    }

    /// Writes a downloaded `.torrent` where the torrent module will read (and delete) it.
    async fn to_inbox(&self, bytes: Vec<u8>) -> AppResult<PathBuf> {
        if !bytes.starts_with(b"d") {
            return Err(AppError::Remote("İndeksleyici bir .torrent dosyası döndürmedi".into()));
        }
        let name = format!("{}-{}.torrent", unix_now(), self.inner.next_id.fetch_add(1, Ordering::Relaxed));
        let path = self.inner.inbox_dir.join(name);
        let (dir, target) = (self.inner.inbox_dir.clone(), path.clone());
        blocking(move || {
            std::fs::create_dir_all(&dir)?;
            Ok(std::fs::write(&target, bytes)?)
        })
        .await?;
        Ok(path)
    }

    fn lock_last(&self) -> AppResult<std::sync::MutexGuard<'_, LastSearch>> {
        self.inner.last.lock().map_err(|_| AppError::Conflict("Arama sonuçlarına erişilemedi".into()))
    }
}

/// Clears what an earlier run left in the inbox (start-up, before any request).
pub fn clear_inbox(inbox_dir: &std::path::Path) -> AppResult<()> {
    let Ok(entries) = std::fs::read_dir(inbox_dir) else {
        return Ok(());
    };
    for entry in entries.flatten() {
        if entry.file_type().is_ok_and(|t| t.is_file()) {
            std::fs::remove_file(entry.path())?;
        }
    }
    Ok(())
}

/// GET a Torznab answer from the user's indexer.
async fn ask(endpoint: &Endpoint, url: Url, timeout: Duration) -> AppResult<String> {
    let client = net::origin_client(endpoint.origin(), USER_AGENT, timeout)?;
    match net::fetch_origin(&client, endpoint.origin(), url, MAX_ANSWER_BYTES).await? {
        OriginAnswer::Body(bytes) => Ok(String::from_utf8_lossy(&bytes).into_owned()),
        OriginAnswer::Redirect(_) => Err(AppError::Remote("İndeksleyici yönlendirme yaptı; adresi kontrol edin".into())),
    }
}

async fn blocking<T: Send + 'static>(f: impl FnOnce() -> AppResult<T> + Send + 'static) -> AppResult<T> {
    tauri::async_runtime::spawn_blocking(f).await?
}

fn row(id: u64, f: &Found, hidden: bool) -> IndexerResult {
    IndexerResult {
        id,
        title: f.title.clone(),
        size: f.size,
        seeders: f.seeders,
        peers: f.peers,
        published_at: f.published_at,
        category: f.category,
        indexer: f.indexer.clone(),
        kind: if f.magnet.is_some() { ResultKind::Magnet } else { ResultKind::TorrentFile },
        hidden,
    }
}

/// The news page's "hidden titles", applied to search results.
struct Blocklist(Vec<String>);

impl Blocklist {
    fn new(terms: &[String]) -> Self {
        Self(terms.iter().map(|t| normalize_title(t)).filter(|t| t.chars().count() >= MIN_BLOCKED_CHARS).collect())
    }

    fn hides(&self, title: &str) -> bool {
        let text = normalize_title(title);
        self.0.iter().any(|t| has_words(&text, t))
    }
}

#[derive(Debug, PartialEq, Eq)]
enum Route {
    /// Nothing to fetch here: the torrent client takes it as is.
    Ready(DownloadSource),
    /// A link on the user's indexer (it carries the key): fetched here.
    FromIndexer(Url),
}

/// How a result reaches the torrent client: its magnet first; a link on the
/// indexer is fetched here; any other `https` link goes as a `.torrent`
/// address (`core::net` again: public `https` only, no key).
fn route(indexer: &Origin, magnet: Option<&str>, link: Option<&str>) -> AppResult<Route> {
    if let Some(m) = magnet {
        return Ok(Route::Ready(DownloadSource::Magnet(magnet::parse(m)?)));
    }
    let link = link.ok_or_else(|| AppError::InvalidInput("Bu sonuçta indirilebilir bir bağlantı yok".into()))?;
    let url = Url::parse(link).map_err(|_| unusable_link())?;
    if indexer.contains(&url) {
        return Ok(Route::FromIndexer(url));
    }
    Ok(Route::Ready(DownloadSource::TorrentUrl(net::parse_https_url(link).map_err(|_| unusable_link())?.to_string())))
}

/// The indexer answered a download with a redirect (Prowlarr does this for
/// magnet-only trackers). Followed only to a magnet or a public `https` file.
fn after_redirect(location: &str) -> AppResult<DownloadSource> {
    if location.get(..7).is_some_and(|p| p.eq_ignore_ascii_case("magnet:")) {
        return Ok(DownloadSource::Magnet(magnet::parse(location)?));
    }
    net::parse_https_url(location)
        .map(|url| DownloadSource::TorrentUrl(url.to_string()))
        .map_err(|_| AppError::Remote("İndeksleyici beklenmeyen bir adrese yönlendirdi".into()))
}

fn unusable_link() -> AppError {
    AppError::InvalidInput("Bu sonucun indirme bağlantısı kullanılamıyor (yalnızca indeksleyicinin kendisi ya da https)".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    const HASH: &str = "0123456789abcdef0123456789abcdef01234567";

    fn origin(raw: &str) -> AppResult<Origin> {
        Origin::of(&Url::parse(raw).map_err(|e| AppError::InvalidInput(e.to_string()))?)
    }

    #[test]
    fn a_result_goes_by_magnet_then_through_the_indexer_then_as_public_https() -> AppResult<()> {
        let indexer = origin("http://localhost:9696/1/api")?;
        let magnet = format!("magnet:?xt=urn:btih:{HASH}");
        let own = "http://localhost:9696/1/download?id=7&apikey=K";

        assert!(matches!(route(&indexer, Some(&magnet), Some(own))?, Route::Ready(DownloadSource::Magnet(_))));
        assert!(matches!(route(&indexer, None, Some(own))?, Route::FromIndexer(u) if u.as_str() == own));
        assert_eq!(
            route(&indexer, None, Some("https://files.example.org/a.torrent"))?,
            Route::Ready(DownloadSource::TorrentUrl("https://files.example.org/a.torrent".into()))
        );
        for refused in ["http://localhost:9117/dl", "http://192.168.1.9/a.torrent", "https://127.0.0.1/a.torrent", "file:///C:/a.torrent"] {
            assert!(route(&indexer, None, Some(refused)).is_err(), "{refused}");
        }
        assert!(route(&indexer, None, None).is_err());
        Ok(())
    }

    #[test]
    fn a_redirect_is_followed_only_to_a_magnet_or_public_https() -> AppResult<()> {
        assert!(matches!(after_redirect(&format!("MAGNET:?xt=urn:btih:{HASH}"))?, DownloadSource::Magnet(_)));
        assert!(matches!(after_redirect("https://files.example.org/a.torrent")?, DownloadSource::TorrentUrl(_)));
        for refused in ["/1/download?id=2", "http://localhost:9696/x", "magnet:?xt=urn:btih:zz", "javascript:alert(1)"] {
            assert!(after_redirect(refused).is_err(), "{refused}");
        }
        Ok(())
    }

    #[test]
    fn a_redirect_into_this_machine_or_the_local_network_is_refused() -> AppResult<()> {
        for refused in [
            "http://169.254.169.254/latest/meta-data/",
            "https://169.254.169.254/latest/meta-data/",
            "http://127.0.0.1:9696/1/download?id=2",
            "https://127.0.0.1:8080/x",
            "https://192.168.1.10/x.torrent",
            "https://10.0.0.5/x.torrent",
            "https://[::1]/x.torrent",
            "https://[fd00::1]/x.torrent",
            "https://localhost/x.torrent",
            "https://user:pw@files.example.org/x.torrent",
            "ftp://files.example.org/x.torrent",
        ] {
            assert!(after_redirect(refused).is_err(), "{refused}");
        }
        // Same for a download link in a search result that is not on the indexer's origin.
        let indexer = origin("http://192.168.1.2:9696/1/api")?;
        for refused in ["http://192.168.1.2:9697/x", "https://192.168.1.2:9696/x", "http://169.254.169.254/x", "http://192.168.1.3:9696/x"] {
            assert!(route(&indexer, None, Some(refused)).is_err(), "{refused}");
        }
        // The error never repeats the address (it may carry a key).
        let message = after_redirect("http://127.0.0.1/?apikey=SECRETKEY").err().map(|e| e.to_string()).unwrap_or_default();
        assert!(!message.is_empty());
        assert!(!message.contains("SECRETKEY") && !message.contains("127.0.0.1"));
        Ok(())
    }

    #[test]
    fn hidden_titles_from_the_news_page_hide_whole_words_only() {
        let list = Blocklist::new(&["cam rip".into(), "x".into(), "Repack".into()]);
        assert!(list.hides("Some Movie 2026 CAM-Rip 720p"));
        assert!(list.hides("Game v1.2 [REPACK]"));
        assert!(!list.hides("Camera Ripper Deluxe"), "parts of words do not count");
        assert!(!list.hides("X Marks the Spot"), "too-short rules are ignored");
    }

    #[test]
    fn the_inbox_is_cleared_of_files_only() -> AppResult<()> {
        let dir = std::env::temp_dir().join(format!("vanta-inbox-test-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("keep"))?;
        std::fs::write(dir.join("old.torrent"), b"d4:infod")?;
        clear_inbox(&dir)?;
        assert!(!dir.join("old.torrent").exists() && dir.join("keep").is_dir());
        clear_inbox(&dir.join("missing"))?;
        std::fs::remove_dir_all(&dir)?;
        Ok(())
    }
}
