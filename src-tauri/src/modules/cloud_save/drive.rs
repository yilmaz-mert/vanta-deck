//! Google Drive v3 over REST, limited to what cloud save needs.
//!
//! # Interface
//! - [`Drive`] sends every request with a fresh access token from
//!   [`GoogleAuth`]; a 401 invalidates the token and retries once.
//! - Layout: `Vanta Deck Saves/<Title> [<short id>]/snapshot_….tar.zst`.
//!   Folders and files carry `appProperties` (`vanta_root`, `vanta_game_id`,
//!   `vanta_kind=snapshot`, hashes…) so they are found again after a Windows
//!   reinstall — as long as the **same OAuth client** is used (`drive.file`
//!   only sees files this client created).
//! - Uploads are resumable, 8 MiB chunks, with a progress callback; the
//!   result includes Drive's own `sha256Checksum` for verification. A
//!   passing failure (dropped line, timeout, 408/429/5xx, rate limit) is
//!   tried again with a growing wait, bounded in tries and time ([`Retries`]),
//!   and sending goes on from the last byte Drive confirmed.
//! - A request that only reads (a folder check, a list) is tried again after
//!   such a failure too, but only a few times ([`Drive::read`]).
//! - Downloads stream to a file with a size cap.
//! - [`DriveRemote`] adapts this to `sync::SnapshotRemote`; [`Drive`] itself
//!   is `orphans::BackupFolders`.
//! - A backup the user deletes goes to the Drive **trash** ([`Drive::trash`]),
//!   from where Drive deletes it after 30 days; rotation deletes old
//!   versions for good ([`Drive::delete`]).
//! - Ids coming from the frontend are checked by [`valid_id`] before they
//!   are put in a URL.

use std::collections::HashMap;
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use reqwest::{RequestBuilder, Response, StatusCode};
use serde::Deserialize;
use serde_json::json;

use super::oauth::GoogleAuth;
use super::orphans::BackupFolders;
use super::playtime;
use super::sync::{PreparedUpload, RemoteSnapshot, SnapshotRemote};
use crate::core::error::{AppError, AppResult};

const API: &str = "https://www.googleapis.com/drive/v3/files";
const UPLOAD_API: &str = "https://www.googleapis.com/upload/drive/v3/files";
const UPLOAD_HOST: &str = "www.googleapis.com";
const FOLDER_MIME: &str = "application/vnd.google-apps.folder";
pub const ROOT_FOLDER_NAME: &str = "Vanta Deck Saves";
/// Multiple of 256 KiB, as resumable uploads require.
const CHUNK: usize = 8 * 1024 * 1024;
const FILE_FIELDS: &str = "id,name,size,createdTime,sha256Checksum,appProperties,trashed,parents";
/// Separates the parts of a multipart upload; never in the JSON we send.
const BOUNDARY: &str = "vanta_deck_part_7f3c9a1e";
/// An upload gives up after this many failed tries in a row (no byte
/// confirmed in between)…
const STREAK_LIMIT: u32 = 6;
/// …or this many over the whole upload…
const RETRY_LIMIT: u32 = 20;
/// …or once it would have waited longer than this in all.
const WAIT_LIMIT: Duration = Duration::from_secs(5 * 60);
/// The first wait; each failure in a row doubles it, up to [`WAIT_STEP_MAX`].
const WAIT_FIRST: Duration = Duration::from_secs(2);
const WAIT_STEP_MAX: Duration = Duration::from_secs(32);
/// A `Retry-After` longer than this is not waited for whole.
const RETRY_AFTER_MAX: Duration = Duration::from_secs(60);
/// A request that only reads gives up after this many failed tries: somebody
/// may be waiting for it, and an owed backup has its own later tries (`pace`).
const READ_LIMIT: u32 = 2;
/// The longest `Retry-After` such a request waits for.
const READ_RETRY_AFTER_MAX: Duration = Duration::from_secs(10);
/// An upload session Drive let expire is opened again at most this often.
const SESSION_RESTARTS: u32 = 2;

pub fn valid_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= 200 && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

fn checked_id(id: &str) -> AppResult<&str> {
    if valid_id(id) { Ok(id) } else { Err(AppError::InvalidInput("Geçersiz Drive kimliği".into())) }
}

/// Escapes a value for a Drive `q` string literal.
fn q_literal(value: &str) -> String {
    value.replace('\\', "\\\\").replace('\'', "\\'")
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DriveFile {
    pub id: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub size: Option<String>,
    #[serde(default)]
    pub sha256_checksum: Option<String>,
    #[serde(default)]
    pub app_properties: HashMap<String, String>,
    #[serde(default)]
    pub trashed: bool,
    #[serde(default)]
    pub parents: Vec<String>,
}

impl DriveFile {
    pub fn prop(&self, key: &str) -> Option<&str> {
        self.app_properties.get(key).map(String::as_str)
    }

    /// A snapshot file, or `None` if it lacks our properties.
    pub fn to_snapshot(&self) -> Option<RemoteSnapshot> {
        if self.prop("vanta_kind") != Some("snapshot") {
            return None;
        }
        Some(RemoteSnapshot {
            id: self.id.clone(),
            name: self.name.clone(),
            game_id: self.prop("vanta_game_id")?.to_owned(),
            created_at: self.prop("vanta_created")?.parse().ok()?,
            size: self.size.as_deref().and_then(|s| s.parse().ok()).unwrap_or(0),
            sha256: self.sha256_checksum.clone().or_else(|| self.prop("vanta_sha256").map(str::to_owned)),
            content_hash: self.prop("vanta_content").unwrap_or_default().to_owned(),
            file_count: self.prop("vanta_files").and_then(|s| s.parse().ok()).unwrap_or(0),
        })
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct FileList {
    #[serde(default)]
    files: Vec<DriveFile>,
    next_page_token: Option<String>,
}

#[derive(Deserialize)]
struct ApiError {
    error: ApiErrorBody,
}

#[derive(Deserialize)]
struct ApiErrorBody {
    #[serde(default)]
    message: String,
    #[serde(default)]
    errors: Vec<ApiErrorReason>,
}

#[derive(Deserialize)]
struct ApiErrorReason {
    #[serde(default)]
    reason: String,
}

async fn api_error(response: Response) -> AppError {
    let status = response.status();
    let body: Option<ApiError> = response.json().await.ok();
    error_from(status, body.as_ref())
}

fn reason_of(body: Option<&ApiError>) -> &str {
    body.and_then(|b| b.error.errors.first()).map(|r| r.reason.as_str()).unwrap_or_default()
}

fn error_from(status: StatusCode, body: Option<&ApiError>) -> AppError {
    let reason = reason_of(body);
    let message: String = body.map(|b| b.error.message.chars().take(160).collect()).unwrap_or_default();
    match (status, reason) {
        (StatusCode::NOT_FOUND, _) => AppError::NotFound("Drive dosyası".into()),
        (_, "storageQuotaExceeded") => AppError::Remote("Google Drive depolama alanı dolu".into()),
        (StatusCode::FORBIDDEN, "insufficientPermissions" | "appNotAuthorizedToFile") => {
            AppError::Remote("Bu dosyaya erişim izni yok (yalnızca aynı OAuth istemcisiyle oluşturulan yedekler görülebilir)".into())
        }
        (StatusCode::UNAUTHORIZED, _) => AppError::AuthRequired,
        _ => AppError::Remote(format!("Google Drive hatası ({status}) {message}")),
    }
}

// ── Retrying ──────────────────────────────────────────────────────────────

/// What a failed request leads to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Verdict {
    /// Passing trouble (the line dropped, Drive is busy): try again after a wait.
    Again,
    /// The upload session is gone: open a new one and send from byte 0.
    Expired,
    /// Ends the upload (sign-in, permission, quota, a bad request…).
    Stop,
}

/// An answer's status and Drive's error reason. Pure.
fn verdict_of_status(status: u16, reason: &str) -> Verdict {
    match status {
        408 | 429 | 500..=599 => Verdict::Again,
        403 if matches!(reason, "rateLimitExceeded" | "userRateLimitExceeded") => Verdict::Again,
        // Only a session address answers these for an expired session; the
        // request that opens one treats them as the end (`Drive::open_upload`).
        404 | 410 => Verdict::Expired,
        _ => Verdict::Stop,
    }
}

/// A request that got no answer (the connection dropped, it timed out, the
/// token could not be renewed for the same reason or because the token server
/// is busy, `oauth::token_error`). Pure.
fn verdict_of_error(err: &AppError) -> Verdict {
    match err {
        AppError::Http(e) if !e.is_builder() && !e.is_redirect() => Verdict::Again,
        _ => Verdict::Stop,
    }
}

/// `Retry-After` in seconds (Drive's form; a date is not looked at). Pure.
fn parse_retry_after(value: &str) -> Option<Duration> {
    value.trim().parse::<u64>().ok().map(Duration::from_secs)
}

/// The tries one upload (or one read) has spent and the time it waited.
#[derive(Debug)]
struct Retries {
    /// How many failures in a row end it.
    streak_limit: u32,
    streak: u32,
    total: u32,
    waited: Duration,
}

impl Default for Retries {
    fn default() -> Self {
        Self { streak_limit: STREAK_LIMIT, streak: 0, total: 0, waited: Duration::ZERO }
    }
}

impl Retries {
    /// For a request that only reads.
    fn few() -> Self {
        Self { streak_limit: READ_LIMIT, ..Self::default() }
    }

    /// The wait before the next try, or `None`: the upload gives up. Doubles
    /// with every failure in a row; a `Retry-After` the server sent is waited
    /// for (at most [`RETRY_AFTER_MAX`]). Pure.
    fn next_wait(&mut self, retry_after: Option<Duration>) -> Option<Duration> {
        if self.streak >= self.streak_limit || self.total >= RETRY_LIMIT {
            return None;
        }
        let backoff = WAIT_FIRST.saturating_mul(1u32 << self.streak.min(16)).min(WAIT_STEP_MAX);
        let wait = retry_after.map_or(backoff, |asked| asked.min(RETRY_AFTER_MAX).max(backoff));
        let waited = self.waited.saturating_add(wait);
        if waited > WAIT_LIMIT {
            return None;
        }
        self.streak += 1;
        self.total += 1;
        self.waited = waited;
        Some(wait)
    }

    /// Drive confirmed more bytes: the failures in a row start over.
    fn progressed(&mut self) {
        self.streak = 0;
    }
}

/// A request that did not go through.
struct Failure {
    verdict: Verdict,
    /// The answer's status; `None` = no answer.
    status: Option<u16>,
    retry_after: Option<Duration>,
    error: AppError,
}

impl Failure {
    fn unanswered(error: AppError) -> Self {
        Self { verdict: verdict_of_error(&error), status: None, retry_after: None, error }
    }

    async fn answered(response: Response) -> Self {
        let status = response.status();
        let retry_after = response.headers().get(reqwest::header::RETRY_AFTER).and_then(|v| v.to_str().ok()).and_then(parse_retry_after);
        let body: Option<ApiError> = response.json().await.ok();
        Self {
            verdict: verdict_of_status(status.as_u16(), reason_of(body.as_ref())),
            status: Some(status.as_u16()),
            retry_after,
            error: error_from(status, body.as_ref()),
        }
    }
}

/// Waits before another try of `step`, or hands the failure's error back: it
/// is not worth one, or the tries are spent. Logs only the step, the
/// status and the counts (no name, id or address).
async fn wait_out(retries: &mut Retries, failure: Failure, step: &'static str) -> AppResult<()> {
    if failure.verdict != Verdict::Again {
        return Err(failure.error);
    }
    let Some(wait) = retries.next_wait(failure.retry_after) else {
        tracing::warn!(step, status = ?failure.status, tries = retries.total, waited_secs = retries.waited.as_secs(), "a Drive request failed too often; giving up");
        return Err(failure.error);
    };
    tracing::info!(step, status = ?failure.status, in_a_row = retries.streak, wait_secs = wait.as_secs(), "a Drive request failed; trying again");
    tokio::time::sleep(wait).await;
    Ok(())
}

/// How an upload session ended.
enum Sent {
    Done(DriveFile),
    /// Drive let it expire: start over with a new one.
    Expired,
}

/// What Drive says it has of an upload.
enum Status {
    Done(DriveFile),
    /// Bytes confirmed.
    Has(u64),
}

/// Cheap `Clone` handle.
#[derive(Clone)]
pub struct Drive {
    http: reqwest::Client,
    auth: GoogleAuth,
}

impl Drive {
    pub fn new(http: reqwest::Client, auth: GoogleAuth) -> Self {
        Self { http, auth }
    }

    /// Sends with a bearer token; on 401 refreshes once and retries.
    async fn send(&self, build: impl Fn(&reqwest::Client) -> RequestBuilder) -> AppResult<Response> {
        let token = self.auth.access_token().await?;
        let response = build(&self.http).bearer_auth(&token).send().await.map_err(|e| AppError::Http(e.without_url()))?;
        if response.status() != StatusCode::UNAUTHORIZED {
            return Ok(response);
        }
        self.auth.invalidate(&token).await;
        let token = self.auth.access_token().await?;
        build(&self.http).bearer_auth(&token).send().await.map_err(|e| AppError::Http(e.without_url()))
    }

    async fn json<T: for<'de> Deserialize<'de>>(&self, build: impl Fn(&reqwest::Client) -> RequestBuilder) -> AppResult<T> {
        let response = self.send(build).await?;
        if !response.status().is_success() {
            return Err(api_error(response).await);
        }
        Ok(response.json().await?)
    }

    /// [`Drive::json`] for a request that only reads, so that sending it twice
    /// does no harm: a passing failure is waited out a few times. Never for one
    /// that creates something: an answer lost on the way would leave two of it.
    async fn read<T: for<'de> Deserialize<'de>>(&self, build: impl Fn(&reqwest::Client) -> RequestBuilder) -> AppResult<T> {
        let mut retries = Retries::few();
        loop {
            let mut failure = match self.send(&build).await {
                Ok(response) if response.status().is_success() => match response.json().await {
                    Ok(found) => return Ok(found),
                    Err(err) => Failure::unanswered(AppError::Http(err.without_url())),
                },
                Ok(response) => Failure::answered(response).await,
                Err(err) => Failure::unanswered(err),
            };
            failure.retry_after = failure.retry_after.map(|asked| asked.min(READ_RETRY_AFTER_MAX));
            wait_out(&mut retries, failure, "read").await?;
        }
    }

    pub async fn list(&self, q: &str) -> AppResult<Vec<DriveFile>> {
        let mut out = Vec::new();
        let mut page: Option<String> = None;
        let fields = format!("nextPageToken,files({FILE_FIELDS})");
        loop {
            let token = page.clone();
            let list: FileList = self
                .read(|http| {
                    let mut req = http.get(API).query(&[("q", q), ("fields", fields.as_str()), ("pageSize", "1000"), ("spaces", "drive")]);
                    if let Some(t) = &token {
                        req = req.query(&[("pageToken", t.as_str())]);
                    }
                    req.timeout(Duration::from_secs(30))
                })
                .await?;
            out.extend(list.files);
            match list.next_page_token {
                Some(next) if out.len() < 100_000 => page = Some(next),
                _ => return Ok(out),
            }
        }
    }

    pub async fn get(&self, id: &str) -> AppResult<DriveFile> {
        let id = checked_id(id)?;
        self.read(|http| http.get(format!("{API}/{id}")).query(&[("fields", FILE_FIELDS)]).timeout(Duration::from_secs(20))).await
    }

    /// `true` if `id` is a folder that still exists and is not in the trash.
    pub async fn folder_alive(&self, id: &str) -> AppResult<bool> {
        match self.get(id).await {
            Ok(file) => Ok(!file.trashed),
            Err(AppError::NotFound(_)) => Ok(false),
            Err(err) => Err(err),
        }
    }

    pub async fn create_folder(&self, name: &str, parent: Option<&str>, props: &[(&str, &str)]) -> AppResult<String> {
        let props: HashMap<&str, &str> = props.iter().copied().collect();
        let mut body = json!({ "name": name, "mimeType": FOLDER_MIME, "appProperties": props });
        if let Some(parent) = parent {
            body["parents"] = json!([checked_id(parent)?]);
        }
        let file: DriveFile = self.json(|http| http.post(API).query(&[("fields", "id")]).json(&body).timeout(Duration::from_secs(20))).await?;
        Ok(file.id)
    }

    pub async fn find_root(&self) -> AppResult<Option<String>> {
        let q = format!("mimeType='{FOLDER_MIME}' and trashed=false and appProperties has {{ key='vanta_root' and value='1' }}");
        Ok(self.list(&q).await?.into_iter().next().map(|f| f.id))
    }

    pub async fn ensure_root(&self, cached: Option<&str>) -> AppResult<String> {
        if let Some(id) = cached.filter(|id| valid_id(id))
            && self.folder_alive(id).await?
        {
            return Ok(id.to_owned());
        }
        if let Some(id) = self.find_root().await? {
            return Ok(id);
        }
        self.create_folder(ROOT_FOLDER_NAME, None, &[("vanta_root", "1")]).await
    }

    pub async fn game_folders(&self, root: &str) -> AppResult<Vec<DriveFile>> {
        let q = format!("'{}' in parents and mimeType='{FOLDER_MIME}' and trashed=false", q_literal(checked_id(root)?));
        Ok(self.list(&q).await?.into_iter().filter(|f| f.prop("vanta_game_id").is_some()).collect())
    }

    /// Makes a folder labelled for `game_id` (`orphans::own_folder` found none).
    pub async fn create_game_folder(&self, root: &str, game_id: &str, name: &str, title: &str) -> AppResult<String> {
        self.create_folder(name, Some(root), &[("vanta_game_id", game_id), ("vanta_title", &prop_title(title))]).await
    }

    /// The folder labelled for `game_id`, if Drive has one.
    pub async fn find_game_folder(&self, root: &str, game_id: &str) -> AppResult<Option<String>> {
        let q = format!(
            "'{}' in parents and mimeType='{FOLDER_MIME}' and trashed=false and appProperties has {{ key='vanta_game_id' and value='{}' }}",
            q_literal(checked_id(root)?),
            q_literal(game_id)
        );
        Ok(self.list(&q).await?.into_iter().next().map(|f| f.id))
    }

    /// Moves one of our files from folder `from` into folder `to`.
    pub async fn move_file(&self, id: &str, from: &str, to: &str) -> AppResult<()> {
        let (id, from, to) = (checked_id(id)?, checked_id(from)?, checked_id(to)?);
        let response = self
            .send(|http| {
                http.patch(format!("{API}/{id}"))
                    .query(&[("addParents", to), ("removeParents", from), ("fields", "id")])
                    .json(&json!({}))
                    .timeout(Duration::from_secs(20))
            })
            .await?;
        if response.status().is_success() { Ok(()) } else { Err(api_error(response).await) }
    }

    /// The playtime files (`playtime::FILE_NAME`) in `folder`; normally one.
    pub async fn playtime_files(&self, folder: &str) -> AppResult<Vec<DriveFile>> {
        let q = format!(
            "'{}' in parents and trashed=false and appProperties has {{ key='vanta_kind' and value='playtime' }}",
            q_literal(checked_id(folder)?)
        );
        self.list(&q).await
    }

    /// Every playtime file this client made, in any folder (a Drive scan).
    pub async fn all_playtime_files(&self) -> AppResult<Vec<DriveFile>> {
        self.list("trashed=false and appProperties has { key='vanta_kind' and value='playtime' }").await
    }

    /// A small file's bytes, at most `max_bytes`.
    pub async fn read_small(&self, id: &str, max_bytes: u64) -> AppResult<Vec<u8>> {
        let id = checked_id(id)?;
        let mut response =
            self.send(|http| http.get(format!("{API}/{id}")).query(&[("alt", "media")]).timeout(Duration::from_secs(60))).await?;
        if !response.status().is_success() {
            return Err(api_error(response).await);
        }
        let mut out = Vec::new();
        while let Some(chunk) = response.chunk().await? {
            if (out.len() + chunk.len()) as u64 > max_bytes {
                return Err(AppError::Integrity("Drive dosyası beklenenden büyük".into()));
            }
            out.extend_from_slice(&chunk);
        }
        Ok(out)
    }

    /// Writes a small JSON file with its `appProperties`: over `existing`,
    /// or as a new file in `folder`. Returns its id.
    pub async fn write_json(
        &self,
        existing: Option<&str>,
        folder: &str,
        name: &str,
        props: &[(&str, &str)],
        body: &[u8],
    ) -> AppResult<String> {
        let props: HashMap<&str, &str> = props.iter().copied().collect();
        let mut metadata = json!({ "name": name, "appProperties": props });
        if existing.is_none() {
            metadata["parents"] = json!([checked_id(folder)?]);
            metadata["mimeType"] = json!("application/json");
        }
        let mut payload = format!("--{BOUNDARY}\r\nContent-Type: application/json; charset=UTF-8\r\n\r\n{metadata}\r\n--{BOUNDARY}\r\nContent-Type: application/json\r\n\r\n").into_bytes();
        payload.extend_from_slice(body);
        payload.extend_from_slice(format!("\r\n--{BOUNDARY}--").as_bytes());
        let content_type = format!("multipart/related; boundary={BOUNDARY}");
        let url = match existing {
            Some(id) => format!("{UPLOAD_API}/{}", checked_id(id)?),
            None => UPLOAD_API.to_owned(),
        };
        let file: DriveFile = self
            .json(|http| {
                let request = if existing.is_some() { http.patch(&url) } else { http.post(&url) };
                request
                    .query(&[("uploadType", "multipart"), ("fields", "id")])
                    .header(reqwest::header::CONTENT_TYPE, &content_type)
                    .body(payload.clone())
                    .timeout(Duration::from_secs(60))
            })
            .await?;
        Ok(file.id)
    }

    /// Whether nothing (not in the bin) is left in `folder`.
    pub async fn is_empty(&self, folder: &str) -> AppResult<bool> {
        let q = format!("'{}' in parents and trashed=false", q_literal(checked_id(folder)?));
        Ok(self.list(&q).await?.is_empty())
    }

    pub async fn snapshots(&self, folder: &str) -> AppResult<Vec<RemoteSnapshot>> {
        let q = format!(
            "'{}' in parents and trashed=false and appProperties has {{ key='vanta_kind' and value='snapshot' }}",
            q_literal(checked_id(folder)?)
        );
        Ok(self.list(&q).await?.iter().filter_map(DriveFile::to_snapshot).collect())
    }

    /// Re-labels a game folder for another library game (adopting a backup
    /// made before a reinstall).
    pub async fn adopt_folder(&self, folder: &str, game_id: &str, name: &str, title: &str) -> AppResult<()> {
        let folder = checked_id(folder)?;
        let body = json!({ "name": name, "appProperties": { "vanta_game_id": game_id, "vanta_title": prop_title(title) } });
        let response = self
            .send(|http| http.patch(format!("{API}/{folder}")).query(&[("fields", "id")]).json(&body).timeout(Duration::from_secs(20)))
            .await?;
        if response.status().is_success() { Ok(()) } else { Err(api_error(response).await) }
    }

    /// Moves `id` (a folder with everything in it) to the Drive trash. One
    /// that is gone already counts as done.
    pub async fn trash(&self, id: &str) -> AppResult<()> {
        let id = checked_id(id)?;
        let body = json!({ "trashed": true });
        let response = self
            .send(|http| http.patch(format!("{API}/{id}")).query(&[("fields", "id")]).json(&body).timeout(Duration::from_secs(20)))
            .await?;
        match response.status() {
            s if s.is_success() || s == StatusCode::NOT_FOUND => Ok(()),
            _ => Err(api_error(response).await),
        }
    }

    pub async fn delete(&self, id: &str) -> AppResult<()> {
        let id = checked_id(id)?;
        let response = self.send(|http| http.delete(format!("{API}/{id}")).timeout(Duration::from_secs(20))).await?;
        match response.status() {
            s if s.is_success() || s == StatusCode::NOT_FOUND => Ok(()),
            _ => Err(api_error(response).await),
        }
    }

    /// Resumable upload of `upload.path`. `progress(sent, total)` after each chunk.
    ///
    /// A request that fails for a passing reason (no answer, a timeout, 408,
    /// 429, 5xx, Drive's rate limit) is tried again after a growing wait
    /// ([`Retries`]); after such a failure Drive is first asked how much it
    /// has, and sending goes on from there. A session Drive let expire is
    /// opened again ([`SESSION_RESTARTS`]). Sign-in, permission and quota
    /// errors end the upload at once.
    pub async fn upload(&self, upload: &PreparedUpload, progress: &(dyn Fn(u64, u64) + Send + Sync)) -> AppResult<DriveFile> {
        let created = upload.created_at.to_string();
        let files = upload.file_count.to_string();
        let metadata = json!({
            "name": upload.name,
            "parents": [checked_id(&upload.folder_id)?],
            "mimeType": "application/zstd",
            "appProperties": {
                "vanta_kind": "snapshot",
                "vanta_game_id": upload.game_id,
                "vanta_created": created,
                "vanta_sha256": upload.sha256,
                "vanta_content": upload.content_hash,
                "vanta_files": files,
            },
        });
        let total = upload.size;
        let mut retries = Retries::default();
        let mut restarts = 0u32;
        loop {
            let session = self.open_upload(&metadata, total, &mut retries).await?;
            match self.send_chunks(&session, upload, progress, &mut retries).await? {
                Sent::Done(file) => return Ok(file),
                Sent::Expired if restarts < SESSION_RESTARTS => {
                    restarts += 1;
                    tracing::warn!(restarts, "a Drive upload session expired; the upload starts over");
                    progress(0, total);
                }
                Sent::Expired => return Err(AppError::Remote("Drive yükleme oturumu sona erdi; yedek yeniden denenebilir".into())),
            }
        }
    }

    /// Opens a resumable upload session; its address.
    async fn open_upload(&self, metadata: &serde_json::Value, total: u64, retries: &mut Retries) -> AppResult<reqwest::Url> {
        loop {
            let sent = self
                .send(|http| {
                    http.post(UPLOAD_API)
                        .query(&[("uploadType", "resumable"), ("fields", FILE_FIELDS)])
                        .header("X-Upload-Content-Type", "application/zstd")
                        .header("X-Upload-Content-Length", total.to_string())
                        .json(metadata)
                        .timeout(Duration::from_secs(30))
                })
                .await;
            let failure = match sent {
                Ok(start) if start.status().is_success() => {
                    return start
                        .headers()
                        .get(reqwest::header::LOCATION)
                        .and_then(|v| v.to_str().ok())
                        .and_then(|s| reqwest::Url::parse(s).ok())
                        .filter(|u| u.scheme() == "https" && u.host_str() == Some(UPLOAD_HOST))
                        .ok_or_else(|| AppError::Remote("Drive yükleme oturumu açılamadı".into()));
                }
                Ok(start) => Failure::answered(start).await,
                Err(err) => Failure::unanswered(err),
            };
            // Here a 404 is the folder, not an expired session: `wait_out` ends it.
            wait_out(retries, failure, "open").await?;
        }
    }

    /// Sends the file into `session` chunk by chunk.
    async fn send_chunks(
        &self,
        session: &reqwest::Url,
        upload: &PreparedUpload,
        progress: &(dyn Fn(u64, u64) + Send + Sync),
        retries: &mut Retries,
    ) -> AppResult<Sent> {
        let total = upload.size;
        let mut offset = 0u64;
        // After a failure the chunk may have arrived in part, whole or not
        // at all: Drive is asked before anything more is sent.
        let mut unsure = false;
        loop {
            if unsure {
                match self.upload_status(session, total).await {
                    Ok(Status::Done(file)) => {
                        progress(total, total);
                        return Ok(Sent::Done(file));
                    }
                    Ok(Status::Has(confirmed)) => {
                        if confirmed > offset {
                            retries.progressed();
                        }
                        offset = confirmed;
                        unsure = false;
                        progress(offset, total);
                    }
                    Err(failure) if failure.verdict == Verdict::Expired => return Ok(Sent::Expired),
                    Err(failure) => {
                        wait_out(retries, failure, "status").await?;
                        continue;
                    }
                }
            }
            let path = upload.path.clone();
            let chunk = tauri::async_runtime::spawn_blocking(move || read_chunk(&path, offset)).await??;
            let end = offset + chunk.len() as u64;
            let range = if chunk.is_empty() { format!("bytes */{total}") } else { format!("bytes {offset}-{}/{total}", end - 1) };
            let sent = self
                .send(|http| {
                    http.put(session.clone())
                        .header(reqwest::header::CONTENT_RANGE, &range)
                        .body(chunk.clone())
                        .timeout(Duration::from_secs(300))
                })
                .await;
            let failure = match sent {
                Ok(response) => match response.status().as_u16() {
                    200 | 201 => match response.json::<DriveFile>().await {
                        Ok(file) => {
                            progress(total, total);
                            return Ok(Sent::Done(file));
                        }
                        // The answer was cut off on the way: Drive tells it again.
                        Err(err) => Failure::unanswered(AppError::Http(err.without_url())),
                    },
                    308 => {
                        let confirmed = confirmed_offset(&response).unwrap_or(0);
                        if confirmed > offset {
                            retries.progressed();
                            offset = confirmed;
                            progress(offset, total);
                            continue;
                        }
                        // Nothing of the chunk was kept: not sent again without end.
                        offset = confirmed;
                        Failure {
                            verdict: Verdict::Again,
                            status: Some(308),
                            retry_after: None,
                            error: AppError::Remote("Google Drive yüklemeyi ilerletmedi".into()),
                        }
                    }
                    _ => Failure::answered(response).await,
                },
                Err(err) => Failure::unanswered(err),
            };
            if failure.verdict == Verdict::Expired {
                return Ok(Sent::Expired);
            }
            wait_out(retries, failure, "chunk").await?;
            unsure = true;
        }
    }

    /// Asks an upload session how much it has.
    async fn upload_status(&self, session: &reqwest::Url, total: u64) -> Result<Status, Failure> {
        let range = format!("bytes */{total}");
        let response = self
            .send(|http| http.put(session.clone()).header(reqwest::header::CONTENT_RANGE, &range).timeout(Duration::from_secs(30)))
            .await
            .map_err(Failure::unanswered)?;
        match response.status().as_u16() {
            200 | 201 => response.json().await.map(Status::Done).map_err(|err| Failure::unanswered(AppError::Http(err.without_url()))),
            308 => Ok(Status::Has(confirmed_offset(&response).unwrap_or(0))),
            _ => Err(Failure::answered(response).await),
        }
    }

    /// Streams file `id` into `dest`, at most `max_bytes`.
    pub async fn download(&self, id: &str, dest: &Path, max_bytes: u64) -> AppResult<u64> {
        let id = checked_id(id)?;
        let mut response = self
            .send(|http| http.get(format!("{API}/{id}")).query(&[("alt", "media")]).timeout(Duration::from_secs(1800)))
            .await?;
        if !response.status().is_success() {
            return Err(api_error(response).await);
        }
        let path = dest.to_path_buf();
        let file = tauri::async_runtime::spawn_blocking(move || std::fs::File::create(path)).await??;
        let writer = Arc::new(std::sync::Mutex::new(std::io::BufWriter::new(file)));
        let mut written = 0u64;
        while let Some(chunk) = response.chunk().await? {
            written += chunk.len() as u64;
            if written > max_bytes {
                return Err(AppError::Integrity("Yedek dosyası beklenenden büyük".into()));
            }
            let writer = writer.clone();
            tauri::async_runtime::spawn_blocking(move || {
                let mut w = writer.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                w.write_all(&chunk)
            })
            .await??;
        }
        tauri::async_runtime::spawn_blocking(move || {
            let mut w = writer.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            w.flush()
        })
        .await??;
        Ok(written)
    }
}

/// An `appProperties` value for the title: key + value must stay ≤ 124 bytes.
fn prop_title(title: &str) -> String {
    let mut out = String::new();
    for c in title.chars() {
        if out.len() + c.len_utf8() > 100 {
            break;
        }
        out.push(c);
    }
    out
}

fn read_chunk(path: &Path, offset: u64) -> AppResult<Vec<u8>> {
    let mut file = std::fs::File::open(path)?;
    file.seek(SeekFrom::Start(offset))?;
    let mut buf = Vec::with_capacity(CHUNK);
    file.take(CHUNK as u64).read_to_end(&mut buf)?;
    Ok(buf)
}

/// `Range: bytes=0-N` → `N + 1`.
fn confirmed_offset(response: &Response) -> Option<u64> {
    let range = response.headers().get(reqwest::header::RANGE)?.to_str().ok()?;
    parse_range_end(range)
}

fn parse_range_end(range: &str) -> Option<u64> {
    let end: u64 = range.strip_prefix("bytes=")?.split_once('-')?.1.trim().parse().ok()?;
    end.checked_add(1)
}

/// `SnapshotRemote` over [`Drive`], reporting upload progress.
pub struct DriveRemote<'a> {
    pub drive: &'a Drive,
    pub progress: &'a (dyn Fn(u64, u64) + Send + Sync),
}

impl SnapshotRemote for DriveRemote<'_> {
    async fn upload(&self, upload: &PreparedUpload) -> AppResult<RemoteSnapshot> {
        let mut file = self.drive.upload(upload, self.progress).await?;
        if file.sha256_checksum.is_none() {
            // Checksums can lag a moment behind the upload response.
            tokio::time::sleep(Duration::from_secs(2)).await;
            file = self.drive.get(&file.id).await?;
        }
        let mut snapshot = file.to_snapshot().ok_or_else(|| AppError::Remote("Drive yükleme yanıtı eksik".into()))?;
        snapshot.sha256 = file.sha256_checksum;
        Ok(snapshot)
    }

    async fn list(&self, folder_id: &str) -> AppResult<Vec<RemoteSnapshot>> {
        self.drive.snapshots(folder_id).await
    }

    async fn delete(&self, id: &str) -> AppResult<()> {
        self.drive.delete(id).await
    }
}

impl BackupFolders for Drive {
    async fn labelled_folder(&self, root: &str, game_id: &str) -> AppResult<Option<String>> {
        self.find_game_folder(root, game_id).await
    }

    async fn folder_owner(&self, folder: &str) -> AppResult<Option<String>> {
        if !valid_id(folder) {
            return Ok(None);
        }
        match self.get(folder).await {
            Ok(file) if !file.trashed => Ok(file.prop("vanta_game_id").map(str::to_owned)),
            Ok(_) | Err(AppError::NotFound(_)) => Ok(None),
            Err(err) => Err(err),
        }
    }

    async fn relabel_folder(&self, folder: &str, game_id: &str, name: &str, title: &str) -> AppResult<()> {
        self.adopt_folder(folder, game_id, name, title).await
    }

    async fn trash_folder(&self, folder: &str) -> AppResult<()> {
        self.trash(folder).await
    }

    async fn folder_title(&self, folder: &str) -> AppResult<Option<String>> {
        match self.get(folder).await {
            Ok(file) if !file.trashed => Ok(file.prop("vanta_title").map(str::to_owned)),
            Ok(_) | Err(AppError::NotFound(_)) => Ok(None),
            Err(err) => Err(err),
        }
    }

    async fn read_playtime(&self, folder: &str) -> AppResult<Vec<Vec<u8>>> {
        let mut found = Vec::new();
        for file in self.playtime_files(folder).await? {
            found.push(self.read_small(&file.id, playtime::MAX_BYTES).await?);
        }
        Ok(found)
    }
}

#[cfg(test)]
mod tests {
    use super::super::oauth::token_error;
    use super::*;

    #[test]
    fn ids_from_the_ui_cannot_reach_other_endpoints() {
        assert!(valid_id("1AbC-_xyz"));
        for bad in ["", "../about", "a/b", "a?alt=media", "a b", "a%2F"] {
            assert!(!valid_id(bad), "{bad}");
        }
    }

    #[test]
    fn query_literals_are_escaped() {
        assert_eq!(q_literal(r"it's a\b"), r"it\'s a\\b");
    }

    #[test]
    fn resumable_ranges_parse() {
        assert_eq!(parse_range_end("bytes=0-8388607"), Some(8_388_608));
        assert_eq!(parse_range_end("bytes=0-"), None);
        assert_eq!(parse_range_end("garbage"), None);
    }

    #[test]
    fn passing_failures_are_tried_again_and_auth_or_permission_ones_are_not() {
        for status in [408, 429, 500, 502, 503, 504] {
            assert_eq!(verdict_of_status(status, ""), Verdict::Again, "{status}");
        }
        assert_eq!(verdict_of_status(403, "rateLimitExceeded"), Verdict::Again);
        assert_eq!(verdict_of_status(403, "userRateLimitExceeded"), Verdict::Again);
        for (status, reason) in [(401, ""), (403, "insufficientPermissions"), (403, "storageQuotaExceeded"), (403, ""), (400, ""), (413, "")] {
            assert_eq!(verdict_of_status(status, reason), Verdict::Stop, "{status} {reason}");
        }
        assert_eq!(verdict_of_status(404, ""), Verdict::Expired);
        assert_eq!(verdict_of_status(410, ""), Verdict::Expired);
    }

    #[test]
    fn only_a_request_without_an_answer_is_tried_again() -> AppResult<()> {
        let Err(built) = reqwest::Client::new().get("not a url").build() else {
            return Err(AppError::Integrity("a bad address must not build".into()));
        };
        assert_eq!(verdict_of_error(&AppError::Http(built)), Verdict::Stop, "a request that cannot be made never will be");
        assert_eq!(verdict_of_error(&AppError::AuthRequired), Verdict::Stop);
        assert_eq!(verdict_of_error(&AppError::Remote("x".into())), Verdict::Stop);
        assert_eq!(verdict_of_error(&AppError::Cancelled), Verdict::Stop);
        Ok(())
    }

    /// One 503 while the token was renewed used to end the whole backup.
    #[tokio::test]
    async fn a_busy_token_server_is_passing_trouble_and_a_refusal_is_not() -> AppResult<()> {
        let answer = |status: u16, body: &'static str| {
            tauri::http::Response::builder().status(status).body(body).map(Response::from).map_err(|e| AppError::Remote(e.to_string()))
        };
        for status in [408, 429, 500, 503] {
            let err = token_error(answer(status, "busy")?).await;
            assert_eq!(verdict_of_error(&err), Verdict::Again, "{status}: {err}");
        }
        assert!(matches!(token_error(answer(400, r#"{"error":"invalid_grant"}"#)?).await, AppError::AuthRequired));
        assert_eq!(verdict_of_error(&token_error(answer(400, r#"{"error":"invalid_request"}"#)?).await), Verdict::Stop);
        Ok(())
    }

    #[test]
    fn a_read_is_tried_again_only_a_few_times() {
        let mut retries = Retries::few();
        let waits: Vec<u64> = std::iter::from_fn(|| retries.next_wait(None)).map(|w| w.as_secs()).collect();
        assert_eq!(waits, [2, 4], "somebody may be waiting for it");
    }

    #[test]
    fn retry_after_is_read_in_seconds() {
        assert_eq!(parse_retry_after(" 7 "), Some(Duration::from_secs(7)));
        assert_eq!(parse_retry_after("Wed, 21 Oct 2026 07:28:00 GMT"), None);
        assert_eq!(parse_retry_after(""), None);
    }

    #[test]
    fn waits_grow_and_end_after_a_bounded_streak() {
        let mut retries = Retries::default();
        let waits: Vec<u64> = std::iter::from_fn(|| retries.next_wait(None)).map(|w| w.as_secs()).collect();
        assert_eq!(waits, [2, 4, 8, 16, 32, 32], "doubling, capped, then given up");
        assert!(retries.waited <= WAIT_LIMIT);
    }

    #[test]
    fn retry_after_is_honoured_but_capped() {
        let mut retries = Retries::default();
        assert_eq!(retries.next_wait(Some(Duration::from_secs(20))), Some(Duration::from_secs(20)));
        assert_eq!(retries.next_wait(Some(Duration::from_secs(1))), Some(Duration::from_secs(4)), "never shorter than the backoff");
        assert_eq!(retries.next_wait(Some(Duration::from_secs(3600))), Some(RETRY_AFTER_MAX));
    }

    #[test]
    fn progress_restarts_the_streak_but_not_the_whole_uploads_budget() {
        let mut retries = Retries::default();
        let mut tries = 0;
        // Every other try confirms more bytes: only the upload's own limits end it.
        while retries.next_wait(None).is_some() {
            tries += 1;
            if tries % 2 == 0 {
                retries.progressed();
            }
            assert!(tries <= RETRY_LIMIT, "bounded over the whole upload");
        }
        assert!(retries.total <= RETRY_LIMIT);
        assert!(retries.waited <= WAIT_LIMIT, "bounded in time too");
        assert!(tries > STREAK_LIMIT, "progress let it go past one streak");
    }

    #[test]
    fn only_files_with_our_properties_are_snapshots() {
        let mut file = DriveFile {
            id: "f".into(),
            name: "snapshot_x.tar.zst".into(),
            size: Some("42".into()),
            sha256_checksum: None,
            app_properties: HashMap::from([
                ("vanta_kind".into(), "snapshot".into()),
                ("vanta_game_id".into(), "g".into()),
                ("vanta_created".into(), "100".into()),
                ("vanta_sha256".into(), "ab".into()),
                ("vanta_content".into(), "cd".into()),
                ("vanta_files".into(), "3".into()),
            ]),
            trashed: false,
            parents: Vec::new(),
        };
        let snap = file.to_snapshot();
        assert_eq!(snap.as_ref().map(|s| (s.size, s.created_at, s.file_count)), Some((42, 100, 3)));
        assert_eq!(snap.and_then(|s| s.sha256).as_deref(), Some("ab"));
        file.app_properties.remove("vanta_kind");
        assert!(file.to_snapshot().is_none());
    }
}
