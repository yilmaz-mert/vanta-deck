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
//!   result includes Drive's own `sha256Checksum` for verification.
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
const CHUNK_RETRIES: u32 = 3;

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
    let reason = body.as_ref().and_then(|b| b.error.errors.first()).map(|r| r.reason.as_str()).unwrap_or_default();
    let message: String = body.as_ref().map(|b| b.error.message.chars().take(160).collect()).unwrap_or_default();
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

    pub async fn list(&self, q: &str) -> AppResult<Vec<DriveFile>> {
        let mut out = Vec::new();
        let mut page: Option<String> = None;
        let fields = format!("nextPageToken,files({FILE_FIELDS})");
        loop {
            let token = page.clone();
            let list: FileList = self
                .json(|http| {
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
        self.json(|http| http.get(format!("{API}/{id}")).query(&[("fields", FILE_FIELDS)]).timeout(Duration::from_secs(20))).await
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

    pub async fn ensure_game_folder(&self, root: &str, cached: Option<&str>, game_id: &str, name: &str, title: &str) -> AppResult<String> {
        if let Some(id) = cached.filter(|id| valid_id(id))
            && self.folder_alive(id).await?
        {
            return Ok(id.to_owned());
        }
        if let Some(found) = self.find_game_folder(root, game_id).await? {
            return Ok(found);
        }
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
        let start = self
            .send(|http| {
                http.post(UPLOAD_API)
                    .query(&[("uploadType", "resumable"), ("fields", FILE_FIELDS)])
                    .header("X-Upload-Content-Type", "application/zstd")
                    .header("X-Upload-Content-Length", total.to_string())
                    .json(&metadata)
                    .timeout(Duration::from_secs(30))
            })
            .await?;
        if !start.status().is_success() {
            return Err(api_error(start).await);
        }
        let session = start
            .headers()
            .get(reqwest::header::LOCATION)
            .and_then(|v| v.to_str().ok())
            .and_then(|s| reqwest::Url::parse(s).ok())
            .filter(|u| u.scheme() == "https" && u.host_str() == Some(UPLOAD_HOST))
            .ok_or_else(|| AppError::Remote("Drive yükleme oturumu açılamadı".into()))?;

        let mut offset = 0u64;
        let mut retries = 0u32;
        loop {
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
            let response = match sent {
                Ok(r) if r.status().is_server_error() && retries < CHUNK_RETRIES => {
                    retries += 1;
                    tokio::time::sleep(Duration::from_secs(2u64.pow(retries))).await;
                    continue;
                }
                Err(AppError::Http(_)) if retries < CHUNK_RETRIES => {
                    retries += 1;
                    tokio::time::sleep(Duration::from_secs(2u64.pow(retries))).await;
                    offset = self.resume_offset(&session, total).await?.unwrap_or(offset);
                    continue;
                }
                other => other?,
            };
            match response.status().as_u16() {
                200 | 201 => {
                    progress(total, total);
                    return Ok(response.json().await?);
                }
                308 => {
                    offset = confirmed_offset(&response).unwrap_or(0);
                    retries = 0;
                    progress(offset, total);
                }
                _ => return Err(api_error(response).await),
            }
        }
    }

    /// Asks a resumable session how much it has (None = could not tell).
    async fn resume_offset(&self, session: &reqwest::Url, total: u64) -> AppResult<Option<u64>> {
        let range = format!("bytes */{total}");
        let response = self
            .send(|http| http.put(session.clone()).header(reqwest::header::CONTENT_RANGE, &range).timeout(Duration::from_secs(30)))
            .await?;
        Ok((response.status().as_u16() == 308).then(|| confirmed_offset(&response).unwrap_or(0)))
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
}

#[cfg(test)]
mod tests {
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
