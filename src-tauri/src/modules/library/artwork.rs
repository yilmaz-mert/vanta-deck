//! Cover / hero / logo images: SteamGridDB lookups and the local cache.
//! Pictures without a key come from `store_art`.
//!
//! # Interface
//! - [`SteamGridDb`] talks to the SteamGridDB v2 API with a caller-supplied
//!   key (the key lives in Credential Manager; this type never stores it).
//!   Without a key nobody calls it. A refused key, a site that cannot be
//!   reached and one that is busy are told apart (`sgdb.*` codes): only the
//!   first says anything about the key ([`is_key_refused`]).
//! - [`SteamGridDb::download`] only fetches from SteamGridDB's CDN over HTTPS
//!   (redirects may not leave SteamGridDB), streaming with a size cap.
//! - [`ArtworkStore`] owns `$APPDATA/covers/{game_id}/`: it validates image
//!   bytes (PNG / JPEG / WebP, bounded dimensions) before writing, shrinks
//!   pictures larger than any window shows them ([`ArtworkKind::largest`]),
//!   names files uniquely (so the webview never shows a stale cached image),
//!   and only ever deletes inside its own folder.
//!   [`ArtworkStore::shrink_stored`] does the same for a file from before.
//! - [`tone_hex`] finds a picture's own tone (pure); [`ArtworkStore::tone`]
//!   gives a game the tone of its cover, or of its hero when the cover has none.

use std::io::Cursor;
use std::path::{Path, PathBuf};
use std::time::Duration;

use image::codecs::jpeg::JpegEncoder;
use image::imageops::{self, FilterType};
use image::metadata::Orientation;
use image::{DynamicImage, ImageBuffer, ImageDecoder, ImageFormat, ImageReader, Rgba};
use reqwest::{StatusCode, Url, header};
use serde::{Deserialize, Serialize};

use super::model::ArtworkKind;
use crate::core::error::{AppError, AppResult, ErrorCode};
use crate::core::title::match_score;

const API_BASE: &str = "https://www.steamgriddb.com/api/v2";
/// Where a signed-in user makes and copies a key.
pub const KEY_PAGE: &str = "https://www.steamgriddb.com/profile/preferences/api";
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

const KEY_REFUSED: &str = "sgdb.keyRefused";

fn key_refused() -> AppError {
    AppError::InvalidCoded { message: "SteamGridDB bu anahtarı tanımadı.".into(), code: ErrorCode::new(KEY_REFUSED) }
}

fn busy() -> AppError {
    AppError::RemoteCoded { message: "SteamGridDB şu an yanıt vermiyor.".into(), code: ErrorCode::new("sgdb.busy") }
}

/// SteamGridDB does not know the key: asking again with it is pointless.
pub fn is_key_refused(err: &AppError) -> bool {
    matches!(err, AppError::InvalidCoded { code, .. } if code.code == KEY_REFUSED)
}

/// The request got no whole answer. Without the address: it holds the game's name.
fn no_answer(err: reqwest::Error) -> AppError {
    let unreadable = err.is_decode();
    tracing::warn!(error = %err.without_url(), "no answer from SteamGridDB");
    if unreadable {
        return busy();
    }
    AppError::RemoteCoded { message: "SteamGridDB'ye ulaşılamadı.".into(), code: ErrorCode::new("sgdb.unreachable") }
}

/// What a status other than success or 404 means; `json`: the API itself
/// answered, not a firewall in front of it (its 403 says nothing about the key).
fn refusal(status: StatusCode, json: bool) -> AppError {
    match status {
        StatusCode::UNAUTHORIZED => key_refused(),
        StatusCode::FORBIDDEN if json => key_refused(),
        _ => busy(),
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

    /// `retries`: how often it asks again when SteamGridDB says "too many requests".
    async fn get<T: serde::de::DeserializeOwned>(&self, key: &str, url: Url, retries: u32) -> AppResult<Vec<T>> {
        let mut attempt = 0;
        let response = loop {
            let response = self.http.get(url.clone()).bearer_auth(key).send().await.map_err(no_answer)?;
            if response.status() != StatusCode::TOO_MANY_REQUESTS {
                break response;
            }
            attempt += 1;
            let retry_after = response
                .headers()
                .get(header::RETRY_AFTER)
                .and_then(|v| v.to_str().ok())
                .and_then(|v| v.parse().ok());
            let Some(wait) = retry_delay(attempt, retry_after).filter(|_| attempt <= retries) else {
                return Err(busy());
            };
            tracing::warn!(wait_secs = wait.as_secs(), "SteamGridDB rate limit");
            tokio::time::sleep(wait).await;
        };
        let status = response.status();
        if status == StatusCode::NOT_FOUND {
            return Ok(Vec::new());
        }
        if !status.is_success() {
            let kind = response.headers().get(header::CONTENT_TYPE).and_then(|v| v.to_str().ok()).unwrap_or_default();
            tracing::warn!(status = status.as_u16(), "SteamGridDB refused a request");
            return Err(refusal(status, kind.starts_with("application/json")));
        }
        let body: Envelope<T> = response.json().await.map_err(no_answer)?;
        if !body.success {
            tracing::warn!(detail = %body.errors.join(", "), "SteamGridDB could not answer a request");
            return Err(busy());
        }
        Ok(body.data)
    }

    /// Asks SteamGridDB whether it knows `key`. Somebody waits for the answer,
    /// so a busy site is reported at once instead of asked again.
    pub async fn check_key(&self, key: &str) -> AppResult<()> {
        self.get::<RawGame>(key, Self::url(&["search", "autocomplete", "portal"], &[])?, 0).await?;
        Ok(())
    }

    pub async fn search(&self, key: &str, term: &str) -> AppResult<Vec<SgdbGame>> {
        let term = term.trim();
        if term.is_empty() {
            return Ok(Vec::new());
        }
        let raw: Vec<RawGame> = self.get(key, Self::url(&["search", "autocomplete", term], &[])?, MAX_RATE_LIMIT_RETRIES).await?;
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
        let mut raw: Vec<RawImage> = self.get(key, url, MAX_RATE_LIMIT_RETRIES).await?;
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
        let mut response = self.http.get(url).send().await.map_err(no_answer)?;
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
        while let Some(chunk) = response.chunk().await.map_err(no_answer)? {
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
}

/// A picture's format, refusing what the cache does not take.
fn format_of(bytes: &[u8]) -> AppResult<ImageFormat> {
    match image::guess_format(bytes)? {
        format @ (ImageFormat::Png | ImageFormat::Jpeg | ImageFormat::WebP) => Ok(format),
        _ => Err(AppError::InvalidInput("Desteklenen biçimler: PNG, JPEG, WebP".into())),
    }
}

/// Whether `bytes` begin like a picture the cache takes.
pub fn is_picture(bytes: &[u8]) -> bool {
    format_of(bytes).is_ok()
}

/// Alpha below which a pixel of a logo's surroundings counts as clear.
const CLEAR_BELOW: u8 = 8;

/// A store's logo without the clear space around it: Steam centres logos on a
/// 16:9 canvas, which would leave a wide one tiny in the page's logo line.
/// `None`: nothing to see, or a solid box (it would cover the hero). Blocking.
pub fn trim_logo(bytes: &[u8]) -> AppResult<Option<Vec<u8>>> {
    let picture = decode(bytes, format_of(bytes)?)?.to_rgba8();
    let seen = picture.enumerate_pixels().filter(|(_, _, p)| p.0[3] >= CLEAR_BELOW);
    let bounds = seen.fold(None, |bounds: Option<(u32, u32, u32, u32)>, (x, y, _)| {
        let (left, top, right, bottom) = bounds.unwrap_or((x, y, x, y));
        Some((left.min(x), top.min(y), right.max(x), bottom.max(y)))
    });
    let Some((left, top, right, bottom)) = bounds else { return Ok(None) };
    let logo = imageops::crop_imm(&picture, left, top, right - left + 1, bottom - top + 1).to_image();
    // Judged without the space around it: some logos are a box between clear bars.
    let clear = logo.pixels().filter(|p| p.0[3] < CLEAR_BELOW).count();
    if clear * 100 < logo.pixels().len() {
        return Ok(None);
    }
    let mut out = Cursor::new(Vec::new());
    logo.write_to(&mut out, ImageFormat::Png)?;
    Ok(Some(out.into_inner()))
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
        let path = match shrink(&decoded, kind.largest())? {
            Some((smaller, format)) => self.write(game_id, kind, format, &smaller)?,
            None => self.write(game_id, kind, format, bytes)?,
        };
        Ok(StoredImage { path })
    }

    /// A game's own tone: its cover's, or its hero's when the cover has none
    /// (or there is no cover). A picture outside the cache, or gone, has none.
    /// Blocking: decodes up to two cached pictures.
    pub fn tone(&self, cover: Option<&str>, hero: Option<&str>) -> AppResult<Option<String>> {
        for (kind, path) in [(ArtworkKind::Cover, cover), (ArtworkKind::Hero, hero)] {
            let Some(file) = path.map(Path::new) else { continue };
            if !self.owns(file) || !file.is_file() {
                continue;
            }
            let bytes = std::fs::read(file)?;
            if let Some(tone) = picture_tone(&decode(&bytes, format_of(&bytes)?)?, kind) {
                return Ok(Some(tone));
            }
        }
        Ok(None)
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

// ── A game's own tone (Step D5) ─────────────────────────────────────────

/// Raised whenever [`tone_hex`] changes: every stored tone below it is worked
/// out again once, from the pictures already in the cache (`games.tone_version`).
pub const TONE_VERSION: i64 = 1;

/// Hue slices of the colour wheel (15° each).
const TONE_BINS: usize = 24;
/// Below this OKLab chroma a pixel is grey and has no say.
const TONE_MIN_CHROMA: f64 = 0.03;
/// Pixels darker or lighter than this are shadow or glare.
const TONE_DARKEST: f64 = 0.12;
const TONE_LIGHTEST: f64 = 0.96;
/// Over this much lightness above `TONE_DARKEST` a pixel counts in full.
const TONE_RAMP: f64 = 0.25;
/// Less colour per pixel than this: the picture has no tone of its own.
const TONE_NONE_BELOW: f64 = 0.012;
/// The tone's lightness is kept here: dark enough for a fill, light enough to glow.
const TONE_LIGHTNESS: (f64, f64) = (0.45, 0.72);
/// …and at least this colourful: a dull picture still gives a colour, not a grey.
const TONE_MIN_TONE_CHROMA: f64 = 0.06;

/// A colour in OKLab (`a`, `b`) as lightness, chroma and hue (radians).
#[derive(Debug, Clone, Copy, PartialEq)]
struct Lch {
    l: f64,
    c: f64,
    h: f64,
}

fn linear(v: f64) -> f64 {
    if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
}

fn encoded(v: f64) -> f64 {
    if v <= 0.003_130_8 { 12.92 * v } else { 1.055 * v.powf(1.0 / 2.4) - 0.055 }
}

/// OKLab (L, a, b) of an sRGB pixel.
fn oklab([r, g, b]: [u8; 3]) -> (f64, f64, f64) {
    let [r, g, b] = [r, g, b].map(|v| linear(f64::from(v) / 255.0));
    let l = (0.412_221_470_8 * r + 0.536_332_536_3 * g + 0.051_445_992_9 * b).cbrt();
    let m = (0.211_903_498_2 * r + 0.680_699_545_1 * g + 0.107_396_956_6 * b).cbrt();
    let s = (0.088_302_461_9 * r + 0.281_718_837_6 * g + 0.629_978_700_5 * b).cbrt();
    (
        0.210_454_255_3 * l + 0.793_617_785 * m - 0.004_072_046_8 * s,
        1.977_998_495_1 * l - 2.428_592_205 * m + 0.450_593_709_9 * s,
        0.025_904_037_1 * l + 0.782_771_766_2 * m - 0.808_675_766 * s,
    )
}

/// Linear sRGB of a point; outside 0–1 where sRGB cannot show it.
fn linear_rgb(p: Lch) -> [f64; 3] {
    let (a, b) = (p.c * p.h.cos(), p.c * p.h.sin());
    let l = (p.l + 0.396_337_777_4 * a + 0.215_803_757_3 * b).powi(3);
    let m = (p.l - 0.105_561_345_8 * a - 0.063_854_172_8 * b).powi(3);
    let s = (p.l - 0.089_484_177_5 * a - 1.291_485_548 * b).powi(3);
    [
        4.076_741_662_1 * l - 3.307_711_591_3 * m + 0.230_969_929_2 * s,
        -1.268_438_004_6 * l + 2.609_757_401_1 * m - 0.341_319_396_5 * s,
        -0.004_196_086_3 * l - 0.703_418_614_7 * m + 1.707_614_701 * s,
    ]
}

fn in_gamut(p: Lch) -> bool {
    linear_rgb(p).iter().all(|v| (-1e-4..=1.0 + 1e-4).contains(v))
}

/// The point with as much of its chroma as sRGB shows (lightness and hue kept).
fn fitted(p: Lch) -> Lch {
    if in_gamut(p) {
        return p;
    }
    let (mut lo, mut hi) = (0.0, p.c);
    for _ in 0..20 {
        let mid = (lo + hi) / 2.0;
        if in_gamut(Lch { c: mid, ..p }) { lo = mid } else { hi = mid }
    }
    Lch { c: lo, ..p }
}

fn hex_of(p: Lch) -> String {
    let [r, g, b] = linear_rgb(fitted(p)).map(|v| (encoded(v.clamp(0.0, 1.0)).clamp(0.0, 1.0) * 255.0).round() as u8);
    format!("#{r:02x}{g:02x}{b:02x}")
}

/// The picture's dominant tone: colourful pixels (dark ones counting less)
/// vote by OKLab hue, the strongest three neighbouring 15° slices win and
/// their average is the tone, held to a lightness that reads as a button
/// fill and a glow. `None` when the picture is all but grey.
fn tone_lch(pixels: impl IntoIterator<Item = [u8; 3]>) -> Option<Lch> {
    // Per slice: weight, then lightness, a and b times weight.
    let mut bins = [[0.0f64; 4]; TONE_BINS];
    let mut count = 0usize;
    for pixel in pixels {
        count += 1;
        let (l, a, b) = oklab(pixel);
        let c = a.hypot(b);
        if c < TONE_MIN_CHROMA || !(TONE_DARKEST..=TONE_LIGHTEST).contains(&l) {
            continue;
        }
        let weight = c * ((l - TONE_DARKEST) / TONE_RAMP).min(1.0);
        let degrees = b.atan2(a).to_degrees().rem_euclid(360.0);
        let slice = ((degrees / (360.0 / TONE_BINS as f64)) as usize).min(TONE_BINS - 1);
        for (sum, value) in bins[slice].iter_mut().zip([1.0, l, a, b]) {
            *sum += value * weight;
        }
    }
    let total: f64 = bins.iter().map(|bin| bin[0]).sum();
    if count == 0 || total / (count as f64) < TONE_NONE_BELOW {
        return None;
    }
    let window = |i: usize| [(i + TONE_BINS - 1) % TONE_BINS, i, (i + 1) % TONE_BINS];
    let weight_of = |i: usize| window(i).iter().map(|&j| bins[j][0]).sum::<f64>();
    // The first of equal windows wins.
    let peak = (1..TONE_BINS).fold(0, |best, i| if weight_of(i) > weight_of(best) { i } else { best });
    let mut sum = [0.0f64; 4];
    for j in window(peak) {
        for (s, v) in sum.iter_mut().zip(bins[j]) {
            *s += v;
        }
    }
    if sum[0] <= 0.0 {
        return None;
    }
    let (l, a, b) = (sum[1] / sum[0], sum[2] / sum[0], sum[3] / sum[0]);
    let tone = Lch { l: l.clamp(TONE_LIGHTNESS.0, TONE_LIGHTNESS.1), c: a.hypot(b).max(TONE_MIN_TONE_CHROMA), h: b.atan2(a) };
    Some(fitted(tone))
}

/// `#rrggbb` of [`tone_lch`].
pub fn tone_hex(pixels: impl IntoIterator<Item = [u8; 3]>) -> Option<String> {
    tone_lch(pixels).map(hex_of)
}

/// The tone of a picture, looked at small (the size it was tuned on).
fn picture_tone(picture: &DynamicImage, kind: ArtworkKind) -> Option<String> {
    let (width, height) = if kind == ArtworkKind::Cover { (64, 96) } else { (96, 54) };
    let small = imageops::resize(&picture.to_rgb8(), width, height, FilterType::CatmullRom);
    tone_hex(small.pixels().map(|p| p.0))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lch_of(hex: &str) -> Option<Lch> {
        let v = u32::from_str_radix(hex.trim_start_matches('#'), 16).ok()?;
        let (l, a, b) = oklab([(v >> 16) as u8, (v >> 8) as u8, v as u8]);
        Some(Lch { l, c: a.hypot(b), h: b.atan2(a) })
    }

    /// Degrees between two hues (radians), 0–180.
    fn turn(a: f64, b: f64) -> f64 {
        let d = (a - b).to_degrees().rem_euclid(360.0);
        d.min(360.0 - d)
    }

    #[test]
    fn rate_limited_requests_back_off_then_give_up() {
        let secs = |a, h| retry_delay(a, h).map(|d| d.as_secs());
        assert_eq!([secs(1, None), secs(2, None), secs(3, None), secs(4, None)], [Some(2), Some(4), Some(8), None]);
        assert_eq!(secs(1, Some(5)), Some(5));
        assert_eq!(secs(1, Some(3600)), Some(30));
    }

    #[test]
    fn only_the_sites_own_refusal_blames_the_key() {
        assert!(is_key_refused(&refusal(StatusCode::UNAUTHORIZED, false)));
        assert!(is_key_refused(&refusal(StatusCode::FORBIDDEN, true)));
        assert!(!is_key_refused(&refusal(StatusCode::FORBIDDEN, false)), "a firewall's page");
        for status in [StatusCode::TOO_MANY_REQUESTS, StatusCode::INTERNAL_SERVER_ERROR, StatusCode::SERVICE_UNAVAILABLE] {
            assert_eq!(refusal(status, true).code().map(|c| c.code).as_deref(), Some("sgdb.busy"));
        }
    }

    #[tokio::test]
    async fn an_unreachable_site_does_not_blame_the_key() -> AppResult<()> {
        // A port nobody listens on: bound, then let go.
        let port = std::net::TcpListener::bind("127.0.0.1:0")?.local_addr()?.port();
        let http = reqwest::Client::builder().no_proxy().timeout(Duration::from_secs(5)).build()?;
        let failed = http.get(format!("http://127.0.0.1:{port}/Hades")).send().await;
        let err = failed.map_err(no_answer).err().ok_or_else(|| AppError::NotFound("failure".into()))?;
        assert_eq!(err.code().map(|c| c.code).as_deref(), Some("sgdb.unreachable"));
        assert!(!is_key_refused(&err));
        Ok(())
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

    /// `n` pixels of one colour.
    fn of(n: usize, pixel: [u8; 3]) -> Vec<[u8; 3]> {
        vec![pixel; n]
    }

    fn mix(parts: &[(usize, [u8; 3])]) -> Vec<[u8; 3]> {
        parts.iter().flat_map(|&(n, pixel)| of(n, pixel)).collect()
    }

    #[test]
    fn the_dominant_hue_is_the_tone() -> AppResult<()> {
        let red = [200, 40, 40];
        let blue = [40, 70, 210];
        let green = [40, 160, 60];
        // (case, pixels, the colour whose hue the tone must have)
        let cases = [
            ("one colour", of(100, red), red),
            ("more red than blue", mix(&[(60, red), (40, blue)]), red),
            ("black and white do not vote", mix(&[(40, [0, 0, 0]), (40, [255, 255, 255]), (20, green)]), green),
            ("a dark colour counts less", mix(&[(70, [90, 15, 15]), (30, blue)]), blue),
        ];
        for (case, pixels, want) in cases {
            let tone = tone_hex(pixels).ok_or_else(|| AppError::NotFound(format!("{case}: no tone")))?;
            let (_, a, b) = oklab(want);
            let apart = lch_of(&tone).map(|got| turn(got.h, b.atan2(a)));
            assert!(apart.is_some_and(|d| d < 15.0), "{case}: {tone} is {apart:?}° off");
        }
        Ok(())
    }

    #[test]
    fn grey_or_too_little_colour_has_no_tone() {
        let cases: [(&str, Vec<[u8; 3]>); 6] = [
            ("nothing", Vec::new()),
            ("grey", of(50, [120, 120, 120])),
            ("black and white", mix(&[(50, [0, 0, 0]), (50, [255, 255, 255])])),
            ("a few red pixels on grey", mix(&[(97, [120, 120, 120]), (3, [220, 30, 30])])),
            ("colour only in the shadows", of(100, [25, 0, 0])),
            ("a hint of colour everywhere", of(100, [128, 120, 116])),
        ];
        for (case, pixels) in cases {
            assert_eq!(tone_hex(pixels), None, "{case}");
        }
    }

    #[test]
    fn the_tone_is_held_to_a_lightness_and_chroma_that_read_and_stays_in_srgb() -> AppResult<()> {
        let cases: [(&str, [u8; 3]); 5] = [
            ("dark navy is lifted", [25, 35, 90]),
            ("pale pink is deepened", [250, 215, 225]),
            ("bright yellow is darkened", [250, 225, 40]),
            ("a dull olive gains colour", [118, 122, 95]),
            ("loud blue is fitted into sRGB", [0, 60, 255]),
        ];
        for (case, pixel) in cases {
            let tone = tone_lch(of(100, pixel)).ok_or_else(|| AppError::NotFound(format!("{case}: no tone")))?;
            assert!((TONE_LIGHTNESS.0..=TONE_LIGHTNESS.1).contains(&tone.l), "{case}: {tone:?}");
            assert!(in_gamut(tone), "{case}: {tone:?}");
            let most = fitted(Lch { c: 1.0, ..tone }).c;
            assert!(tone.c >= TONE_MIN_TONE_CHROMA.min(most) - 1e-9, "{case}: {tone:?}");
            let hex = hex_of(tone);
            let back = lch_of(&hex).ok_or_else(|| AppError::NotFound(hex.clone()))?;
            assert!((back.l - tone.l).abs() < 0.01 && turn(back.h, tone.h) < 5.0, "{case}: {hex} is not {tone:?}");
        }
        Ok(())
    }

    #[test]
    fn a_game_takes_its_covers_tone_and_its_heros_when_the_cover_has_none() -> AppResult<()> {
        let root = std::env::temp_dir().join(format!("vanta-art-tone-{}", uuid::Uuid::new_v4()));
        let store = ArtworkStore::new(root.clone());
        let game = uuid::Uuid::new_v4().to_string();
        let save = |kind, rgb: [u8; 3]| -> AppResult<String> {
            let picture = DynamicImage::ImageRgb8(image::RgbImage::from_pixel(60, 90, image::Rgb(rgb)));
            Ok(store.save(&game, kind, &file_of(&picture, ImageFormat::Png)?)?.path)
        };
        let red = save(ArtworkKind::Cover, [200, 40, 40])?;
        let grey = save(ArtworkKind::Cover, [120, 120, 120])?;
        let blue = save(ArtworkKind::Hero, [40, 70, 210])?;
        let hue = |tone: Option<String>| tone.as_deref().and_then(lch_of).map(|t| t.h);
        let (red_hue, blue_hue) = (hue(tone_hex(of(4, [200, 40, 40]))), hue(tone_hex(of(4, [40, 70, 210]))));

        let outside = std::env::temp_dir().join(format!("vanta-art-tone-outside-{}.png", uuid::Uuid::new_v4()));
        std::fs::copy(&red, &outside)?;
        assert_eq!(store.tone(Some(outside.to_string_lossy().as_ref()), None)?, None, "not ours: not read");
        std::fs::remove_file(&outside)?;

        let near = |got: Option<f64>, want: Option<f64>| got.zip(want).is_some_and(|(g, w)| turn(g, w) < 5.0);
        let (red, grey, blue) = (Some(red.as_str()), Some(grey.as_str()), Some(blue.as_str()));
        assert!(near(hue(store.tone(red, blue)?), red_hue), "the cover comes first");
        assert!(near(hue(store.tone(grey, blue)?), blue_hue), "a grey cover leaves it to the hero");
        assert!(near(hue(store.tone(None, blue)?), blue_hue), "no cover: the hero");
        assert_eq!(store.tone(grey, None)?, None);
        assert_eq!(store.tone(None, None)?, None);

        std::fs::remove_dir_all(&root)?;
        Ok(())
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
    fn a_stores_logo_loses_the_clear_space_around_it() -> AppResult<()> {
        let mut canvas = image::RgbaImage::new(640, 360);
        for (x, y, p) in canvas.enumerate_pixels_mut() {
            // Letters: every other column.
            if (20..=620).contains(&x) && x % 20 < 10 && (150..210).contains(&y) {
                *p = Rgba([200, 160, 60, 255]);
            }
        }
        let trim = |picture: DynamicImage| trim_logo(&file_of(&picture, ImageFormat::Png)?);
        let trimmed = trim(DynamicImage::ImageRgba8(canvas))?.unwrap_or_default();
        let small = decode(&trimmed, ImageFormat::Png)?;
        assert_eq!((small.width(), small.height()), (601, 60));

        assert!(trim(DynamicImage::ImageRgba8(image::RgbaImage::new(8, 8)))?.is_none(), "nothing to see");
        assert!(trim(DynamicImage::ImageRgb8(image::RgbImage::new(8, 8)))?.is_none(), "a box, not a logo");
        let between_bars = image::RgbaImage::from_fn(64, 36, |_, y| Rgba([0, 0, 0, if (9..27).contains(&y) { 255 } else { 0 }]));
        assert!(trim(DynamicImage::ImageRgba8(between_bars))?.is_none(), "still a box");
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
