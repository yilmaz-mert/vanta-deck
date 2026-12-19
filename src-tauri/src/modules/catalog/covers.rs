//! Lazy Steam covers for catalog cards.
//!
//! Never a sweep over the catalog: only the clean titles of the page on
//! screen are asked for (`catalog_resolve_covers`, ≤ 24). Each title is
//! looked up once and the answer is shared by every entry with that name
//! (`catalog_covers`); "no cover" is asked again after a week.
//!
//! A lookup (at most 3 at once, Steam requests spaced out):
//! 1. The store search picks an app id by name (`core::title::match_score`).
//!    When no result fits — Steam answers an unknown edition with unrelated
//!    best-sellers — it is asked again for the other names
//!    `title_clean::cover_queries` can think of (at most three more).
//! 2. The 2:3 library poster is downloaded from its classic address. Newer
//!    apps keep their pictures under a hashed path instead, which
//!    `IStoreBrowseService` names. An app without a poster gets its header.
//! 3. It is decoded, shrunk to ≤ 480 px wide and stored as JPEG under
//!    `$APPDATA/catalog-images/`.
//!
//! Only an answer is remembered: a timeout, a refusal (`429`, `5xx`…) or an
//! unreadable reply leaves no `not_found` behind ([`record`]). Such a failure
//! is kept in memory for [`FAILURE_PAUSE`] instead, so a page visited again
//! does not queue the same lookups at once ([`Lookups`]).
//!
//! The queue has no cancel, so it keeps itself short: when a lookup's turn
//! comes and [`STILL_WANTED`] newer ones have been asked for since (the user
//! paged on), it ends without a request and without an event.
//!
//! Every address is on a fixed Steam host, fetched through `core::net`;
//! nothing remote reaches the webview, which gets the local path in
//! `vanta://catalog-covers-updated`.

use std::collections::{HashMap, HashSet};
use std::future::Future;
use std::io::Cursor;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use image::ImageReader;
use image::codecs::jpeg::JpegEncoder;
use serde::Deserialize;
use tauri::{AppHandle, Emitter};
use tokio::sync::Semaphore;

use super::model::CoverResolved;
use super::repo;
use super::title_clean::{cover_queries, same_game};
use crate::core::clock::unix_now;
use crate::core::db::Db;
use crate::core::error::{AppError, AppResult};
use crate::core::net::{self, NetError, Validators};
use crate::core::title::match_score;

/// Pushed for every finished lookup: `{ key, imagePath | null }`.
pub const COVERS_UPDATED_EVENT: &str = "vanta://catalog-covers-updated";

const STORE_SEARCH: &str = "https://store.steampowered.com/api/storesearch/";
const CDN: &str = "https://cdn.akamai.steamstatic.com/steam/apps";
/// The 2:3 library poster at its classic address: large, then normal.
const POSTERS: [&str; 2] = ["library_600x900_2x.jpg", "library_600x900.jpg"];
/// The wide store picture: better than nothing.
const HEADER: &str = "header.jpg";
/// Names an app's pictures (keyless); the hashed paths are relative to [`ASSETS`].
const STORE_ITEMS: &str = "https://api.steampowered.com/IStoreBrowseService/GetItems/v1/";
const ASSETS: &str = "https://shared.akamai.steamstatic.com/store_item_assets/steam/apps";
const LOOKUPS_AT_ONCE: usize = 3;
/// Least time between two Steam API requests.
const REQUEST_SPACING: Duration = Duration::from_millis(350);
const MAX_ANSWER_BYTES: usize = 512 * 1024;
const MAX_PICTURE_BYTES: usize = 4 * 1024 * 1024;
/// Stored width (the card shows ~200 px; 2× for high-DPI screens).
pub const MAX_WIDTH: u32 = 480;
const MAX_SOURCE_SIDE: u32 = 8_192;
const MAX_SOURCE_PIXELS: u64 = 40_000_000;
const JPEG_QUALITY: u8 = 82;
/// A result must share every word of the name (`match_score` > 300).
const MIN_SCORE: u32 = 301;
/// A lookup is still made when at most this many were asked for after it
/// (two pages of cards); an older one is a page the user has left.
const STILL_WANTED: u64 = 48;
/// A title whose lookup failed (timeout, refusal) is not asked for again this soon.
const FAILURE_PAUSE: Duration = Duration::from_secs(5 * 60);

#[derive(Clone)]
pub struct Covers {
    inner: Arc<Inner>,
}

struct Inner {
    app: AppHandle,
    db: Db,
    http: reqwest::Client,
    dir: PathBuf,
    permits: Semaphore,
    last_request: tokio::sync::Mutex<Option<Instant>>,
    lookups: Mutex<Lookups>,
}

/// The lookup queue's bookkeeping (pure: no network, no clock of its own).
#[derive(Default)]
struct Lookups {
    /// Keys queued or being looked up: a second request for one waits for the first's event.
    in_flight: HashSet<String>,
    /// Counts every lookup asked for; each gets the next number.
    asked: u64,
    /// Keys whose last lookup failed, and when.
    failed: HashMap<String, Instant>,
}

impl Lookups {
    /// The lookup's number when `key` is to be looked up; `None` when it
    /// already is, or failed less than [`FAILURE_PAUSE`] ago.
    fn enqueue(&mut self, key: &str, now: Instant) -> Option<u64> {
        self.failed.retain(|_, at| now.saturating_duration_since(*at) < FAILURE_PAUSE);
        if self.failed.contains_key(key) || !self.in_flight.insert(key.to_owned()) {
            return None;
        }
        self.asked += 1;
        Some(self.asked)
    }

    /// Whether lookup `ticket` is still worth a request now that its turn has come.
    fn still_wanted(&self, ticket: u64) -> bool {
        self.asked.saturating_sub(ticket) <= STILL_WANTED
    }

    /// `key`'s lookup ended (or was dropped); `failed`: Steam gave no answer.
    fn finish(&mut self, key: &str, failed: bool, now: Instant) {
        self.in_flight.remove(key);
        if failed {
            self.failed.insert(key.to_owned(), now);
        }
    }
}

/// How one lookup ended, once Steam answered.
enum Outcome {
    Found { app_id: u32, path: String },
    /// Steam has no app by that name, or none with a picture.
    NotFound { app_id: Option<u32> },
}

impl Covers {
    pub fn new(app: AppHandle, db: Db, http: reqwest::Client, dir: PathBuf) -> Self {
        Self {
            inner: Arc::new(Inner {
                app,
                db,
                http,
                dir,
                permits: Semaphore::new(LOOKUPS_AT_ONCE),
                last_request: tokio::sync::Mutex::new(None),
                lookups: Mutex::new(Lookups::default()),
            }),
        }
    }

    /// The covers of `keys` that are already known come back now; the rest
    /// are looked up in the background and announced one by one.
    pub async fn resolve(&self, keys: Vec<String>) -> AppResult<Vec<CoverResolved>> {
        let now = unix_now();
        let (known, wanted) = self
            .inner
            .db
            .run(move |c| {
                let mut known = Vec::new();
                let mut wanted = Vec::new();
                for (key, title) in repo::cover_targets(c, &keys)? {
                    match repo::cached_cover(c, &key, now)? {
                        Some(image_path) => known.push(CoverResolved { key, image_path }),
                        None => wanted.push((key, title)),
                    }
                }
                Ok((known, wanted))
            })
            .await?;
        for (key, title) in wanted {
            let Some(ticket) = self.lookups().enqueue(&key, Instant::now()) else {
                continue;
            };
            let covers = self.clone();
            tauri::async_runtime::spawn(async move {
                let resolved = covers.look_up(&key, &title, ticket).await;
                if let Some(resolved) = resolved
                    && let Err(err) = covers.inner.app.emit(COVERS_UPDATED_EVENT, resolved)
                {
                    tracing::warn!(error = %err, "could not emit catalog-covers-updated");
                }
            });
        }
        Ok(known)
    }

    fn lookups(&self) -> std::sync::MutexGuard<'_, Lookups> {
        self.inner.lookups.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// One title, start to end. `None`: dropped unasked, the page has moved on.
    async fn look_up(&self, key: &str, title: &str, ticket: u64) -> Option<CoverResolved> {
        let Ok(_slot) = self.inner.permits.acquire().await else {
            self.lookups().finish(key, false, Instant::now());
            return Some(CoverResolved { key: key.to_owned(), image_path: None });
        };
        if !self.lookups().still_wanted(ticket) {
            self.lookups().finish(key, false, Instant::now());
            return None;
        }
        let found = self.find(key, title).await;
        let failed = found.is_err();
        // Stored first: a request in between finds the answer, not an empty queue.
        let image_path = record(&self.inner.db, key, found).await;
        self.lookups().finish(key, failed, Instant::now());
        Some(CoverResolved { key: key.to_owned(), image_path })
    }

    async fn find(&self, key: &str, title: &str) -> AppResult<Outcome> {
        let Some(app_id) = find_app(title, |term| self.search(term)).await? else {
            return Ok(Outcome::NotFound { app_id: None });
        };
        let mut path = self.store_first(key, POSTERS.map(|file| format!("{CDN}/{app_id}/{file}")).into()).await?;
        if path.is_none() {
            let mut others = self.hashed_pictures(app_id).await?;
            others.push(format!("{CDN}/{app_id}/{HEADER}"));
            path = self.store_first(key, others).await?;
        }
        Ok(match path {
            Some(path) => Outcome::Found { app_id, path },
            None => Outcome::NotFound { app_id: Some(app_id) },
        })
    }

    /// Stores the first of `urls` that exists and is a picture; its local path.
    async fn store_first(&self, key: &str, urls: Vec<String>) -> AppResult<Option<String>> {
        for url in urls {
            let bytes = match net::fetch(&self.inner.http, &url, MAX_PICTURE_BYTES, &Validators::default()).await {
                Ok(fetched) => fetched.body.unwrap_or_default(),
                Err(AppError::Net(NetError::Status(404))) => continue,
                Err(err) => return Err(err),
            };
            let Ok(jpeg) = tauri::async_runtime::spawn_blocking(move || shrink(&bytes)).await? else {
                continue; // not a picture after all: try the next kind
            };
            let path = self.inner.dir.join(format!("{}.jpg", file_stem(key)));
            write_atomically(&path, &jpeg).await?;
            return Ok(Some(path.to_string_lossy().into_owned()));
        }
        Ok(None)
    }

    async fn search(&self, term: String) -> AppResult<Vec<(u32, String)>> {
        parse_search(&self.ask(STORE_SEARCH, &[("term", &term), ("l", "english"), ("cc", "US")]).await?)
    }

    /// Addresses of the app's pictures that live under a hashed path.
    async fn hashed_pictures(&self, app_id: u32) -> AppResult<Vec<String>> {
        let input = serde_json::json!({
            "ids": [{ "appid": app_id }],
            "context": { "language": "english", "country_code": "US" },
            "data_request": { "include_assets": true },
        });
        let body = self.ask(STORE_ITEMS, &[("input_json", &input.to_string())]).await?;
        Ok(parse_assets(&body)?.into_iter().map(|file| format!("{ASSETS}/{app_id}/{file}")).collect())
    }

    /// The body of one spaced-out Steam API request.
    async fn ask(&self, address: &str, params: &[(&str, &str)]) -> AppResult<Vec<u8>> {
        {
            let mut last = self.inner.last_request.lock().await;
            if let Some(wait) = last.map(|at| REQUEST_SPACING.saturating_sub(at.elapsed())).filter(|w| !w.is_zero()) {
                tokio::time::sleep(wait).await;
            }
            *last = Some(Instant::now());
        }
        let url = reqwest::Url::parse_with_params(address, params).map_err(|_| AppError::InvalidInput("Geçersiz arama".into()))?;
        let fetched = net::fetch(&self.inner.http, url.as_str(), MAX_ANSWER_BYTES, &Validators::default()).await?;
        Ok(fetched.body.unwrap_or_default())
    }
}

/// Remembers how a lookup ended and gives the cover's local path. A failure
/// is no answer: nothing is stored, so the next page view asks again.
async fn record(db: &Db, key: &str, found: AppResult<Outcome>) -> Option<String> {
    let (app_id, path) = match found {
        Ok(Outcome::Found { app_id, path }) => (Some(app_id), Some(path)),
        Ok(Outcome::NotFound { app_id }) => (app_id, None),
        Err(err) => {
            tracing::debug!(error = %err, "catalog cover lookup failed; not remembered");
            return None;
        }
    };
    let (stored_key, stored_path) = (key.to_owned(), path.clone());
    if let Err(err) = db.run(move |c| repo::set_cover(c, &stored_key, app_id, stored_path.as_deref(), unix_now())).await {
        tracing::warn!(error = %err, "could not record a catalog cover");
    }
    path
}

/// The app named `title`: from its own search, else from searches for the
/// other names it may have. Every list is compared with the full title, so a
/// short name (`Castlevania`) cannot bring in another game of the series; a
/// term that stands alone (`Meltdown Crew` of `Meltdown Crew 192`) may also
/// be met exactly.
async fn find_app<F, Fut>(title: &str, search: F) -> AppResult<Option<u32>>
where
    F: Fn(String) -> Fut,
    Fut: Future<Output = AppResult<Vec<(u32, String)>>>,
{
    for query in cover_queries(title) {
        let results = search(query.term.clone()).await?;
        let exact = || results.iter().find(|(_, name)| query.stands_alone && same_game(&query.term, name)).map(|(id, _)| *id);
        if let Some(id) = pick_app(title, &results).or_else(exact) {
            return Ok(Some(id));
        }
    }
    Ok(None)
}

#[derive(Deserialize)]
struct SearchAnswer {
    items: Vec<SearchItem>,
}

#[derive(Deserialize)]
struct SearchItem {
    #[serde(rename = "type", default)]
    kind: String,
    #[serde(default)]
    name: String,
    #[serde(default)]
    id: Option<u32>,
}

/// `(app id, name)` of the games in a store search answer. Anything but such
/// an answer (a busy page, `null`) is an error, not "no results".
pub fn parse_search(body: &[u8]) -> AppResult<Vec<(u32, String)>> {
    let answer: SearchAnswer = serde_json::from_slice(body).map_err(|_| unreadable())?;
    Ok(answer.items.into_iter().filter(|i| i.kind == "app").filter_map(|i| Some((i.id?, i.name))).collect())
}

fn unreadable() -> AppError {
    AppError::Remote("Steam yanıtı okunamadı".into())
}

#[derive(Deserialize)]
struct ItemsAnswer {
    response: ItemsResponse,
}

#[derive(Deserialize)]
struct ItemsResponse {
    #[serde(default)]
    store_items: Vec<StoreItem>,
}

#[derive(Deserialize)]
struct StoreItem {
    #[serde(default)]
    assets: Option<Assets>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Assets {
    library_capsule_2x: Option<String>,
    library_capsule: Option<String>,
    header: Option<String>,
}

/// The app's picture files (`<hash>/library_capsule.jpg`), best first.
pub fn parse_assets(body: &[u8]) -> AppResult<Vec<String>> {
    let answer: ItemsAnswer = serde_json::from_slice(body).map_err(|_| unreadable())?;
    let assets = answer.response.store_items.into_iter().next().and_then(|item| item.assets).unwrap_or_default();
    let files = [assets.library_capsule_2x, assets.library_capsule, assets.header];
    Ok(files.into_iter().flatten().filter(|file| is_asset_file(file)).collect())
}

/// `<hex hash>/<name>.jpg`, or just the name: nothing that could lead the
/// address out of the app's folder.
fn is_asset_file(file: &str) -> bool {
    let (hash, name) = file.split_once('/').unwrap_or(("0", file));
    let plain = |c: char| c.is_ascii_alphanumeric() || c == '_';
    !hash.is_empty()
        && hash.chars().all(|c| c.is_ascii_hexdigit())
        && name.strip_suffix(".jpg").is_some_and(|stem| !stem.is_empty() && stem.chars().all(plain))
}

/// The best-named result, or `None` when none shares every word of `title`
/// (or each is a companion product: soundtrack, demo, SDK…). Ties keep
/// Steam's own order.
pub fn pick_app(title: &str, results: &[(u32, String)]) -> Option<u32> {
    let mut best: Option<(u32, u32)> = None;
    for (id, name) in results {
        if let Some(score) = match_score(title, name).filter(|&s| s >= MIN_SCORE)
            && best.is_none_or(|(_, top)| score > top)
        {
            best = Some((*id, score));
        }
    }
    best.map(|(id, _)| id)
}

/// Decodes `bytes` (refusing huge pictures first), fits it into
/// [`MAX_WIDTH`] and returns a JPEG.
pub fn shrink(bytes: &[u8]) -> AppResult<Vec<u8>> {
    let reader = ImageReader::new(Cursor::new(bytes)).with_guessed_format()?;
    let (w, h) = reader.into_dimensions()?;
    if w == 0 || h == 0 || w > MAX_SOURCE_SIDE || h > MAX_SOURCE_SIDE || u64::from(w) * u64::from(h) > MAX_SOURCE_PIXELS {
        return Err(AppError::InvalidInput("Görsel çok büyük".into()));
    }
    let decoded = image::load_from_memory(bytes)?;
    let fitted = if w > MAX_WIDTH { decoded.thumbnail(MAX_WIDTH, MAX_SOURCE_SIDE) } else { decoded };
    let mut out = Vec::new();
    JpegEncoder::new_with_quality(&mut out, JPEG_QUALITY).encode_image(&fitted.to_rgb8())?;
    Ok(out)
}

/// A stable file name for a cover key.
pub fn file_stem(key: &str) -> String {
    use sha2::{Digest, Sha256};
    Sha256::digest(key.as_bytes()).iter().take(8).map(|b| format!("{b:02x}")).collect()
}

/// Writes next to `path` and renames, so a card never loads half a file.
async fn write_atomically(path: &std::path::Path, bytes: &[u8]) -> AppResult<()> {
    let partial = path.with_extension("part");
    tokio::fs::write(&partial, bytes).await?;
    tokio::fs::rename(&partial, path).await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const MIDNIGHT: &str = "Castlevania: Belmont's Curse – Midnight Edition";

    type Results = Vec<(u32, String)>;

    /// What Steam really answers an edition it does not know: best-sellers.
    fn unrelated() -> Results {
        vec![(730, "Counter-Strike 2".into()), (230_410, "Warframe".into())]
    }

    /// Runs `find_app` over `answer`, with the terms it asked for.
    async fn ask(title: &str, answer: impl Fn(&str) -> AppResult<Results>) -> (AppResult<Option<u32>>, Vec<String>) {
        let asked = Mutex::new(Vec::new());
        let found = find_app(title, |term| {
            let reply = answer(&term);
            asked.lock().unwrap_or_else(PoisonError::into_inner).push(term);
            async move { reply }
        })
        .await;
        (found, asked.into_inner().unwrap_or_else(PoisonError::into_inner))
    }

    #[tokio::test]
    async fn an_unknown_edition_is_searched_again_by_its_base_name() -> AppResult<()> {
        let belmont = || vec![(5_000_760, "Castlevania: Belmont's Curse Demo".to_owned()), (4_231_820, "Castlevania: Belmont's Curse".to_owned())];
        let (found, asked) = ask(MIDNIGHT, |term| Ok(if term.contains("Midnight") { unrelated() } else { belmont() })).await;
        assert_eq!(found?, Some(4_231_820));
        assert_eq!(asked, [MIDNIGHT, "Castlevania: Belmont's Curse"]);

        let (found, asked) = ask("Castlevania: Belmont's Curse", |_| Ok(belmont())).await;
        assert_eq!((found?, asked.len()), (Some(4_231_820), 1), "no second search when the first one fits");
        Ok(())
    }

    #[tokio::test]
    async fn the_shorter_name_does_not_bring_in_another_game_of_the_series() -> AppResult<()> {
        let series = || vec![(2_369_900, "Castlevania Dominus Collection".to_owned()), (4_231_820, "Castlevania: Belmont's Curse".to_owned())];
        let (found, asked) = ask("Castlevania: Harmony of Despair", |_| Ok(series())).await;
        assert_eq!((found?, asked.len()), (None, 2));
        let (found, asked) = ask("Some Unknown Game", |_| Ok(unrelated())).await;
        assert_eq!((found?, asked.len()), (None, 1), "nothing to shorten, no second search");
        Ok(())
    }

    /// Steam answers both full names with nothing (checked 2026-12-16).
    #[tokio::test]
    async fn a_bundle_gets_the_cover_of_its_game() -> AppResult<()> {
        let silksong = || vec![(1_030_300, "Hollow Knight: Silksong".to_owned()), (3_928_720, "Hollow Knight: Silksong - Official Soundtrack".to_owned())];
        let (found, asked) =
            ask("Hollow Knight: Silksong & Soundtrack Bundle", |term| Ok(if term == "Hollow Knight: Silksong" { silksong() } else { Vec::new() })).await;
        assert_eq!((found?, asked.len()), (Some(1_030_300), 2), "the game, not its soundtrack");

        let le_mans = || vec![(3_260_810, "Le Mans Ultimate - 2024 Pack 3".to_owned()), (2_399_420, "Le Mans Ultimate".to_owned())];
        let (found, asked) =
            ask("Le Mans Ultimate: WEC Full Access Bundle", |term| Ok(if term == "Le Mans Ultimate" { le_mans() } else { Vec::new() })).await;
        assert_eq!((found?, asked.len()), (Some(2_399_420), 2), "the game, not one of its packs");
        Ok(())
    }

    /// `Some(status)` of the stored row, `None` when there is none.
    fn stored(db: &Db, key: &'static str) -> AppResult<Option<String>> {
        use rusqlite::OptionalExtension;
        db.run_blocking(|c| Ok(c.query_row("SELECT status FROM catalog_covers WHERE normalized_title = ?1", [key], |r| r.get(0)).optional()?))
    }

    #[tokio::test]
    async fn a_temporary_failure_is_never_remembered_as_not_found() -> AppResult<()> {
        let db = Db::open_in_memory()?;
        let outcome = |found: AppResult<Option<u32>>| found.map(|app_id| Outcome::NotFound { app_id });
        for failure in [NetError::Timeout, NetError::Connect, NetError::Other, NetError::Status(429), NetError::Status(503), NetError::CloudflareChallenge] {
            let (found, asked) = ask(MIDNIGHT, |_| Err(failure.into())).await;
            assert_eq!(asked.len(), 1, "a failed search is not repeated with another name");
            assert_eq!(record(&db, "k", outcome(found)).await, None);
            assert_eq!(stored(&db, "k")?, None, "{failure:?} on the first search");

            let (found, _) = ask(MIDNIGHT, |term| if term.contains("Midnight") { Ok(Vec::new()) } else { Err(failure.into()) }).await;
            assert_eq!(record(&db, "k", outcome(found)).await, None);
            assert_eq!(stored(&db, "k")?, None, "{failure:?} on the second search");
        }
        let (found, _) = ask(MIDNIGHT, |_| parse_search(b"<html>busy</html>")).await;
        record(&db, "k", outcome(found)).await;
        assert_eq!(stored(&db, "k")?, None, "a 200 that is no search answer");

        let (found, _) = ask(MIDNIGHT, |_| parse_search(br#"{"total":0,"items":[]}"#)).await;
        assert_eq!(record(&db, "k", outcome(found)).await, None);
        assert_eq!(stored(&db, "k")?.as_deref(), Some("not_found"), "Steam answered: no such game");
        let path = record(&db, "k", Ok(Outcome::Found { app_id: 1, path: "C:\\c.jpg".into() })).await;
        assert_eq!((path.as_deref(), stored(&db, "k")?.as_deref()), (Some("C:\\c.jpg"), Some("found")));
        Ok(())
    }

    #[test]
    fn newer_apps_name_their_pictures_and_only_safe_paths_pass() -> AppResult<()> {
        let body = br#"{"response":{"store_items":[{"appid":4231820,"assets":{
            "asset_url_format":"steam/apps/4231820/${FILENAME}?t=1","header":"6b65ae/header.jpg",
            "library_capsule":"a29647/library_capsule.jpg","library_capsule_2x":"a29647/library_capsule_2x.jpg"}}]}}"#;
        assert_eq!(parse_assets(body)?, ["a29647/library_capsule_2x.jpg", "a29647/library_capsule.jpg", "6b65ae/header.jpg"]);
        let odd = br#"{"response":{"store_items":[{"assets":{"library_capsule_2x":"../../x.jpg","library_capsule":"a/b/c.jpg","header":"header.jpg"}}]}}"#;
        assert_eq!(parse_assets(odd)?, ["header.jpg"]);
        for bad in ["//evil.test/a.jpg", "ab/..jpg", "ab/a.jpg?x=.jpg", "ab/a.png", "/a.jpg", "zz/a.jpg", ".jpg", "ab\\a.jpg"] {
            assert!(!is_asset_file(bad), "{bad}");
        }
        assert!(parse_assets(br#"{"response":{"store_items":[{"appid":1}]}}"#)?.is_empty(), "an app without pictures");
        assert!(parse_assets(br#"{"response":{}}"#)?.is_empty());
        assert!(parse_assets(b"<html>busy</html>").is_err());
        Ok(())
    }

    #[test]
    fn store_answers_list_only_games() -> AppResult<()> {
        let body = br#"{"total":3,"items":[
            {"type":"app","name":"Hades II","id":1145350,"tiny_image":"x"},
            {"type":"sub","name":"Hades Bundle","id":9},
            {"type":"app","name":"Hades","id":1145360}
        ]}"#;
        assert_eq!(parse_search(body)?, [(1_145_350, "Hades II".to_owned()), (1_145_360, "Hades".to_owned())]);
        assert!(parse_search(br#"{"total":0,"items":[]}"#)?.is_empty());
        for no_answer in [&b"<html>busy</html>"[..], b"null", b"", br#"{"success":false}"#] {
            assert!(parse_search(no_answer).is_err());
        }
        Ok(())
    }

    #[test]
    fn the_closest_name_wins_and_companions_lose() {
        let results = vec![
            (1, "Hades II Soundtrack".to_owned()),
            (2, "Hades II".to_owned()),
            (3, "Hades".to_owned()),
        ];
        assert_eq!(pick_app("Hades II", &results), Some(2));
        assert_eq!(pick_app("Hades", &results), Some(3));
        assert_eq!(pick_app("Elden Ring", &[(4, "ELDEN RING NIGHTREIGN".into()), (5, "ELDEN RING".into())]), Some(5));
        assert_eq!(pick_app("Grand Theft Auto V", &[(6, "Grand Theft Auto V Enhanced".into())]), Some(6));
        assert_eq!(pick_app("Totally Unknown Game", &[(7, "Unknown Soldier".into())]), None, "not every word");
        assert_eq!(pick_app("Anything", &[]), None);
    }

    #[test]
    fn posters_are_shrunk_to_card_size() -> AppResult<()> {
        let png = |w: u32, h: u32| -> AppResult<Vec<u8>> {
            let img = image::RgbImage::from_pixel(w, h, image::Rgb([20, 40, 200]));
            let mut out = Vec::new();
            image::DynamicImage::ImageRgb8(img).write_to(&mut Cursor::new(&mut out), image::ImageFormat::Png)?;
            Ok(out)
        };
        let jpeg = shrink(&png(1200, 1800)?)?;
        assert_eq!(&jpeg[..2], &[0xFF, 0xD8]);
        let size = ImageReader::new(Cursor::new(&jpeg)).with_guessed_format()?.into_dimensions()?;
        assert_eq!(size, (480, 720), "2:3 kept");
        let small = ImageReader::new(Cursor::new(shrink(&png(300, 450)?)?)).with_guessed_format()?.into_dimensions()?;
        assert_eq!(small, (300, 450), "never enlarged");
        assert!(shrink(&png(9_000, 2)?).is_err());
        assert!(shrink(b"not a picture").is_err());
        Ok(())
    }

    #[test]
    fn only_the_newest_lookups_are_made_and_a_failure_waits() {
        let start = Instant::now();
        let mut lookups = Lookups::default();
        let first = lookups.enqueue("a", start);
        assert_eq!(first, Some(1));
        assert_eq!(lookups.enqueue("a", start), None, "already queued");
        for n in 0..STILL_WANTED {
            assert!(lookups.enqueue(&format!("k{n}"), start).is_some());
        }
        assert!(first.is_some_and(|t| lookups.still_wanted(t)), "{STILL_WANTED} newer ones: still on the page");
        assert!(lookups.enqueue("one more", start).is_some());
        assert!(first.is_some_and(|t| !lookups.still_wanted(t)), "the page was left");
        assert!(lookups.still_wanted(lookups.asked));

        lookups.finish("a", true, start);
        assert_eq!(lookups.enqueue("a", start + Duration::from_secs(60)), None, "failed a minute ago");
        let later = start + FAILURE_PAUSE;
        assert!(lookups.enqueue("a", later).is_some(), "asked again after the pause");
        lookups.finish("a", false, later);
        assert!(lookups.enqueue("a", later).is_some(), "an answer or a drop leaves no pause");
        assert!(lookups.failed.is_empty(), "expired failures are let go");
    }

    #[test]
    fn file_names_are_stable_per_title() {
        assert_eq!(file_stem("hades 2"), file_stem("hades 2"));
        assert_ne!(file_stem("hades 2"), file_stem("hades"));
        assert_eq!(file_stem("x").len(), 16);
    }
}
