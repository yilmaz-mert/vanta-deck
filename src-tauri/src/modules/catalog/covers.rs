//! Lazy Steam covers for catalog cards.
//!
//! Never a sweep over the catalog: only the clean titles of the page on
//! screen are asked for (`catalog_resolve_covers`, ≤ 24). Each title is
//! looked up once and the answer is shared by every entry with that name
//! (`catalog_covers`); "no cover" is asked again after a week.
//!
//! A lookup (at most 3 at once, store searches spaced out): the Steam store
//! search picks an app id by name (`core::title::match_score`), then the
//! 2:3 library poster is downloaded (the header picture when the app has
//! none), decoded, shrunk to ≤ 480 px wide and stored as JPEG under
//! `$APPDATA/catalog-images/`. Both addresses are fixed Steam hosts fetched
//! through `core::net`; nothing remote reaches the webview, which gets the
//! local path in `vanta://catalog-covers-updated`.
//!
//! Pure parts (search answer, choosing, shrinking) are tested here.

use std::collections::HashSet;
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
use crate::core::clock::unix_now;
use crate::core::db::Db;
use crate::core::error::{AppError, AppResult};
use crate::core::net::{self, Validators};
use crate::core::title::match_score;

/// Pushed for every finished lookup: `{ key, imagePath | null }`.
pub const COVERS_UPDATED_EVENT: &str = "vanta://catalog-covers-updated";

const STORE_SEARCH: &str = "https://store.steampowered.com/api/storesearch/";
const CDN: &str = "https://cdn.akamai.steamstatic.com/steam/apps";
/// Tried in order: the 2:3 library poster (large, then normal), then the header.
const PICTURES: [&str; 3] = ["library_600x900_2x.jpg", "library_600x900.jpg", "header.jpg"];
const LOOKUPS_AT_ONCE: usize = 3;
/// Least time between two store searches.
const SEARCH_SPACING: Duration = Duration::from_millis(350);
const MAX_SEARCH_BYTES: usize = 512 * 1024;
const MAX_PICTURE_BYTES: usize = 4 * 1024 * 1024;
/// Stored width (the card shows ~200 px; 2× for high-DPI screens).
pub const MAX_WIDTH: u32 = 480;
const MAX_SOURCE_SIDE: u32 = 8_192;
const MAX_SOURCE_PIXELS: u64 = 40_000_000;
const JPEG_QUALITY: u8 = 82;
/// A result must share every word of the name (`match_score` > 300).
const MIN_SCORE: u32 = 301;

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
    last_search: tokio::sync::Mutex<Option<Instant>>,
    /// Keys being looked up now: a second request for one waits for the first's event.
    in_flight: Mutex<HashSet<String>>,
}

/// How one lookup ended.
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
                last_search: tokio::sync::Mutex::new(None),
                in_flight: Mutex::new(HashSet::new()),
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
            if !self.in_flight().insert(key.clone()) {
                continue;
            }
            let covers = self.clone();
            tauri::async_runtime::spawn(async move {
                let resolved = covers.look_up(&key, &title).await;
                covers.in_flight().remove(&key);
                if let Err(err) = covers.inner.app.emit(COVERS_UPDATED_EVENT, resolved) {
                    tracing::warn!(error = %err, "could not emit catalog-covers-updated");
                }
            });
        }
        Ok(known)
    }

    fn in_flight(&self) -> std::sync::MutexGuard<'_, HashSet<String>> {
        self.inner.in_flight.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// One title, start to end. A network failure is not remembered (the
    /// next page view asks again); an answer — found or not — is.
    async fn look_up(&self, key: &str, title: &str) -> CoverResolved {
        let Ok(_slot) = self.inner.permits.acquire().await else {
            return CoverResolved { key: key.to_owned(), image_path: None };
        };
        let outcome = match self.find(key, title).await {
            Ok(outcome) => outcome,
            Err(err) => {
                tracing::debug!(error = %err, "catalog cover lookup failed");
                return CoverResolved { key: key.to_owned(), image_path: None };
            }
        };
        let (app_id, path) = match outcome {
            Outcome::Found { app_id, path } => (Some(app_id), Some(path)),
            Outcome::NotFound { app_id } => (app_id, None),
        };
        let (stored_key, stored_path) = (key.to_owned(), path.clone());
        if let Err(err) = self.inner.db.run(move |c| repo::set_cover(c, &stored_key, app_id, stored_path.as_deref(), unix_now())).await {
            tracing::warn!(error = %err, "could not record a catalog cover");
        }
        CoverResolved { key: key.to_owned(), image_path: path }
    }

    async fn find(&self, key: &str, title: &str) -> AppResult<Outcome> {
        let results = self.search(title).await?;
        let Some(app_id) = pick_app(title, &results) else {
            return Ok(Outcome::NotFound { app_id: None });
        };
        for picture in PICTURES {
            let url = format!("{CDN}/{app_id}/{picture}");
            let bytes = match net::fetch(&self.inner.http, &url, MAX_PICTURE_BYTES, &Validators::default()).await {
                Ok(fetched) => fetched.body.unwrap_or_default(),
                Err(AppError::Remote(message)) if message.contains("404") => continue,
                Err(err) => return Err(err),
            };
            let Ok(jpeg) = tauri::async_runtime::spawn_blocking(move || shrink(&bytes)).await? else {
                continue; // not a picture after all: try the next kind
            };
            let path = self.inner.dir.join(format!("{}.jpg", file_stem(key)));
            write_atomically(&path, &jpeg).await?;
            return Ok(Outcome::Found { app_id, path: path.to_string_lossy().into_owned() });
        }
        Ok(Outcome::NotFound { app_id: Some(app_id) })
    }

    async fn search(&self, term: &str) -> AppResult<Vec<(u32, String)>> {
        {
            let mut last = self.inner.last_search.lock().await;
            if let Some(wait) = last.map(|at| SEARCH_SPACING.saturating_sub(at.elapsed())).filter(|w| !w.is_zero()) {
                tokio::time::sleep(wait).await;
            }
            *last = Some(Instant::now());
        }
        let url = reqwest::Url::parse_with_params(STORE_SEARCH, [("term", term), ("l", "english"), ("cc", "US")])
            .map_err(|_| AppError::InvalidInput("Geçersiz arama".into()))?;
        let fetched = net::fetch(&self.inner.http, url.as_str(), MAX_SEARCH_BYTES, &Validators::default()).await?;
        Ok(parse_search(&fetched.body.unwrap_or_default()))
    }
}

#[derive(Deserialize)]
struct SearchAnswer {
    #[serde(default)]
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

/// `(app id, name)` of the games in a store search answer.
pub fn parse_search(body: &[u8]) -> Vec<(u32, String)> {
    let Ok(answer) = serde_json::from_slice::<SearchAnswer>(body) else {
        return Vec::new();
    };
    answer.items.into_iter().filter(|i| i.kind == "app").filter_map(|i| Some((i.id?, i.name))).collect()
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

    #[test]
    fn store_answers_list_only_games() {
        let body = br#"{"total":3,"items":[
            {"type":"app","name":"Hades II","id":1145350,"tiny_image":"x"},
            {"type":"sub","name":"Hades Bundle","id":9},
            {"type":"app","name":"Hades","id":1145360}
        ]}"#;
        assert_eq!(parse_search(body), [(1_145_350, "Hades II".to_owned()), (1_145_360, "Hades".to_owned())]);
        assert!(parse_search(b"<html>busy</html>").is_empty());
        assert!(parse_search(br#"{"total":0}"#).is_empty());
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
    fn file_names_are_stable_per_title() {
        assert_eq!(file_stem("hades 2"), file_stem("hades 2"));
        assert_ne!(file_stem("hades 2"), file_stem("hades"));
        assert_eq!(file_stem("x").len(), 16);
    }
}
