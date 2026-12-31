//! Types of the catalog module, mirrored in `src/lib/tauri.ts`.

use serde::{Deserialize, Serialize};

use crate::core::error::ErrorCode;

/// Where a source's entries come from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum SourceKind {
    /// A catalog address the user added.
    Json,
    /// The catalog's own source (`tool`). There is always one.
    Fitgirl,
}

/// The catalog's own source, or a catalog address the user added.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CatalogSource {
    pub id: i64,
    pub kind: SourceKind,
    pub url: String,
    pub name: String,
    pub enabled: bool,
    pub item_count: u32,
    /// Some entry has a magnet; `false` = every entry only opens a web page.
    pub has_magnets: bool,
    /// The last refresh's failure (Turkish fallback text)…
    pub last_error: Option<String>,
    /// …and its code, when it has one: the frontend words that instead.
    pub last_error_code: Option<ErrorCode>,
    pub last_fetched_at: Option<i64>,
    pub created_at: i64,
}

/// How a catalog entry relates to the library.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum LibraryMatch {
    None,
    /// A library game has this name.
    Installed,
    /// It does, and this release looks newer than the installed one.
    PossibleUpdate,
}

/// One catalog card. Links stay in Rust: the webview sees whether there is a
/// magnet and the host names of the other links, and asks by id.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CatalogItem {
    pub id: i64,
    pub source_id: i64,
    pub source_name: String,
    pub title: String,
    pub clean_title: String,
    /// Key of the shared cover cache (`core::title::normalize_title` of `clean_title`).
    pub cover_key: String,
    pub version_hint: Option<String>,
    pub file_size: Option<String>,
    pub file_size_bytes: Option<u64>,
    /// Room the installed game takes, at most.
    pub installed_bytes: Option<u64>,
    pub has_magnet: bool,
    /// Host of each `https` link, in order (index = `catalog_open_link`'s `index`).
    pub direct_hosts: Vec<String>,
    pub upload_ts: Option<i64>,
    /// Local cover (asset protocol), never a remote address.
    pub cover_path: Option<String>,
    /// The cover was looked up (found or not); `false` = ask `catalog_resolve_covers`.
    pub cover_checked: bool,
    pub library_match: LibraryMatch,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CatalogSort {
    #[default]
    Newest,
    Title,
    SizeDesc,
    SizeAsc,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct CatalogQuery {
    /// Words every result's title must contain (prefix match); blank = all.
    pub query: String,
    /// Only entries of these sources; `None` = every enabled one, empty = none.
    pub source_ids: Option<Vec<i64>>,
    pub sort: CatalogSort,
    /// 1-based.
    pub page: u32,
    /// Cards per page; 0 = [`DEFAULT_PAGE_SIZE`].
    pub limit: u32,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CatalogPage {
    pub items: Vec<CatalogItem>,
    /// Matching entries across all pages.
    pub total: u32,
    pub page: u32,
    pub limit: u32,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CatalogRefreshReport {
    pub sources: u32,
    /// Sources whose catalog changed and was stored again.
    pub updated: u32,
    /// Sources that answered "not modified".
    pub unchanged: u32,
    pub failed: u32,
    /// Entries that were not listed before.
    pub added: u32,
}

/// Which source a refresh is at (`index` from 1).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CatalogRefreshProgress {
    pub index: u32,
    pub total: u32,
    pub name: String,
}

/// A cover lookup finished: `image_path` is the local file, `None` = no cover.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CoverResolved {
    pub key: String,
    pub image_path: Option<String>,
}

pub const DEFAULT_PAGE_SIZE: u32 = 24;
pub const MAX_PAGE_SIZE: u32 = 96;
/// Titles one `catalog_resolve_covers` call may ask for (one page of cards).
pub const MAX_COVER_TITLES: usize = 24;
