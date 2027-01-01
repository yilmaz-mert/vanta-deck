//! Lazy Steam covers for catalog cards.
//!
//! Never a sweep over the catalog: only the clean titles of the page on
//! screen are asked for (`catalog_resolve_covers`, ≤ 24). Each title is
//! looked up once and the answer is shared by every entry with that name
//! (`catalog_covers`); "no cover" is asked again after a week.
//!
//! A lookup (at most [`LOOKUPS_AT_ONCE`], Steam requests spaced out):
//! 1. The store search picks an app id by name (`core::title::match_score`).
//!    When no result fits — Steam answers an unknown edition with unrelated
//!    best-sellers — it is asked again for the other names
//!    `title_clean::cover_queries` can think of (at most three more).
//! 2. The 2:3 library poster is downloaded from its classic address. Newer
//!    apps keep their pictures under a hashed path instead, which
//!    `IStoreBrowseService` names. An app without a poster gets its header.
//!    A game Steam does not have gets the picture of the catalog's own source
//!    (`repo::site_cover`), from whatever server the site keeps it on.
//! 3. It is decoded, shrunk to ≤ 480 px wide and stored as JPEG under
//!    `$APPDATA/catalog-images/`.
//!
//! Only an answer is remembered: a timeout, a refusal (`429`, `5xx`…) or an
//! unreadable reply leaves no `not_found` behind ([`record`]). Such a failure
//! is kept in memory for [`FAILURE_PAUSE`] instead, so a page visited again
//! does not queue the same lookups at once ([`Lookups`]).
//!
//! Only what is on screen waits: each request names the cards shown now, from
//! the top, and takes the place of whatever still waited for the cards before
//! (half a word typed brings a page of its own). Those are let go without a
//! request and without an event; the page asks again when it shows them again.
//!
//! Every address but that last one is on a fixed Steam host; all are fetched through `core::net`;
//! nothing remote reaches the webview, which gets the local path in
//! `vanta://catalog-covers-updated`.

use std::collections::{HashMap, HashSet, VecDeque};
use std::future::Future;
use std::io::Cursor;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use image::ImageReader;
use image::codecs::jpeg::JpegEncoder;
use tauri::{AppHandle, Emitter};

use super::model::CoverResolved;
use super::repo::{self, CoverTarget};
use super::title_clean::{cover_queries, same_game};
use crate::core::clock::unix_now;
use crate::core::db::Db;
use crate::core::error::{AppError, AppResult};
use crate::core::net::{self, NetError, Validators};
use crate::core::steam_pictures::{STORE_ITEMS, STORE_SEARCH, assets_query, classic, hashed, parse_assets, parse_search};
use crate::core::title::match_score;

/// Pushed for every finished lookup: `{ key, imagePath | null }`.
pub const COVERS_UPDATED_EVENT: &str = "vanta://catalog-covers-updated";

/// The 2:3 library poster at its classic address: large, then normal.
const POSTERS: [&str; 2] = ["library_600x900_2x.jpg", "library_600x900.jpg"];
/// The wide store picture: better than nothing.
const HEADER: &str = "header.jpg";
const LOOKUPS_AT_ONCE: usize = 6;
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
    last_request: tokio::sync::Mutex<Option<Instant>>,
    lookups: Mutex<Lookups>,
}

/// The lookup queue's bookkeeping (pure: no network, no clock of its own).
#[derive(Default)]
struct Lookups {
    /// The cards on screen without an answer yet, from the top.
    waiting: VecDeque<CoverTarget>,
    /// Keys being looked up: a second request for one waits for the first's event.
    running: HashSet<String>,
    /// Counts the requests; the newest one is what is on screen.
    requests: u64,
    /// Keys whose last lookup failed, and when.
    failed: HashMap<String, Instant>,
}

impl Lookups {
    /// A new request came in; its number.
    fn asked(&mut self) -> u64 {
        self.requests += 1;
        self.requests
    }

    /// `targets` are what request `number` still needs: they wait instead of
    /// what waited before, but for those already on their way and those that
    /// failed less than [`FAILURE_PAUSE`] ago. A request that a newer one has
    /// overtaken changes nothing.
    fn show(&mut self, number: u64, targets: Vec<CoverTarget>, now: Instant) {
        if number != self.requests {
            return;
        }
        self.failed.retain(|_, at| now.saturating_duration_since(*at) < FAILURE_PAUSE);
        self.waiting = targets.into_iter().filter(|t| !self.running.contains(&t.key) && !self.failed.contains_key(&t.key)).collect();
    }

    /// The next one to look up, while there is room for one more.
    fn next(&mut self) -> Option<CoverTarget> {
        if self.running.len() >= LOOKUPS_AT_ONCE {
            return None;
        }
        let target = self.waiting.pop_front()?;
        self.running.insert(target.key.clone());
        Some(target)
    }

    /// `key`'s lookup ended; `failed`: Steam gave no answer.
    fn finish(&mut self, key: &str, failed: bool, now: Instant) {
        self.running.remove(key);
        if failed {
            self.failed.insert(key.to_owned(), now);
        }
    }
}

/// How one lookup ended, once Steam answered.
enum Outcome {
    /// Without an app it is the source's own picture.
    Found { app_id: Option<u32>, path: String },
    /// Steam has no app by that name, or none with a picture, nor has the source.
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
                last_request: tokio::sync::Mutex::new(None),
                lookups: Mutex::new(Lookups::default()),
            }),
        }
    }

    /// `keys` are the cards on screen, from the top. The covers already known
    /// come back now; the rest are looked up in the background and announced
    /// one by one, unless the next request comes first.
    pub async fn resolve(&self, keys: Vec<String>) -> AppResult<Vec<CoverResolved>> {
        let now = unix_now();
        let number = self.lookups().asked();
        let (known, wanted) = self
            .inner
            .db
            .run(move |c| {
                let mut known = Vec::new();
                let mut wanted = Vec::new();
                let mut targets = repo::cover_targets(c, &keys)?;
                targets.sort_by_key(|t| keys.iter().position(|key| *key == t.key));
                for target in targets {
                    match repo::cached_cover(c, &target.key, now)? {
                        Some(image_path) => known.push(CoverResolved { key: target.key, image_path }),
                        None => wanted.push(target),
                    }
                }
                Ok((known, wanted))
            })
            .await?;
        self.lookups().show(number, wanted, Instant::now());
        self.start_waiting();
        Ok(known)
    }

    /// Starts as many of the waiting lookups as there is room for; each one
    /// that ends makes room for the next.
    fn start_waiting(&self) {
        loop {
            let Some(target) = self.lookups().next() else { return };
            let covers = self.clone();
            tauri::async_runtime::spawn(async move {
                let resolved = covers.look_up(&target).await;
                covers.start_waiting();
                if let Err(err) = covers.inner.app.emit(COVERS_UPDATED_EVENT, resolved) {
                    tracing::warn!(error = %err, "could not emit catalog-covers-updated");
                }
            });
        }
    }

    fn lookups(&self) -> std::sync::MutexGuard<'_, Lookups> {
        self.inner.lookups.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// One title, start to end.
    async fn look_up(&self, target: &CoverTarget) -> CoverResolved {
        let key = target.key.as_str();
        let found = self.find(target).await;
        let failed = found.is_err();
        // Stored first: a request in between finds the answer, not an empty queue.
        let image_path = record(&self.inner.db, key, found).await;
        self.lookups().finish(key, failed, Instant::now());
        CoverResolved { key: key.to_owned(), image_path }
    }

    async fn find(&self, target: &CoverTarget) -> AppResult<Outcome> {
        let on_steam = self.find_on_steam(&target.key, &target.title).await?;
        let Outcome::NotFound { app_id } = on_steam else { return Ok(on_steam) };
        // Read only now: the tool may have brought it while Steam was asked.
        let key = target.key.clone();
        let Some(url) = self.inner.db.run(move |c| repo::site_cover(c, &key)).await? else { return Ok(on_steam) };
        let own = match self.store_first(&target.key, vec![url]).await {
            // The picture is gone for good, or its server will not give it to us.
            Err(AppError::Net(NetError::Status(400..=428 | 430..=499) | NetError::CloudflareChallenge | NetError::TooLarge(_) | NetError::Redirect)) => None,
            own => own?,
        };
        Ok(own.map_or(on_steam, |path| Outcome::Found { app_id, path }))
    }

    async fn find_on_steam(&self, key: &str, title: &str) -> AppResult<Outcome> {
        let Some(app_id) = find_app(title, |term| self.search(term)).await? else {
            return Ok(Outcome::NotFound { app_id: None });
        };
        let mut path = self.store_first(key, POSTERS.map(|file| classic(app_id, file)).into()).await?;
        if path.is_none() {
            let mut others = self.hashed_pictures(app_id).await?;
            others.push(classic(app_id, HEADER));
            path = self.store_first(key, others).await?;
        }
        Ok(match path {
            Some(path) => Outcome::Found { app_id: Some(app_id), path },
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
        let body = self.ask(STORE_ITEMS, &[("input_json", &assets_query(app_id))]).await?;
        let found = parse_assets(&body)?;
        let best_first = [found.library_capsule_2x, found.library_capsule, found.header];
        Ok(best_first.into_iter().flatten().map(|file| hashed(app_id, &file)).collect())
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
        Ok(Outcome::Found { app_id, path }) => (app_id, Some(path)),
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
        let path = record(&db, "k", Ok(Outcome::Found { app_id: Some(1), path: "C:\\c.jpg".into() })).await;
        assert_eq!((path.as_deref(), stored(&db, "k")?.as_deref()), (Some("C:\\c.jpg"), Some("found")));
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

    fn targets<S: ToString>(keys: impl IntoIterator<Item = S>) -> Vec<CoverTarget> {
        keys.into_iter().map(|key| CoverTarget { key: key.to_string(), title: String::new() }).collect()
    }

    /// Everything there is room for now, in its order.
    fn started(lookups: &mut Lookups) -> Vec<String> {
        std::iter::from_fn(|| lookups.next()).map(|t| t.key).collect()
    }

    /// Typing "graveyard keeper": the page "gra" brought must not come first.
    #[test]
    fn what_is_on_screen_now_goes_before_what_was() {
        let now = Instant::now();
        let mut lookups = Lookups::default();
        let half = lookups.asked();
        lookups.show(half, targets(0..24), now);
        assert_eq!(started(&mut lookups), ["0", "1", "2", "3", "4", "5"], "from the top, as many as there is room for");

        let (late, whole) = (lookups.asked(), lookups.asked());
        lookups.show(whole, targets(["keeper", "5", "keeper 2"]), now);
        lookups.show(late, targets(["old"]), now);
        assert!(started(&mut lookups).is_empty(), "no room yet");
        lookups.finish("0", false, now);
        assert_eq!(started(&mut lookups), ["keeper"]);
        lookups.finish("1", false, now);
        lookups.finish("2", false, now);
        assert_eq!(started(&mut lookups), ["keeper 2"], "5 is on its way already; the rest of the first page and an overtaken request are let go");

        let back = lookups.asked();
        lookups.show(back, targets(["7", "keeper"]), now);
        assert_eq!(started(&mut lookups), ["7"], "let go is not forgotten: it is looked up when it is shown again");
        for shown in [targets(["8"]), Vec::new()] {
            let number = lookups.asked();
            lookups.show(number, shown, now);
        }
        lookups.finish("7", false, now);
        assert!(started(&mut lookups).is_empty(), "everything on screen has its cover");
    }

    #[test]
    fn a_failed_lookup_waits_before_the_next() {
        let start = Instant::now();
        let mut lookups = Lookups::default();
        let ask = |lookups: &mut Lookups, now| {
            let number = lookups.asked();
            lookups.show(number, targets(["a"]), now);
            started(lookups).len()
        };
        assert_eq!(ask(&mut lookups, start), 1);
        lookups.finish("a", true, start);
        assert_eq!(ask(&mut lookups, start + Duration::from_secs(60)), 0, "failed a minute ago");
        let later = start + FAILURE_PAUSE;
        assert_eq!(ask(&mut lookups, later), 1, "asked again after the pause");
        lookups.finish("a", false, later);
        assert_eq!(ask(&mut lookups, later), 1, "an answer leaves no pause");
        assert!(lookups.failed.is_empty(), "expired failures are let go");
    }

    #[test]
    fn file_names_are_stable_per_title() {
        assert_eq!(file_stem("hades 2"), file_stem("hades 2"));
        assert_ne!(file_stem("hades 2"), file_stem("hades"));
        assert_eq!(file_stem("x").len(), 16);
    }
}
