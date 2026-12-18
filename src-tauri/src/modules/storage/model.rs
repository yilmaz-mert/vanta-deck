//! Types of the storage module, mirrored in `src/lib/tauri.ts`.

use serde::Serialize;

/// One fixed drive.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Drive {
    /// `C:\`.
    pub mount: String,
    /// The volume label (may be empty).
    pub label: String,
    pub total_bytes: u64,
    pub free_bytes: u64,
    pub is_system: bool,
    /// What fills it; `None` when only the totals were asked for.
    pub breakdown: Option<Breakdown>,
}

/// The used part of a drive, split. `other` is whatever is neither of the rest.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Breakdown {
    pub games_bytes: u64,
    pub downloads_bytes: u64,
    pub app_data_bytes: u64,
    pub other_bytes: u64,
}

/// A library game's footprint and how long ago it was played.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GameStorage {
    pub game_id: String,
    pub title: String,
    pub install_dir: String,
    /// `C:\`; `None` for an unusual path.
    pub drive: Option<String>,
    /// `None` = the folder is missing.
    pub size_bytes: Option<u64>,
    pub last_played_at: Option<i64>,
    pub total_playtime_secs: i64,
    pub cover_path: Option<String>,
}

/// One child of an analysed folder.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FolderEntry {
    pub name: String,
    pub path: String,
    pub bytes: u64,
    pub files: u64,
    pub is_dir: bool,
    /// A folder that measured `0 B` (empty or unreadable: `$RECYCLE.BIN`,
    /// `WindowsApps`, an empty `Games`…): the list hides it unless asked.
    pub hidden: bool,
    /// Only for a folder big enough to open up in the map: the single-child
    /// folders under it, folded (`steamapps`, `common`), then `children`, the
    /// biggest of what lies in the last of them. Both empty otherwise.
    pub chain: Vec<String>,
    pub children: Vec<FolderEntry>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FolderScan {
    pub path: String,
    /// Where "up" goes; `None` at a drive root.
    pub parent: Option<String>,
    pub total_bytes: u64,
    pub total_files: u64,
    /// Biggest first, at most [`MAX_ENTRIES`].
    pub entries: Vec<FolderEntry>,
    /// Children beyond [`MAX_ENTRIES`] (their sizes are in the total).
    pub more: u32,
    /// Folders that refused access or links that were not followed.
    pub skipped: u64,
    pub cancelled: bool,
}

/// Payload of `vanta://storage-scan-progress`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ScanProgress {
    pub done: u32,
    pub total: u32,
    pub current: String,
}

pub const MAX_ENTRIES: usize = 200;
