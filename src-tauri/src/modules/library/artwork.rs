//! Cover / hero / logo images: SteamGridDB lookups and the local cache.
//!
//! # Interface
//! - [`SteamGridDb`] talks to the SteamGridDB v2 API with a caller-supplied
//!   key (the key lives in Credential Manager; this type never stores it).
//!   Without a key nobody calls it: the library works fine with no artwork.
//! - [`SteamGridDb::download`] only fetches from SteamGridDB's CDN over HTTPS
//!   (redirects may not leave SteamGridDB), streaming with a size cap.
//! - [`ArtworkStore`] owns `$APPDATA/covers/{game_id}/`: it validates image
//!   bytes (PNG / JPEG / WebP, bounded dimensions) before writing, shrinks
//!   pictures larger than any window shows them ([`ArtworkKind::largest`]),
//!   names files uniquely (so the webview never shows a stale cached image),
//!   and only ever deletes inside its own folder.
//!   [`ArtworkStore::shrink_stored`] does the same for a file from before.
//! - [`accent_hex`] turns pixels into the ambient-glow colour (pure).

use std::io::Cursor;
use std::path::{Path, PathBuf};
use std::time::Duration;

use image::codecs::jpeg::JpegEncoder;
use image::imageops::{self, FilterType};
use image::metadata::Orientation;
use image::{DynamicImage, ImageBuffer, ImageDecoder, ImageFormat, ImageReader, Rgba};
use reqwest::Url;
use serde::{Deserialize, Serialize};

use super::model::ArtworkKind;
use crate::core::error::{AppError, AppResult};
use crate::core::title::match_score;

const API_BASE: &str = "https://www.steamgriddb.com/api/v2";
/// Hosts images may be downloaded from. Must match the CSP `img-src` in
/// `tauri.conf.json` (thumbnails load from here in the picker).
const CDN_HOSTS: &[&str] = &["cdn2.steamgriddb.com"];
const API_HOST: &str = "www.steamgriddb.com";
const MAX_REDIRECTS: usize = 3;
const MAX_DOWNLOAD_BYTES: u64 = 25 * 1024 * 1024;
const MAX_LOCAL_BYTES: u64 = 40 * 1024 * 1024;
const MAX_DIMENSION: u32 = 8_192;
const JPEG_QUALITY: u8 = 90;
const STATIC_MIMES: &str = "image/png,image/jpeg,image/webp";
/// Retries of a request SteamGridDB answered with 429.
const MAX_RATE_LIMIT_RETRIES: u32 = 3;
const MAX_RETRY_WAIT: Duration = Duration::from_secs(30);
/// Images tried for one empty slot: the best one plus three stand-ins for
/// files over the size limits.
pub const MAX_CANDIDATES: usize = 4;
const TOO_BIG: &str = "Görsel çok büyük";

/// Best match first. Companion products (toolkits, soundtracks…) go last: the
/// picker can still offer them, the automatic lookup skips them.
pub fn rank_games(wanted: &str, games: Vec<SgdbGame>) -> Vec<SgdbGame> {
    let mut scored: Vec<(Option<u32>, SgdbGame)> = games.into_iter().map(|g| (match_score(wanted, &g.name), g)).collect();
    // Stable: equal scores keep SteamGridDB's order, verified entries first.
    scored.sort_by_key(|(score, g)| std::cmp::Reverse((*score, g.verified)));
    scored.into_iter().map(|(_, g)| g).collect()
}

/// `true` for the errors another candidate image may not have.
pub fn is_over_size_limit(err: &AppError) -> bool {
    match err {
        AppError::Image(image::ImageError::Limits(_)) => true,
        AppError::InvalidInput(message) => message == TOO_BIG,
        _ => false,
    }
}

/// Official or plain artwork before stylised variants, English or unmarked
/// before other languages, then the community's votes.
fn image_rank(image: &RawImage) -> (bool, bool, bool, i64) {
    let plain = !matches!(image.style.as_str(), "blurred" | "no_logo" | "material");
    let english = matches!(image.language.as_str(), "" | "en");
    (image.style == "official", plain, english, image.score + image.upvotes - image.downvotes)
}

/// How long to wait before retry number `attempt` (1-based) of a
/// rate-limited request; `None` = give up.
fn retry_delay(attempt: u32, retry_after_secs: Option<u64>) -> Option<Duration> {
    if attempt == 0 || attempt > MAX_RATE_LIMIT_RETRIES {
        return None;
    }
    let wait = retry_after_secs.map_or_else(|| Duration::from_secs(2 << (attempt - 1)), Duration::from_secs);
    Some(wait.min(MAX_RETRY_WAIT))
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SgdbGame {
    pub id: i64,
    pub name: String,
    /// Unix seconds, when SteamGridDB knows it.
    pub release_date: Option<i64>,
    pub verified: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ArtworkOption {
    pub id: i64,
    pub url: String,
    pub thumb: String,
    pub width: u32,
    pub height: u32,
}

#[derive(Deserialize)]
struct Envelope<T> {
    success: bool,
    #[serde(default = "Vec::new")]
    data: Vec<T>,
    #[serde(default)]
    errors: Vec<String>,
}

#[derive(Deserialize)]
struct RawGame {
    id: i64,
    name: String,
    release_date: Option<i64>,
    #[serde(default)]
    verified: bool,
}

#[derive(Deserialize)]
struct RawImage {
    id: i64,
    url: String,
    thumb: String,
    #[serde(default)]
    width: u32,
    #[serde(default)]
    height: u32,
    #[serde(default)]
    nsfw: bool,
    #[serde(default)]
    style: String,
    #[serde(default)]
    language: String,
    #[serde(default)]
    score: i64,
    #[serde(default)]
    upvotes: i64,
    #[serde(default)]
    downvotes: i64,
}

#[derive(Clone)]
pub struct SteamGridDb {
    http: reqwest::Client,
}

impl SteamGridDb {
    pub fn new() -> AppResult<Self> {
        let http = reqwest::Client::builder()
            .user_agent(concat!("VantaDeck/", env!("CARGO_PKG_VERSION")))
            .connect_timeout(Duration::from_secs(8))
            .timeout(Duration::from_secs(20))
            .redirect(reqwest::redirect::Policy::custom(|attempt| {
                let stays_on_sgdb = attempt.url().scheme() == "https"
                    && attempt.url().host_str().is_some_and(|h| h == API_HOST || CDN_HOSTS.contains(&h));
                if attempt.previous().len() >= MAX_REDIRECTS || !stays_on_sgdb {
                    attempt.stop()
                } else {
                    attempt.follow()
                }
            }))
            .build()?;
        Ok(Self { http })
    }

    fn url(segments: &[&str], query: &[(&str, &str)]) -> AppResult<Url> {
        let mut url = Url::parse(API_BASE).map_err(|e| AppError::InvalidInput(e.to_string()))?;
        url.path_segments_mut()
            .map_err(|()| AppError::InvalidInput("SteamGridDB adresi".into()))?
            .extend(segments);
        if !query.is_empty() {
            url.query_pairs_mut().extend_pairs(query);
        }
        Ok(url)
    }

    async fn get<T: serde::de::DeserializeOwned>(&self, key: &str, url: Url) -> AppResult<Vec<T>> {
        let mut attempt = 0;
        let response = loop {
            let response = self.http.get(url.clone()).bearer_auth(key).send().await?;
            if response.status() != reqwest::StatusCode::TOO_MANY_REQUESTS {
                break response;
            }
            attempt += 1;
            let retry_after = response
                .headers()
                .get(reqwest::header::RETRY_AFTER)
                .and_then(|v| v.to_str().ok())
                .and_then(|v| v.parse().ok());
            let Some(wait) = retry_delay(attempt, retry_after) else {
                return Err(AppError::Remote("SteamGridDB istek sınırı aşıldı; biraz sonra yeniden dene".into()));
            };
            tracing::warn!(wait_secs = wait.as_secs(), "SteamGridDB rate limit");
            tokio::time::sleep(wait).await;
        };
        let status = response.status();
        if status == reqwest::StatusCode::UNAUTHORIZED || status == reqwest::StatusCode::FORBIDDEN {
            return Err(AppError::Remote("SteamGridDB API anahtarı geçersiz".into()));
        }
        if status == reqwest::StatusCode::NOT_FOUND {
            return Ok(Vec::new());
        }
        let body: Envelope<T> = response.error_for_status()?.json().await?;
        if !body.success {
            let detail = body.errors.join(", ");
            return Err(AppError::Remote(format!("SteamGridDB isteği başarısız: {detail}")));
        }
        Ok(body.data)
    }

    /// `true` if SteamGridDB accepts `key`; `false` if it rejects it.
    /// Network failures are errors, not a verdict.
    pub async fn validate_key(&self, key: &str) -> AppResult<bool> {
        match self.search(key, "portal").await {
            Ok(_) => Ok(true),
            Err(AppError::Remote(_)) => Ok(false),
            Err(other) => Err(other),
        }
    }

    pub async fn search(&self, key: &str, term: &str) -> AppResult<Vec<SgdbGame>> {
        let term = term.trim();
        if term.is_empty() {
            return Ok(Vec::new());
        }
        let raw: Vec<RawGame> = self.get(key, Self::url(&["search", "autocomplete", term], &[])?).await?;
        let games = raw
            .into_iter()
            .map(|g| SgdbGame { id: g.id, name: g.name, release_date: g.release_date, verified: g.verified })
            .collect();
        Ok(rank_games(term, games))
    }

    pub async fn images(&self, key: &str, kind: ArtworkKind, sgdb_game_id: i64) -> AppResult<Vec<ArtworkOption>> {
        let id = sgdb_game_id.to_string();
        let url = match kind {
            ArtworkKind::Cover => Self::url(
                &["grids", "game", &id],
                &[("dimensions", "600x900"), ("types", "static"), ("mimes", STATIC_MIMES), ("nsfw", "false")],
            )?,
            ArtworkKind::Hero => {
                Self::url(&["heroes", "game", &id], &[("types", "static"), ("mimes", STATIC_MIMES), ("nsfw", "false")])?
            }
            ArtworkKind::Logo => Self::url(
                &["logos", "game", &id],
                &[("types", "static"), ("mimes", "image/png,image/webp"), ("nsfw", "false")],
            )?,
        };
        let mut raw: Vec<RawImage> = self.get(key, url).await?;
        raw.sort_by_key(|i| std::cmp::Reverse(image_rank(i)));
        Ok(raw
            .into_iter()
            .filter(|i| !i.nsfw && is_cdn_url(&i.url) && is_cdn_url(&i.thumb))
            .map(|i| ArtworkOption { id: i.id, url: i.url, thumb: i.thumb, width: i.width, height: i.height })
            .collect())
    }

    /// Downloads an image from SteamGridDB's CDN.
    pub async fn download(&self, url: &str) -> AppResult<Vec<u8>> {
        if !is_cdn_url(url) {
            return Err(AppError::InvalidInput("Yalnızca SteamGridDB görselleri indirilebilir".into()));
        }
        let mut response = self.http.get(url).send().await?;
        // A stopped redirect arrives as a 3xx: treat anything but 2xx as failure.
        if !response.status().is_success() {
            return Err(AppError::Remote(format!("Görsel indirilemedi (HTTP {})", response.status().as_u16())));
        }
        let too_big = || AppError::InvalidInput(TOO_BIG.into());
        if response.content_length().is_some_and(|len| len > MAX_DOWNLOAD_BYTES) {
            return Err(too_big());
        }
        // Stream so a missing/lying Content-Length cannot make us buffer more than the cap.
        let mut bytes = Vec::new();
        while let Some(chunk) = response.chunk().await? {
            if (bytes.len() + chunk.len()) as u64 > MAX_DOWNLOAD_BYTES {
                return Err(too_big());
            }
            bytes.extend_from_slice(&chunk);
        }
        Ok(bytes)
    }
}

/// HTTPS on a SteamGridDB CDN host, nothing else.
pub fn is_cdn_url(raw: &str) -> bool {
    Url::parse(raw).is_ok_and(|url| url.scheme() == "https" && url.host_str().is_some_and(|h| CDN_HOSTS.contains(&h)))
}

/// A validated image written into the cache.
pub struct StoredImage {
    pub path: String,
    /// Ambient colour for covers and heroes; `None` for logos or grey images.
    pub accent: Option<String>,
}

/// A picture's format, refusing what the cache does not take.
fn format_of(bytes: &[u8]) -> AppResult<ImageFormat> {
    match image::guess_format(bytes)? {
        format @ (ImageFormat::Png | ImageFormat::Jpeg | ImageFormat::WebP) => Ok(format),
        _ => Err(AppError::InvalidInput("Desteklenen biçimler: PNG, JPEG, WebP".into())),
    }
}

/// Decodes within the limits, the way up the file says (a photo's EXIF note).
fn decode(bytes: &[u8], format: ImageFormat) -> AppResult<DynamicImage> {
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(MAX_DIMENSION);
    limits.max_image_height = Some(MAX_DIMENSION);
    limits.max_alloc = Some(256 * 1024 * 1024);
    let mut reader = ImageReader::with_format(Cursor::new(bytes), format);
    reader.limits(limits.clone());
    let mut decoder = reader.into_decoder()?;
    limits.reserve(decoder.total_bytes())?;
    let orientation = decoder.orientation().unwrap_or(Orientation::NoTransforms);
    let mut picture = DynamicImage::from_decoder(decoder)?;
    picture.apply_orientation(orientation);
    Ok(picture)
}

/// `picture` in a file no larger than `largest` on its longer side: a JPEG, or
/// a PNG when it is see-through. `None`: it already fits.
fn shrink(picture: &DynamicImage, largest: u32) -> AppResult<Option<(Vec<u8>, ImageFormat)>> {
    let longer = picture.width().max(picture.height());
    if longer <= largest {
        return Ok(None);
    }
    let side = |s: u32| (u64::from(s) * u64::from(largest)).div_ceil(u64::from(longer)).try_into().unwrap_or(largest);
    let (width, height) = (side(picture.width()), side(picture.height()));
    let mut out = Cursor::new(Vec::new());
    let see_through = picture.color().has_alpha() && picture.to_rgba8().pixels().any(|p| p.0[3] < 255);
    if see_through {
        shrink_see_through(picture, width, height).write_to(&mut out, ImageFormat::Png)?;
        return Ok(Some((out.into_inner(), ImageFormat::Png)));
    }
    let small = imageops::resize(&picture.to_rgb8(), width, height, FilterType::Lanczos3);
    JpegEncoder::new_with_quality(&mut out, JPEG_QUALITY).encode_image(&small)?;
    Ok(Some((out.into_inner(), ImageFormat::Jpeg)))
}

/// Colours are weighted by how solid they are: the unseen colour of a clear
/// pixel (often white or black) would otherwise leave a rim around a logo.
fn shrink_see_through(picture: &DynamicImage, width: u32, height: u32) -> image::RgbaImage {
    let from = picture.to_rgba8();
    let mut weighted: ImageBuffer<Rgba<u16>, Vec<u16>> = ImageBuffer::new(from.width(), from.height());
    for (to, Rgba([r, g, b, a])) in weighted.pixels_mut().zip(from.pixels().copied()) {
        let weight = |c: u8| u16::from(c) * u16::from(a);
        *to = Rgba([weight(r), weight(g), weight(b), u16::from(a) * 257]);
    }
    drop(from);
    let small = imageops::resize(&weighted, width, height, FilterType::Lanczos3);
    ImageBuffer::from_fn(width, height, |x, y| {
        let Rgba([r, g, b, a]) = *small.get_pixel(x, y);
        // `weight` scaled the colours by 255, `a` by 257: 65535 is solid.
        let colour = |c: u16| if a == 0 { 0 } else { ((u32::from(c) * 257 + u32::from(a) / 2) / u32::from(a)).min(255) as u8 };
        Rgba([colour(r), colour(g), colour(b), (a / 257) as u8])
    })
}

/// The on-disk artwork cache under `$APPDATA/covers`.
#[derive(Debug, Clone)]
pub struct ArtworkStore {
    root: PathBuf,
}

impl ArtworkStore {
    pub fn new(root: PathBuf) -> Self {
        Self { root }
    }

    fn game_dir(&self, game_id: &str) -> AppResult<PathBuf> {
        // Ids are our own UUIDs; anything else could escape the cache folder.
        uuid::Uuid::parse_str(game_id).map_err(|_| AppError::InvalidInput("Geçersiz oyun kimliği".into()))?;
        Ok(self.root.join(game_id))
    }

    /// Validates `bytes` as an image and writes it for `game_id`, smaller if
    /// it is larger than it is ever shown. Blocking.
    pub fn save(&self, game_id: &str, kind: ArtworkKind, bytes: &[u8]) -> AppResult<StoredImage> {
        let format = format_of(bytes)?;
        let decoded = decode(bytes, format)?;
        let accent = match kind {
            ArtworkKind::Logo => None,
            ArtworkKind::Cover | ArtworkKind::Hero => {
                let small = decoded.thumbnail(24, 24).to_rgb8();
                accent_hex(small.pixels().map(|p| p.0))
            }
        };

        let path = match shrink(&decoded, kind.largest())? {
            Some((smaller, format)) => self.write(game_id, kind, format, &smaller)?,
            None => self.write(game_id, kind, format, bytes)?,
        };
        Ok(StoredImage { path, accent })
    }

    fn write(&self, game_id: &str, kind: ArtworkKind, format: ImageFormat, bytes: &[u8]) -> AppResult<String> {
        let dir = self.game_dir(game_id)?;
        std::fs::create_dir_all(&dir)?;
        let short = uuid::Uuid::new_v4().simple().to_string();
        let extension = format.extensions_str().first().copied().unwrap_or("img");
        let path = dir.join(format!("{}-{}.{extension}", kind.file_stem(), &short[..8]));
        std::fs::write(&path, bytes)?;
        Ok(path.to_string_lossy().into_owned())
    }

    /// A smaller copy of a picture stored before pictures were shrunk; `None`
    /// when it is small enough (only its header is read then) or not ours. The
    /// old file stays: the caller deletes it once the record names the new one. Blocking.
    pub fn shrink_stored(&self, game_id: &str, kind: ArtworkKind, path: &str) -> AppResult<Option<String>> {
        let file = Path::new(path);
        if !self.owns(file) || !file.is_file() {
            return Ok(None);
        }
        let (width, height) = ImageReader::open(file)?.with_guessed_format()?.into_dimensions()?;
        if width.max(height) <= kind.largest() {
            return Ok(None);
        }
        let bytes = std::fs::read(file)?;
        let decoded = decode(&bytes, format_of(&bytes)?)?;
        shrink(&decoded, kind.largest())?.map(|(smaller, format)| self.write(game_id, kind, format, &smaller)).transpose()
    }

    /// Reads a user-chosen local image (size-capped) and saves it. Blocking.
    pub fn import_local(&self, game_id: &str, kind: ArtworkKind, source: &Path) -> AppResult<StoredImage> {
        let len = std::fs::metadata(source)?.len();
        if len > MAX_LOCAL_BYTES {
            return Err(AppError::InvalidInput(TOO_BIG.into()));
        }
        self.save(game_id, kind, &std::fs::read(source)?)
    }

    /// Whether `path` lies inside the cache.
    fn owns(&self, path: &Path) -> bool {
        path.starts_with(&self.root) && !path.components().any(|c| matches!(c, std::path::Component::ParentDir))
    }

    /// Deletes `path` if — and only if — it is a file inside the cache.
    pub fn discard(&self, path: &str) {
        let path = Path::new(path);
        if self.owns(path)
            && path.is_file()
            && let Err(err) = std::fs::remove_file(path)
        {
            tracing::warn!(error = %err, "could not delete replaced artwork");
        }
    }

    /// Removes the cached artwork of a deleted game. Never touches game files.
    pub fn discard_game(&self, game_id: &str) {
        let Ok(dir) = self.game_dir(game_id) else { return };
        if dir.is_dir()
            && let Err(err) = std::fs::remove_dir_all(&dir)
        {
            tracing::warn!(error = %err, "could not delete game artwork cache");
        }
    }
}

/// `#rrggbb` for the ambient glow: the saturation-weighted average colour,
/// pushed into a range that reads on the dark canvas. `None` when the image
/// is essentially grey (the UI then uses the brand glow).
pub fn accent_hex(pixels: impl Iterator<Item = [u8; 3]>) -> Option<String> {
    let (mut r, mut g, mut b, mut total) = (0.0f64, 0.0f64, 0.0f64, 0.0f64);
    let mut count = 0usize;
    for [pr, pg, pb] in pixels {
        count += 1;
        let (fr, fg, fb) = (f64::from(pr) / 255.0, f64::from(pg) / 255.0, f64::from(pb) / 255.0);
        let max = fr.max(fg).max(fb);
        let min = fr.min(fg).min(fb);
        let saturation = if max > 0.0 { (max - min) / max } else { 0.0 };
        let weight = saturation * max;
        r += fr * weight;
        g += fg * weight;
        b += fb * weight;
        total += weight;
    }
    if count == 0 || total / (count as f64) < 0.04 {
        return None;
    }
    let (h, s, _) = rgb_to_hsl(r / total, g / total, b / total);
    let (r, g, b) = hsl_to_rgb(h, s.clamp(0.45, 0.85), 0.58);
    Some(format!("#{:02x}{:02x}{:02x}", to_byte(r), to_byte(g), to_byte(b)))
}

fn to_byte(v: f64) -> u8 {
    (v.clamp(0.0, 1.0) * 255.0).round() as u8
}

fn rgb_to_hsl(r: f64, g: f64, b: f64) -> (f64, f64, f64) {
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    let l = (max + min) / 2.0;
    let d = max - min;
    if d == 0.0 {
        return (0.0, 0.0, l);
    }
    let s = d / (1.0 - (2.0 * l - 1.0).abs());
    let h = if max == r {
        ((g - b) / d).rem_euclid(6.0)
    } else if max == g {
        (b - r) / d + 2.0
    } else {
        (r - g) / d + 4.0
    };
    (h * 60.0, s, l)
}

fn hsl_to_rgb(h: f64, s: f64, l: f64) -> (f64, f64, f64) {
    let c = (1.0 - (2.0 * l - 1.0).abs()) * s;
    let x = c * (1.0 - ((h / 60.0).rem_euclid(2.0) - 1.0).abs());
    let m = l - c / 2.0;
    let (r, g, b) = match h {
        h if h < 60.0 => (c, x, 0.0),
        h if h < 120.0 => (x, c, 0.0),
        h if h < 180.0 => (0.0, c, x),
        h if h < 240.0 => (0.0, x, c),
        h if h < 300.0 => (x, 0.0, c),
        _ => (c, 0.0, x),
    };
    (r + m, g + m, b + m)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hue_of(hex: &str) -> Option<f64> {
        let v = u32::from_str_radix(hex.trim_start_matches('#'), 16).ok()?;
        let (r, g, b) = (f64::from((v >> 16) as u8), f64::from((v >> 8) as u8), f64::from(v as u8));
        Some(rgb_to_hsl(r / 255.0, g / 255.0, b / 255.0).0)
    }

    #[test]
    fn rate_limited_requests_back_off_then_give_up() {
        let secs = |a, h| retry_delay(a, h).map(|d| d.as_secs());
        assert_eq!([secs(1, None), secs(2, None), secs(3, None), secs(4, None)], [Some(2), Some(4), Some(8), None]);
        assert_eq!(secs(1, Some(5)), Some(5));
        assert_eq!(secs(1, Some(3600)), Some(30));
    }

    #[test]
    fn only_https_cdn_urls_are_downloadable() {
        assert!(is_cdn_url("https://cdn2.steamgriddb.com/grid/abc.png"));
        assert!(!is_cdn_url("http://cdn2.steamgriddb.com/grid/abc.png"));
        assert!(!is_cdn_url("https://cdn.steamgriddb.com/grid/abc.png"), "not in the CSP");
        assert!(!is_cdn_url("https://cdn2.steamgriddb.com.evil.test/a.png"));
        assert!(!is_cdn_url("https://evil.test/?cdn2.steamgriddb.com"));
        assert!(!is_cdn_url("file:///C:/Windows/win.ini"));
    }

    #[test]
    fn api_urls_encode_search_terms_as_one_segment() -> AppResult<()> {
        let url = SteamGridDb::url(&["search", "autocomplete", "Ori/Will #2"], &[])?;
        assert_eq!(url.as_str(), "https://www.steamgriddb.com/api/v2/search/autocomplete/Ori%2FWill%20%232");
        let url = SteamGridDb::url(&["grids", "game", "7"], &[("dimensions", "600x900")])?;
        assert_eq!(url.as_str(), "https://www.steamgriddb.com/api/v2/grids/game/7?dimensions=600x900");
        Ok(())
    }

    #[test]
    fn accent_follows_the_dominant_saturated_colour() {
        // Mostly black and white with a red block: the glow is red, not grey.
        let mut pixels = vec![[0, 0, 0]; 40];
        pixels.extend(vec![[255, 255, 255]; 40]);
        pixels.extend(vec![[220, 30, 30]; 20]);
        let accent = accent_hex(pixels.into_iter());
        let hue = accent.as_deref().and_then(hue_of);
        assert!(hue.is_some_and(|h| !(15.0..=345.0).contains(&h)), "{accent:?}");
    }

    #[test]
    fn accent_is_none_for_grey_images() {
        assert_eq!(accent_hex(vec![[120, 120, 120]; 50].into_iter()), None);
        assert_eq!(accent_hex(std::iter::empty()), None);
    }

    #[test]
    fn accent_is_bright_enough_for_the_dark_canvas() {
        let accent = accent_hex(vec![[10, 20, 60]; 50].into_iter());
        let lightness = accent.as_deref().and_then(|hex| {
            let v = u32::from_str_radix(hex.trim_start_matches('#'), 16).ok()?;
            let (r, g, b) = (f64::from((v >> 16) as u8), f64::from((v >> 8) as u8), f64::from(v as u8));
            Some(rgb_to_hsl(r / 255.0, g / 255.0, b / 255.0).2)
        });
        assert!(lightness.is_some_and(|l| (0.5..0.65).contains(&l)), "{accent:?}");
    }

    #[test]
    fn the_game_outranks_its_toolkit() {
        let game = |id, name: &str| SgdbGame { id, name: name.into(), release_date: None, verified: false };
        let found = vec![game(1, "Baldur's Gate 3 Toolkit"), game(2, "Baldur's Gate"), game(3, "Baldur's Gate 3")];
        let ids: Vec<i64> = rank_games("Baldurs Gate 3", found).iter().map(|g| g.id).collect();
        assert_eq!(ids, [3, 2, 1]);
    }

    #[test]
    fn plain_well_voted_images_come_first() {
        let image = |style: &str, language: &str, upvotes| RawImage {
            id: 0,
            url: String::new(),
            thumb: String::new(),
            width: 600,
            height: 900,
            nsfw: false,
            style: style.into(),
            language: language.into(),
            score: 0,
            upvotes,
            downvotes: 0,
        };
        assert!(image_rank(&image("alternate", "en", 1)) > image_rank(&image("blurred", "en", 50)));
        assert!(image_rank(&image("alternate", "en", 0)) > image_rank(&image("alternate", "ja", 9)));
        assert!(image_rank(&image("alternate", "en", 9)) > image_rank(&image("alternate", "en", 2)));
        assert!(image_rank(&image("official", "en", 0)) > image_rank(&image("custom", "en", 9)));
    }

    #[test]
    fn only_size_errors_call_for_another_candidate() -> AppResult<()> {
        let store = ArtworkStore::new(std::env::temp_dir().join("vanta-art-limit"));
        let wide = image::RgbImage::from_pixel(MAX_DIMENSION + 1, 1, image::Rgb([1, 2, 3]));
        let mut png = Cursor::new(Vec::new());
        wide.write_to(&mut png, image::ImageFormat::Png)?;
        let game = uuid::Uuid::new_v4().to_string();
        let too_wide = store.save(&game, ArtworkKind::Logo, png.get_ref()).err();
        assert!(too_wide.as_ref().is_some_and(is_over_size_limit), "{too_wide:?}");
        assert!(!is_over_size_limit(&AppError::Remote("HTTP 500".into())));
        let garbage = store.save(&game, ArtworkKind::Logo, b"not an image").err();
        assert!(!garbage.as_ref().is_some_and(is_over_size_limit));
        Ok(())
    }

    fn png_bytes() -> AppResult<Vec<u8>> {
        let img = image::RgbImage::from_pixel(4, 6, image::Rgb([200, 40, 40]));
        let mut out = Cursor::new(Vec::new());
        img.write_to(&mut out, image::ImageFormat::Png)?;
        Ok(out.into_inner())
    }

    #[test]
    fn store_saves_valid_images_and_rejects_others() -> AppResult<()> {
        let root = std::env::temp_dir().join(format!("vanta-art-{}", uuid::Uuid::new_v4()));
        let store = ArtworkStore::new(root.clone());
        let game = uuid::Uuid::new_v4().to_string();

        let saved = store.save(&game, ArtworkKind::Cover, &png_bytes()?)?;
        assert!(saved.path.ends_with(".png") && Path::new(&saved.path).is_file());
        assert!(saved.accent.is_some());

        assert!(store.save(&game, ArtworkKind::Cover, b"MZ not an image").is_err());
        assert!(matches!(store.save("../escape", ArtworkKind::Logo, &png_bytes()?), Err(AppError::InvalidInput(_))));

        store.discard(&saved.path);
        assert!(!Path::new(&saved.path).exists());
        store.discard_game(&game);
        assert!(!root.join(&game).exists());
        std::fs::remove_dir_all(&root)?;
        Ok(())
    }

    fn file_of(picture: &DynamicImage, format: ImageFormat) -> AppResult<Vec<u8>> {
        let mut out = Cursor::new(Vec::new());
        picture.write_to(&mut out, format)?;
        Ok(out.into_inner())
    }

    #[test]
    fn pictures_are_stored_no_larger_than_they_are_shown() -> AppResult<()> {
        let root = std::env::temp_dir().join(format!("vanta-art-size-{}", uuid::Uuid::new_v4()));
        let store = ArtworkStore::new(root.clone());
        let game = uuid::Uuid::new_v4().to_string();
        let solid = |w, h| DynamicImage::ImageRgba8(image::RgbaImage::from_pixel(w, h, Rgba([200, 40, 40, 255])));

        let hero = store.save(&game, ArtworkKind::Hero, &file_of(&solid(3840, 1240), ImageFormat::Png)?)?;
        assert_eq!(image::image_dimensions(&hero.path)?, (1920, 620));
        assert!(hero.path.ends_with(".jpg"), "nothing in it is see-through: {}", hero.path);
        assert!(hero.accent.is_some());

        let small = file_of(&solid(1920, 620), ImageFormat::Png)?;
        let kept = store.save(&game, ArtworkKind::Hero, &small)?;
        assert_eq!(std::fs::read(&kept.path)?, small, "a picture that fits is kept byte for byte");

        // A file from before: shrunk once, then left alone.
        let old = root.join(&game).join("logo-old.png");
        std::fs::write(&old, file_of(&solid(1000, 2000), ImageFormat::Png)?)?;
        let smaller = store.shrink_stored(&game, ArtworkKind::Logo, &old.to_string_lossy())?;
        let smaller = smaller.ok_or_else(|| AppError::NotFound("smaller copy".into()))?;
        assert_eq!(image::image_dimensions(&smaller)?, (480, 960), "the longer side counts");
        assert!(old.is_file(), "the caller deletes it once nothing names it");
        assert!(store.shrink_stored(&game, ArtworkKind::Logo, &smaller)?.is_none());

        let outside = std::env::temp_dir().join(format!("vanta-art-outside-{}.png", uuid::Uuid::new_v4()));
        std::fs::write(&outside, file_of(&solid(2000, 2000), ImageFormat::Png)?)?;
        assert!(store.shrink_stored(&game, ArtworkKind::Logo, &outside.to_string_lossy())?.is_none(), "not ours");
        std::fs::remove_file(&outside)?;
        std::fs::remove_dir_all(&root)?;
        Ok(())
    }

    #[test]
    fn a_shrunk_logo_keeps_its_clear_parts_and_gets_no_rim() -> AppResult<()> {
        // A red bar on clear pixels whose unseen colour is white.
        let logo = image::RgbaImage::from_fn(1921, 100, |x, _| if (501..1300).contains(&x) { Rgba([220, 0, 0, 255]) } else { Rgba([255, 255, 255, 0]) });
        let (bytes, format) = shrink(&DynamicImage::ImageRgba8(logo), 960)?.ok_or_else(|| AppError::NotFound("smaller logo".into()))?;
        assert_eq!(format, ImageFormat::Png);
        let small = image::load_from_memory(&bytes)?.to_rgba8();
        assert_eq!(small.dimensions(), (960, 50));
        assert_eq!(small.get_pixel(5, 25).0[3], 0);
        assert_eq!(small.get_pixel(450, 25).0, [220, 0, 0, 255]);
        let partly: Vec<[u8; 4]> = small.pixels().map(|p| p.0).filter(|p| (1..255).contains(&p[3])).collect();
        assert!(!partly.is_empty() && partly.iter().all(|[_, g, b, a]| *a < 8 || (*g < 8 && *b < 8)), "{partly:?}");
        Ok(())
    }

    #[test]
    fn discard_never_deletes_outside_the_cache() -> AppResult<()> {
        let outside = std::env::temp_dir().join(format!("vanta-keep-{}.txt", uuid::Uuid::new_v4()));
        std::fs::write(&outside, b"keep")?;
        let store = ArtworkStore::new(std::env::temp_dir().join("vanta-art-root"));
        store.discard(&outside.to_string_lossy());
        assert!(outside.exists());
        std::fs::remove_file(&outside)?;
        Ok(())
    }
}
