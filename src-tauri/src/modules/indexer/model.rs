//! Values crossing the IPC boundary (mirrored in `src/lib/tauri.ts`).
//! No address, magnet or key ever leaves Rust: a result is only an id.

use serde::{Deserialize, Serialize};

pub const MAX_CATEGORIES: usize = 20;
pub const MAX_QUERY_CHARS: usize = 200;

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct IndexerSettings {
    /// The Torznab address (`…/api`); `None` = not configured.
    pub base_url: Option<String>,
    /// Categories searched when the user picks none.
    pub categories: Vec<u32>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct IndexerCategory {
    pub id: u32,
    pub name: String,
}

/// What `indexer_test` learned from `t=caps`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct IndexerCaps {
    pub server: Option<String>,
    pub categories: Vec<IndexerCategory>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum ResultKind {
    Magnet,
    TorrentFile,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct IndexerResult {
    pub id: u64,
    pub title: String,
    pub size: Option<u64>,
    pub seeders: Option<u32>,
    pub peers: Option<u32>,
    pub published_at: Option<i64>,
    pub category: Option<u32>,
    pub indexer: Option<String>,
    pub kind: ResultKind,
    /// The title matches a "hidden titles" rule of the news page.
    pub hidden: bool,
}
