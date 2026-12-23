//! Cloud-save records and the IPC payloads built from them. Mirrored
//! field-for-field in `src/lib/tauri.ts` (serde `camelCase`).

use serde::{Deserialize, Serialize};

use crate::core::error::{AppError, AppResult, ErrorCode};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum PathSource {
    /// From the Ludusavi / PCGamingWiki manifest.
    Manifest,
    /// Added by the user, or adopted from a restored snapshot.
    Manual,
}

/// One configured save location (stored as JSON in `game_save_configs`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SavePath {
    /// Portable template, e.g. `%APPDATA%/Game/Saves` or `<install_dir>/save/*.sav`.
    pub template: String,
    pub source: PathSource,
}

/// What a game's row says went wrong last (column `last_error`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SaveError {
    /// Why a backup failed: Rust's Turkish text.
    Text(String),
    /// An earlier run ended in the middle of a restore: old and new saves may
    /// be mixed. The frontend words it.
    RestoreCut {
        /// Where the files it was about to overwrite were saved first.
        safety: Option<String>,
        /// The id the backup carries, when it is not the game's own: it is
        /// still among the unmatched ones then.
        from: Option<String>,
    },
}

/// [`SaveError::RestoreCut`] in the column.
#[derive(Serialize, Deserialize)]
struct StoredCut {
    code: String,
    safety: Option<String>,
    from: Option<String>,
}

impl SaveError {
    /// An identity (`src/lib/error-text.ts`), also in the database: never rename it.
    const RESTORE_CUT: &str = "cloud.restoreCut";

    /// The column holds a sentence, or for a cut-off restore the JSON
    /// `{"code":"cloud.restoreCut","safety":"C:\\…","from":null}`. Whatever is
    /// not that JSON is a sentence, so a row an older version wrote still shows.
    pub fn from_column(text: String) -> Self {
        match serde_json::from_str::<StoredCut>(&text) {
            Ok(StoredCut { code, safety, from }) if code == Self::RESTORE_CUT => Self::RestoreCut { safety, from },
            _ => Self::Text(text),
        }
    }

    pub fn to_column(&self) -> AppResult<String> {
        match self {
            Self::Text(text) => Ok(text.clone()),
            Self::RestoreCut { safety, from } => {
                let stored = StoredCut { code: Self::RESTORE_CUT.into(), safety: safety.clone(), from: from.clone() };
                serde_json::to_string(&stored).map_err(|e| AppError::InvalidInput(e.to_string()))
            }
        }
    }

    /// The Turkish text; the fallback of a coded one.
    pub fn message(&self) -> &str {
        match self {
            Self::Text(text) => text,
            Self::RestoreCut { .. } => "Geri yükleme yarım kaldı. Eski ve yeni kayıtlar karışmış olabilir. Oyunu açmadan önce yedeği yeniden geri yükle.",
        }
    }

    pub fn code(&self) -> Option<ErrorCode> {
        match self {
            Self::Text(_) => None,
            Self::RestoreCut { .. } => Some(ErrorCode::new(Self::RESTORE_CUT)),
        }
    }

    pub fn safety(&self) -> Option<&str> {
        match self {
            Self::Text(_) => None,
            Self::RestoreCut { safety, .. } => safety.as_deref(),
        }
    }

    pub fn from(&self) -> Option<&str> {
        match self {
            Self::Text(_) => None,
            Self::RestoreCut { from, .. } => from.as_deref(),
        }
    }
}

/// A row of `game_save_configs`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SaveConfig {
    pub game_id: String,
    pub manifest_name: Option<String>,
    pub paths: Vec<SavePath>,
    pub auto_backup: bool,
    pub drive_folder_id: Option<String>,
    pub last_local_hash: Option<String>,
    pub last_fingerprint: Option<String>,
    pub last_backup_at: Option<i64>,
    pub last_error: Option<SaveError>,
    /// The user excluded this game (online, keeps no local saves).
    pub ignored: bool,
}

impl SaveConfig {
    pub fn new(game_id: &str) -> Self {
        Self {
            game_id: game_id.to_owned(),
            manifest_name: None,
            paths: Vec::new(),
            auto_backup: true,
            drive_folder_id: None,
            last_local_hash: None,
            last_fingerprint: None,
            last_backup_at: None,
            last_error: None,
            ignored: false,
        }
    }

    pub fn templates(&self) -> Vec<String> {
        self.paths.iter().map(|p| p.template.clone()).collect()
    }
}

/// The library fields cloud save needs (read-only from `games`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GameRef {
    pub id: String,
    pub title: String,
    pub install_dir: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SavePathView {
    pub template: String,
    pub source: PathSource,
    /// Absolute path on this PC (`None` if a variable has no value here).
    pub resolved: Option<String>,
    /// Whether anything matches it right now.
    pub found: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum SaveState {
    /// No save location configured.
    NoPaths,
    /// Locations configured, but no save file exists yet.
    NoFiles,
    NeverBackedUp,
    UpToDate,
    Changed,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CloudGame {
    pub game_id: String,
    pub title: String,
    pub manifest_name: Option<String>,
    pub paths: Vec<SavePathView>,
    pub auto_backup: bool,
    pub state: SaveState,
    pub local_files: u32,
    pub local_bytes: u64,
    pub last_backup_at: Option<i64>,
    /// What went wrong last (Turkish fallback text)…
    pub last_error: Option<String>,
    /// …its code, when it has one: the frontend words that instead…
    pub last_error_code: Option<ErrorCode>,
    /// …and for a cut-off restore, where the overwritten files were saved.
    pub last_error_safety: Option<String>,
    /// The unmatched backup it was restoring, when it was not one of the game's own.
    pub last_error_from: Option<String>,
    pub snapshot_count: u32,
    pub busy: bool,
    pub ignored: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Snapshot {
    /// Drive file id.
    pub id: String,
    pub game_id: String,
    pub game_title: String,
    pub file_name: String,
    pub created_at: i64,
    pub size_bytes: u64,
    pub file_count: u32,
    pub sha256: String,
    pub content_hash: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CloudGameDetail {
    pub game: CloudGame,
    /// Newest first.
    pub snapshots: Vec<Snapshot>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CloudSettings {
    /// Back up automatically when a game exits.
    pub auto_backup: bool,
    /// Snapshots kept per game (1–20).
    pub keep_count: u32,
    /// Wait after a game exits before backing up (0–600 s).
    pub backup_delay_secs: u32,
}

impl Default for CloudSettings {
    fn default() -> Self {
        Self { auto_backup: true, keep_count: 5, backup_delay_secs: 15 }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ManifestStatus {
    pub available: bool,
    pub fetched_at: Option<i64>,
    pub games: u32,
}

/// How far the consent at Google is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum ConnectPhase {
    /// The browser is being opened.
    Opening,
    /// Google's page is open: the user's turn. Only now it can be opened again.
    Waiting,
    /// Google answered: the rest is asked and stored.
    Finishing,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CloudStatus {
    pub connected: bool,
    /// Google ended the connection, not the user (`repo::lose_connection`).
    pub connection_lost: bool,
    /// The browser consent that is open, if any.
    pub connecting: Option<ConnectPhase>,
    /// The user's OAuth client is stored (the values never leave Rust).
    pub client_configured: bool,
    /// This build carries Vanta Deck's own client: "Connect with Google"
    /// needs nothing pasted (Step 16.26). Only the flag leaves Rust.
    pub built_in_client: bool,
    pub account_email: Option<String>,
    pub last_sync_at: Option<i64>,
    /// Games being backed up or restored right now.
    pub active_jobs: Vec<String>,
    /// Games whose backup waits for its moment.
    pub waiting_jobs: Vec<String>,
    /// "Back up all" at work.
    pub backup_all: Option<BulkProgress>,
    pub settings: CloudSettings,
    pub manifest: ManifestStatus,
}

/// Outcome of "update the manifest now".
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ManifestRefresh {
    /// The server had nothing newer (`304`): nothing was downloaded.
    pub not_modified: bool,
    pub status: CloudStatus,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BackupResult {
    /// `false` = saves unchanged since the last snapshot; nothing uploaded.
    pub uploaded: bool,
    pub snapshot: Option<Snapshot>,
    pub pruned: u32,
}

/// How far "back up all" is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BulkProgress {
    pub done: u32,
    pub total: u32,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BackupAllReport {
    pub uploaded: u32,
    pub unchanged: u32,
    pub failed: u32,
    /// No save location or no files.
    pub skipped: u32,
    /// Games whose own backup the user stopped.
    pub cancelled: u32,
    /// The user stopped the whole run: the games after that were not looked at.
    pub stopped: bool,
}

/// Snapshots on Drive whose game is not in this library.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UnmatchedBackup {
    pub game_id: String,
    pub title: String,
    pub snapshot_count: u32,
    pub latest_snapshot_id: String,
    pub latest_at: i64,
    pub latest_size_bytes: u64,
    /// All its versions together.
    pub total_size_bytes: u64,
    /// A library game whose title matches, if any.
    pub suggested_game_id: Option<String>,
    /// Played time its folder's `playtime.json` holds, if it has one.
    pub playtime_secs: Option<u64>,
}

/// A game whose earlier backups linked themselves to it (payload of
/// `vanta://cloud-linked`, a list).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LinkedBackup {
    pub game_id: String,
    pub title: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RemoteScanReport {
    pub folders: u32,
    pub snapshots: u32,
    pub unmatched: Vec<UnmatchedBackup>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RestoreReport {
    pub files_restored: u32,
    /// Where the overwritten files were saved first (`None` = nothing was overwritten).
    pub safety_backup: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum SyncPhase {
    Queued,
    Scanning,
    Packing,
    Uploading,
    Unchanged,
    Done,
    Failed,
    /// Stopped by the user: not a failure.
    Cancelled,
    Downloading,
    Restoring,
    Restored,
    /// Found at start-up: an earlier run ended in the middle of a restore.
    /// `message` is where the files it overwrote were saved.
    RestoreCut,
}

/// Payload of `vanta://cloud-sync`.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SyncProgress {
    pub game_id: String,
    pub title: String,
    pub phase: SyncPhase,
    /// 0–1 while uploading/downloading.
    pub progress: Option<f64>,
    pub message: Option<String>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_cut_off_restore_is_a_code_in_the_error_column_and_a_sentence_stays_one() -> AppResult<()> {
        for (safety, from) in [(Some(r"C:\safe.tar.zst".to_owned()), None), (None, Some("old".to_owned()))] {
            let cut = SaveError::RestoreCut { safety: safety.clone(), from: from.clone() };
            let column = cut.to_column()?;
            assert!(column.starts_with(r#"{"code":"cloud.restoreCut""#), "shipped rows hold this: {column}");
            assert_eq!(SaveError::from_column(column), cut);
            assert_eq!((cut.code(), cut.safety()), (Some(ErrorCode::new("cloud.restoreCut")), safety.as_deref()));
            assert_eq!(cut.from(), from.as_deref());
        }
        let short = SaveError::from_column(r#"{"code":"cloud.restoreCut","safety":null}"#.into());
        assert_eq!(short, SaveError::RestoreCut { safety: None, from: None });
        // What an older version wrote, a failure of today and JSON of someone else.
        for text in ["Geri yükleme yarım kaldı; eski ve yeni kayıtlar karışmış olabilir.", "Ağ yok", r#"{"code":"other"}"#] {
            let read = SaveError::from_column(text.into());
            assert_eq!((read.message(), read.code(), read.safety()), (text, None, None));
            assert_eq!(read.to_column()?, text);
        }
        Ok(())
    }
}
