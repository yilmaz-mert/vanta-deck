//! Types shared by the feeds module and mirrored in `src/lib/tauri.ts`.

use serde::{Deserialize, Serialize};

/// A subscribed source.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Feed {
    pub id: i64,
    pub url: String,
    pub title: String,
    pub last_error: Option<String>,
    pub last_fetched_at: Option<i64>,
    pub item_count: u32,
    pub unread_count: u32,
    /// `https://site/?s={query}&feed=rss2`: searches this source's own site.
    pub search_url_template: Option<String>,
}

/// One `Label: value` detail of an item (Genre, Size, Version, Language…).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MetaPair {
    pub key: String,
    pub value: String,
}

/// What an item can hand to the torrent client. The address itself stays in Rust.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum DownloadKind {
    Magnet,
    TorrentFile,
}

/// One news entry as the page shows it. The page link stays in Rust: the
/// webview asks to open an item by id.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FeedItem {
    pub id: i64,
    pub feed_id: i64,
    pub feed_title: String,
    pub title: String,
    pub summary: String,
    pub has_link: bool,
    pub meta: Vec<MetaPair>,
    pub download: Option<DownloadKind>,
    /// Size announced by the source for the download, in bytes.
    pub download_bytes: Option<u64>,
    /// Absolute path of the local copy (asset protocol), never a remote address.
    pub image_path: Option<String>,
    pub published_at: Option<i64>,
    pub read: bool,
    /// Library games and keywords this item mentions.
    pub matches: Vec<String>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Scope {
    #[default]
    All,
    /// Mentions a game of the library.
    Library,
    /// Mentions one of the user's keywords.
    Keywords,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ItemFilter {
    pub scope: Scope,
    pub unread_only: bool,
    pub feed_id: Option<i64>,
    /// Words the item must all contain (title, summary, details, source name).
    pub query: String,
    pub downloadable_only: bool,
    /// Show items the user's hidden-title rules would hide.
    pub show_hidden: bool,
    pub offset: u32,
    pub limit: u32,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ItemPage {
    pub items: Vec<FeedItem>,
    /// Items matching the filter, across all pages.
    pub total: u32,
    /// Items (otherwise matching the filter) the hidden-title rules cover:
    /// left out of `items`, unless `show_hidden` is set.
    pub hidden: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FeedSettings {
    /// Minutes between automatic refreshes; 0 = only when asked.
    pub interval_mins: u32,
    pub keywords: Vec<String>,
    /// Titles that mention any of these are hidden.
    #[serde(default)]
    pub blocked: Vec<String>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RefreshReport {
    pub feeds: u32,
    pub new_items: u32,
    pub failed: u32,
}

/// Refresh intervals offered (minutes).
pub const INTERVALS: [u32; 5] = [0, 15, 30, 60, 360];
pub const MAX_KEYWORDS: usize = 30;
pub const MAX_BLOCKED: usize = 30;
pub const MAX_KEYWORD_CHARS: usize = 60;
