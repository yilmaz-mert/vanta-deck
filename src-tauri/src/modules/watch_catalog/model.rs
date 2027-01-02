//! What the page gets. Mirrored in `src/lib/tauri.ts`. No address and no
//! magnet is among it: only whether there is one.

use serde::{Deserialize, Serialize};

use super::read::Span;
use crate::core::error::ErrorCode;
use crate::core::source_tool::{Outcome, Phase, Step};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Kind {
    Film,
    Series,
}

/// What an entry's own button can open.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Offer {
    None,
    /// The whole of it, or the only part there is.
    One,
    /// Seasons or episodes: one of them has to be chosen.
    Parts,
}

/// One card.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WatchEntry {
    pub id: String,
    pub kind: Kind,
    pub anime: bool,
    pub name: String,
    pub original_name: Option<String>,
    pub year: Option<u32>,
    pub genres: Vec<String>,
    /// A film's length.
    pub seconds: Option<u32>,
    pub cover_path: Option<String>,
    /// There is a picture to fetch (`watch_catalog_covers`).
    pub cover_waits: bool,
    pub added_at: i64,
    /// Episodes listed, the specials too; `0` for a film.
    pub episodes: u32,
    /// One download holds a whole season.
    pub batch: bool,
    pub offer: Offer,
}

/// What only its own page shows.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WatchDetail {
    pub summary: Option<String>,
    pub seasons: Vec<WatchSeason>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WatchSeason {
    /// `0`: the specials.
    pub number: u32,
    pub has_download: bool,
    /// The episodes the season's one download holds, if the program said so.
    pub batch_span: Option<Span>,
    pub episodes: Vec<WatchEpisode>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WatchEpisode {
    pub number: u32,
    pub name: Option<String>,
    pub seconds: Option<u32>,
    pub has_download: bool,
    /// Unix seconds: when its download came out.
    pub released_at: Option<i64>,
    pub quality: Option<String>,
    pub bytes: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WatchSourceState {
    /// There is a program to ask. Without one the page is empty and says so.
    pub connected: bool,
    /// `None` while it does not run.
    pub step: Option<WatchStep>,
    /// It has been read at least once.
    pub ready: bool,
    pub last_error: Option<String>,
    pub last_error_code: Option<ErrorCode>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WatchStep {
    pub phase: Phase,
    pub read: u64,
    /// Only if the program said so.
    pub total: Option<u64>,
    /// Records stored so far; only if the program counts them.
    pub records: Option<u64>,
}

impl From<Step> for WatchStep {
    fn from(Step { phase, progress }: Step) -> Self {
        Self { phase, read: progress.read, total: progress.total, records: progress.records }
    }
}

/// How a refresh ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WatchRefresh {
    pub failed: bool,
    pub added: u32,
}

impl From<Outcome> for WatchRefresh {
    fn from(outcome: Outcome) -> Self {
        Self { failed: outcome == Outcome::Failed, added: if let Outcome::Updated(added) = outcome { added } else { 0 } }
    }
}
