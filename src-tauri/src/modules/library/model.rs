//! Library records as they cross the IPC seam. Mirrored in `src/lib/tauri.ts`.
//! Timestamps are unix seconds; paths are absolute Windows paths.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Game {
    pub id: String,
    pub title: String,
    pub exe_path: String,
    pub install_dir: String,
    pub launch_args: String,
    pub cover_path: Option<String>,
    pub hero_path: Option<String>,
    pub logo_path: Option<String>,
    /// `#rrggbb` derived from the cover (or hero) for the ambient glow.
    pub accent_color: Option<String>,
    pub steamgriddb_id: Option<i64>,
    pub total_playtime_secs: i64,
    pub last_played_at: Option<i64>,
    pub is_favorite: bool,
    pub added_at: i64,
    pub updated_at: i64,
}

/// A game about to be inserted (from a scan confirmation or manual add).
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NewGame {
    pub title: String,
    pub exe_path: String,
    pub install_dir: String,
}

/// User-editable fields from the "Düzenle" dialog.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GamePatch {
    pub title: String,
    pub exe_path: String,
    pub launch_args: String,
}

/// Validated values written by an edit (`GamePatch` after path checks).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GameDetails {
    pub title: String,
    pub exe_path: String,
    pub install_dir: String,
    pub launch_args: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ImportReport {
    pub added: usize,
    pub skipped: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ScanRoot {
    pub id: i64,
    pub path: String,
    pub added_at: i64,
}

/// Which artwork slot an image fills.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum ArtworkKind {
    Cover,
    Hero,
    Logo,
}

impl ArtworkKind {
    pub fn column(self) -> &'static str {
        match self {
            Self::Cover => "cover_path",
            Self::Hero => "hero_path",
            Self::Logo => "logo_path",
        }
    }

    pub fn file_stem(self) -> &'static str {
        match self {
            Self::Cover => "cover",
            Self::Hero => "hero",
            Self::Logo => "logo",
        }
    }
}

/// Live status pushed to every window on `vanta://game-status`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GameStatus {
    pub game_id: String,
    pub running: bool,
    pub started_at: Option<i64>,
}
