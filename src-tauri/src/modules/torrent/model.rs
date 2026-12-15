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
    /// Piece map in `pieces::BINS` bins (`0..=100` each) while unfinished;
    /// empty once complete or while the engine has no map yet.
    pub pieces: Vec<u8>,
    /// Pieces the map stands for (`0` without a map): hover shows ranges.
    pub piece_count: u32,
}

/// One file a finished download brought, relative to its folder
/// (`completed_torrents.files_json`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CompletedFile {
    /// Parts joined with `/`; checked when the torrent was added.
    pub path: String,
    pub bytes: u64,
}

/// What is recorded when a finished download leaves the engine.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CompletedRecord {
    pub info_hash: String,
    pub name: String,
    pub total_bytes: u64,
    pub output_folder: String,
    pub files: Vec<CompletedFile>,
    pub completed_at: i64,
}

/// A repack installer found in a finished download.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SetupInfo {
    /// `setup.exe` relative to the download's folder (for display).
    pub relative_path: String,
    /// MD5 manifests are there to verify against.
    pub has_md5: bool,
    /// Folder name proposed for the installed game.
    pub suggested_name: String,
}

/// A finished download the engine no longer holds (its files are free).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CompletedDownload {
    pub id: i64,
    pub name: String,
    pub total_bytes: u64,
    pub folder: String,
    pub file_count: usize,
    pub completed_at: i64,
    /// The folder is still on disk.
    pub present: bool,
    pub setup: Option<SetupInfo>,
}

/// Payload of `vanta://torrent-completed`: the whole list, and the names of
/// downloads that finished downloading just now (not released by hand).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CompletedUpdate {
    pub items: Vec<CompletedDownload>,
    pub just_finished: Vec<String>,
}

/// A checked install folder and the room on its drive.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct InstallTarget {
    pub path: String,
    pub free_bytes: Option<u64>,
    pub exists: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum InstallPhase {
    /// `setup.exe` is running.
    Running,
    /// Closed after installing: exit 0 and a fresh uninstall log.
    Completed,
    /// Cancelled in the wizard (exit 2 / 5), or rolled back (nothing left).
    Cancelled,
    /// Closed with an Inno error code.
    Failed,
    /// Closed, files were written, but nothing proves it finished.
    Uncertain,
}

/// The components the installer recorded (`installer::inno_record`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ComponentAudit {
    pub selected: Vec<String>,
    pub deselected: Vec<String>,
    /// Selected components that install a redistributable.
    pub redist_selected: Vec<String>,
}

/// Payload of `vanta://install-progress` (about every 2 s while running).
/// `(run_id, seq)` orders the snapshots: a later run has a larger `run_id`,
/// a later snapshot of the same run a larger `seq`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct InstallProgress {
    /// Numbers the installer runs of this app session, from 1.
    pub run_id: u64,
    /// Grows with every snapshot sent (never repeats within a session).
    pub seq: u64,
    /// The user stopped following the run ("Takibi bırak"); nothing was ended.
    pub dismissed: bool,
    pub completed_id: i64,
    pub name: String,
    pub target: String,
    pub phase: InstallPhase,
    /// Bytes now in the install folder.
    pub written_bytes: u64,
    /// The installer process, while known.
    pub pid: Option<u32>,
    pub elevated: bool,
    pub started_at: i64,
    /// The installer's exit code, once it closed and it could be read.
    pub exit_code: Option<i32>,
    /// A redistributable installer (DirectX, Visual C++, …) is running now.
    pub redist_running: bool,
    /// The repack's after-install file check (QuickSFV) is open now.
    pub file_check_open: bool,
    /// From the installer's uninstall record, after it closed.
    pub components: Option<ComponentAudit>,
    /// The installed game keeps an MD5 list Vanta can verify it against.
    pub has_installed_manifest: bool,
}

/// Payload of `vanta://install-verify`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct VerifyUpdate {
    pub completed_id: i64,
    #[serde(flatten)]
    pub progress: super::installer::VerifyProgress,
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
    /// Download speed limit in KiB/s; `None` = unlimited.
    pub download_limit_kbps: Option<u32>,
    /// Upload speed limit in KiB/s; `None` = unlimited.
    pub upload_limit_kbps: Option<u32>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TorrentSettingsInput {
    /// `None` = back to the default folder.
    pub download_dir: Option<String>,
    pub seed_on_complete: bool,
    /// KiB/s; `None` or `0` = unlimited; above [`MAX_LIMIT_KBPS`] is refused.
    #[serde(default)]
    pub download_limit_kbps: Option<u32>,
    #[serde(default)]
    pub upload_limit_kbps: Option<u32>,
}

/// Highest speed limit accepted (KiB/s, about 1 GB/s): beyond it a limit is
/// meaningless and the byte rate would not fit the engine's 32-bit field.
pub const MAX_LIMIT_KBPS: u32 = 1_000_000;
