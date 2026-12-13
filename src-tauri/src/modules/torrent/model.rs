//! Types of the torrent module, mirrored in `src/lib/tauri.ts`.

use serde::{Deserialize, Serialize};

/// Files listed in a preview; the rest is only counted.
pub const PREVIEW_FILES: usize = 500;

/// What the user asked to preview: a pasted magnet or a picked `.torrent` file.
#[derive(Debug, Clone, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum InspectSource {
    Magnet { value: String },
    File { path: String },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PreviewFile {
    /// Path inside the torrent, parts joined with `/`.
    pub path: String,
    pub bytes: u64,
}

/// What a torrent holds, shown before anything is downloaded.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Preview {
    pub name: String,
    pub total_bytes: u64,
    pub file_count: usize,
    /// The first [`PREVIEW_FILES`] files.
    pub files: Vec<PreviewFile>,
    /// The folder it will go into unless the user picks another one.
    pub destination: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "state", rename_all = "camelCase")]
pub enum InspectState {
    /// Fetching the metadata (a magnet asks the swarm; up to 25 s).
    Resolving,
    Ready { preview: Preview },
    Failed { message: String },
}

/// Payload of `vanta://torrent-confirm`: one step of a preview.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct InspectUpdate {
    pub id: u64,
    pub title: String,
    #[serde(flatten)]
    pub state: InspectState,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum TorrentStatus {
    /// Checking files already on disk.
    Checking,
    Downloading,
    /// Complete and uploading to others.
    Seeding,
    Paused,
    /// Complete and stopped.
    Completed,
    Error,
}

/// One row of the downloads list (`vanta://torrent-progress`, ~1 s).
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TorrentRow {
    pub id: usize,
    pub name: String,
    pub status: TorrentStatus,
    pub progress_bytes: u64,
    pub total_bytes: u64,
    /// Bytes per second.
    pub download_speed: u64,
    pub upload_speed: u64,
    pub uploaded_bytes: u64,
    /// Seconds left at the current speed; `None` when stalled or done.
    pub eta_secs: Option<u64>,
    pub error: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TorrentSettings {
    /// The folder new downloads go into (resolved, also when it is the default).
    pub download_dir: String,
    /// `true` while no folder was chosen: `Downloads\Vanta Deck`.
    pub is_default: bool,
    /// Keep uploading once complete. Off by default.
    pub seed_on_complete: bool,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TorrentSettingsInput {
    /// `None` = back to the default folder.
    pub download_dir: Option<String>,
    pub seed_on_complete: bool,
}
