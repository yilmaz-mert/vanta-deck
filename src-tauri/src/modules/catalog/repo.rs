//! SQL of the catalog module (tables of migration 17). Every function takes
//! the connection; `service` runs them on the blocking pool.
//!
//! Reads `games` (title, install folder, added time) read-only for the
//! library match — the same documented exception as `cloud_save`/`storage`.

use rusqlite::{Connection, OptionalExtension, Transaction, params, params_from_iter};

use super::matching::LibraryGame;
use super::model::{CatalogItem, CatalogQuery, CatalogSort, CatalogSource, LibraryMatch, SourceKind};
use super::parse::ParsedEntry;
use super::title_clean;
use crate::core::magnet;
use crate::core::error::{AppError, AppResult, ErrorCode};
use crate::core::title::normalize_title;

/// A `not_found` cover is looked up again after this long.
pub const COVER_RETRY_SECS: i64 = 7 * 24 * 3600;
/// Search words used at most.
const MAX_QUERY_WORDS: usize = 10;
const MAX_WORD_CHARS: usize = 40;

/// A parsed entry with what the table stores next to it.
#[derive(Debug, Clone, PartialEq)]
pub struct Prepared {
    pub entry: ParsedEntry,
    pub item_key: String,
    pub clean_title: String,
    pub cover_key: String,
    pub version_hint: Option<String>,
    /// A picture for a game Steam does not have; `https`. Never leaves Rust.
    pub cover_url: Option<String>,
    /// Room the installed game takes, at most.
    pub installed_bytes: Option<u64>,
}

impl Prepared {
    pub fn new(entry: ParsedEntry, item_key: String, cover_url: Option<String>) -> Self {
        let (clean_title, cover_key, version_hint) = derive(&entry.title, entry.magnet.as_deref());
        Self { entry, item_key, clean_title, cover_key, version_hint, cover_url, installed_bytes: None }
    }
}

/// Cleans every title and gives each entry its stable key.
pub fn prepare(entries: Vec<ParsedEntry>) -> Vec<Prepared> {
    entries
        .into_iter()
        .map(|entry| {
            let key = item_key(&entry.title, entry.upload_date.as_deref());
            Prepared::new(entry, key, None)
        })
        .collect()
}

/// Clean title, cover key and version hint of an entry.
fn derive(title: &str, magnet: Option<&str>) -> (String, String, Option<String>) {
    let cleaned = title_clean::clean(title);
    let mut cover_key = normalize_title(&cleaned.title);
    if cover_key.is_empty() {
        cover_key = normalize_title(title);
    }
    let of_torrent = magnet.and_then(magnet::name_of).and_then(|name| title_clean::clean(&name).version);
    // `ReThink 3.5`: a number of the name, read as a version there.
    let of_torrent = of_torrent.filter(|version| !cleaned.title.split(' ').any(|word| word == version));
    (cleaned.title, cover_key, title_clean::newer_hint(cleaned.version, of_torrent))
}

/// Sources whose entries an older [`title_clean::CLEANER_VERSION`] cleaned.
pub fn sources_to_reclean(c: &Connection) -> AppResult<Vec<i64>> {
    let mut stmt = c.prepare("SELECT id FROM catalog_sources WHERE cleaner_version < ?1 ORDER BY id")?;
    let rows = stmt.query_map([title_clean::CLEANER_VERSION], |r| r.get(0))?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// What cleaning a stored entry again changes of it.
pub struct Recleaned {
    id: i64,
    clean_title: String,
    cover_key: String,
    version_hint: Option<String>,
}

/// A stored entry: id, release title, magnet, and what was derived from them.
/// A version only the tool's own field named comes back with the tool's next run.
pub type StoredTitle = (i64, String, Option<String>, (String, String, Option<String>));

pub fn stored_titles(c: &Connection, source_id: i64) -> AppResult<Vec<StoredTitle>> {
    let mut stmt = c.prepare("SELECT id, title, magnet_uri, clean_title, cover_key, version_hint FROM catalog_items WHERE source_id = ?1")?;
    let rows = stmt.query_map([source_id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, (r.get(3)?, r.get(4)?, r.get(5)?))))?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// Cleans stored entries again (slow: no connection held); the changed ones.
pub fn reclean(stored: Vec<StoredTitle>) -> Vec<Recleaned> {
    stored
        .into_iter()
        .filter_map(|(id, title, magnet, before)| {
            let now = derive(&title, magnet.as_deref());
            let changed = now != before;
            let (clean_title, cover_key, version_hint) = now;
            changed.then_some(Recleaned { id, clean_title, cover_key, version_hint })
        })
        .collect()
}

/// Stores them and marks the source as cleaned, in one transaction.
pub fn store_recleaned(c: &mut Connection, source_id: i64, changed: &[Recleaned]) -> AppResult<()> {
    let tx = c.transaction()?;
    {
        let mut update = tx.prepare("UPDATE catalog_items SET clean_title = ?2, cover_key = ?3, version_hint = ?4 WHERE id = ?1")?;
        for item in changed {
            update.execute(params![item.id, item.clean_title, item.cover_key, item.version_hint])?;
        }
    }
    tx.execute("UPDATE catalog_sources SET cleaner_version = ?2 WHERE id = ?1", params![source_id, title_clean::CLEANER_VERSION])?;
    tx.commit()?;
    Ok(())
}

/// Same title and upload date in one source = the same entry across refreshes.
fn item_key(title: &str, upload_date: Option<&str>) -> String {
    use sha2::{Digest, Sha256};
    let mut hash = Sha256::new();
    hash.update(title.as_bytes());
    hash.update([0x1f]);
    hash.update(upload_date.unwrap_or_default().as_bytes());
    hash.finalize().iter().take(16).map(|b| format!("{b:02x}")).collect()
}

/// What a refresh needs of a source.
#[derive(Debug, Clone)]
pub struct SourceRow {
    pub id: i64,
    pub url: String,
    pub name: String,
    pub etag: Option<String>,
    pub last_modified: Option<String>,
}

const SOURCE_COLUMNS: &str = "id, url, name, enabled, item_count, last_error, last_fetched_at, created_at, last_error_code,
    EXISTS (SELECT 1 FROM catalog_items i WHERE i.source_id = catalog_sources.id AND i.magnet_uri IS NOT NULL), kind";

fn source_of(r: &rusqlite::Row<'_>) -> rusqlite::Result<CatalogSource> {
    Ok(CatalogSource {
        id: r.get(0)?,
        kind: if r.get_ref(10)?.as_str()? == "fitgirl" { SourceKind::Fitgirl } else { SourceKind::Json },
        url: r.get(1)?,
        name: r.get(2)?,
        enabled: r.get(3)?,
        item_count: r.get(4)?,
        has_magnets: r.get(9)?,
        last_error: r.get(5)?,
        // Unreadable JSON (never written so) falls back to the text.
        last_error_code: r.get::<_, Option<String>>(8)?.and_then(|json| serde_json::from_str(&json).ok()),
        last_fetched_at: r.get(6)?,
        created_at: r.get(7)?,
    })
}

pub fn sources(c: &Connection) -> AppResult<Vec<CatalogSource>> {
    let mut stmt = c.prepare(&format!("SELECT {SOURCE_COLUMNS} FROM catalog_sources ORDER BY kind = 'json', created_at, id"))?;
    let rows = stmt.query_map([], source_of)?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

pub fn source(c: &Connection, id: i64) -> AppResult<CatalogSource> {
    c.query_row(&format!("SELECT {SOURCE_COLUMNS} FROM catalog_sources WHERE id = ?1"), [id], source_of)
        .optional()?
        .ok_or_else(|| AppError::NotFound("Katalog kaynağı".into()))
}

pub fn source_exists(c: &Connection, url: &str) -> AppResult<bool> {
    Ok(c.query_row("SELECT 1 FROM catalog_sources WHERE url = ?1", [url], |_| Ok(())).optional()?.is_some())
}

/// JSON sources to refresh: `only` (even when switched off), or every enabled one.
pub fn source_rows(c: &Connection, only: Option<i64>) -> AppResult<Vec<SourceRow>> {
    let mut stmt = c.prepare(
        "SELECT id, url, name, etag, last_modified FROM catalog_sources
         WHERE kind = 'json' AND ((?1 IS NULL AND enabled = 1) OR id = ?1) ORDER BY created_at, id",
    )?;
    let rows = stmt.query_map([only], |r| {
        Ok(SourceRow { id: r.get(0)?, url: r.get(1)?, name: r.get(2)?, etag: r.get(3)?, last_modified: r.get(4)? })
    })?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// A catalog the user adds, switched on or off.
#[derive(Debug, Clone, Copy)]
pub struct NewSource<'a> {
    pub url: &'a str,
    pub name: &'a str,
    pub enabled: bool,
}

/// Adds a source and its first catalog in one transaction.
pub fn insert_source(
    c: &mut Connection,
    NewSource { url, name, enabled }: NewSource<'_>,
    items: &[Prepared],
    etag: Option<&str>,
    modified: Option<&str>,
    now: i64,
) -> AppResult<i64> {
    let tx = c.transaction()?;
    let inserted =
        tx.execute("INSERT INTO catalog_sources (url, name, created_at, enabled) VALUES (?1, ?2, ?3, ?4)", params![url, name, now, enabled]);
    if let Err(rusqlite::Error::SqliteFailure(e, _)) = &inserted
        && e.code == rusqlite::ErrorCode::ConstraintViolation
    {
        return Err(AppError::Conflict("Bu katalog zaten ekli".into()));
    }
    inserted?;
    let id = tx.last_insert_rowid();
    store_items(&tx, id, name, items, etag, modified, now)?;
    tx.commit()?;
    Ok(id)
}

/// Replaces a source's entries in one transaction: entries keep their id
/// (same key), changed ones are updated, the ones gone are deleted (the
/// search index follows through triggers). Returns how many are new.
pub fn replace_items(
    c: &mut Connection,
    id: i64,
    name: &str,
    items: &[Prepared],
    etag: Option<&str>,
    modified: Option<&str>,
    now: i64,
) -> AppResult<u32> {
    let tx = c.transaction()?;
    let added = store_items(&tx, id, name, items, etag, modified, now)?;
    tx.commit()?;
    Ok(added)
}

/// What the tool needs to know before it runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ToolRow {
    pub enabled: bool,
    /// Its last run did.
    pub failed: bool,
    pub first_read_at: Option<i64>,
    pub next_run_at: i64,
    pub switched_off: u32,
}

/// The row of the catalog's own source; added at the first start that knows it.
pub fn ensure_tool_source(c: &Connection, url: &str, name: &str, now: i64) -> AppResult<i64> {
    c.execute("INSERT OR IGNORE INTO catalog_sources (url, name, created_at, kind) VALUES (?1, ?2, ?3, 'fitgirl')", params![url, name, now])?;
    Ok(c.query_row("SELECT id FROM catalog_sources WHERE kind = 'fitgirl'", [], |r| r.get(0))?)
}

pub fn tool_row(c: &Connection) -> AppResult<ToolRow> {
    let sql = "SELECT s.enabled, s.last_error IS NOT NULL, t.first_read_at, t.next_run_at, t.switched_off
         FROM catalog_tool t JOIN catalog_sources s ON s.kind = 'fitgirl'";
    Ok(c.query_row(sql, [], |r| {
        Ok(ToolRow { enabled: r.get(0)?, failed: r.get(1)?, first_read_at: r.get(2)?, next_run_at: r.get(3)?, switched_off: r.get(4)? })
    })?)
}

/// What the tool has read, in one transaction. `cursor` stands where the
/// other sources have their `etag`. The first time, the JSON catalogs that
/// were there before the tool are switched off: it brings the same games
/// sooner. Only once; whatever the user switches afterwards stays. Nothing is
/// stored once the source was switched off. Returns how many entries are new
/// and whether anything has changed.
pub fn store_tool(c: &mut Connection, id: i64, name: &str, items: &[Prepared], cursor: &str, now: i64, next: i64) -> AppResult<(u32, bool)> {
    let tx = c.transaction()?;
    let (known, enabled): (Option<String>, bool) = tx.query_row("SELECT etag, enabled FROM catalog_sources WHERE id = ?1", [id], |r| Ok((r.get(0)?, r.get(1)?)))?;
    if !enabled {
        return Err(AppError::Cancelled);
    }
    let last_id: i64 = tx.query_row("SELECT COALESCE(MAX(id), 0) FROM catalog_items", [], |r| r.get(0))?;
    let added = store_items(&tx, id, name, items, Some(cursor), None, now)?;
    // Steam did not have it when only a JSON catalog listed it; now there is the site's own picture.
    tx.execute(
        "DELETE FROM catalog_covers WHERE status = 'not_found' AND normalized_title IN
             (SELECT cover_key FROM catalog_items WHERE source_id = ?1 AND cover_url IS NOT NULL AND id > ?2)",
        [id, last_id],
    )?;
    if tx.execute("UPDATE catalog_tool SET first_read_at = ?1 WHERE first_read_at IS NULL", [now])? > 0 {
        let off = tx.execute("UPDATE catalog_sources SET enabled = 0 WHERE kind = 'json' AND enabled = 1 AND id < ?1", [id])?;
        tx.execute("UPDATE catalog_tool SET switched_off = ?1", [i64::try_from(off).unwrap_or(0)])?;
    }
    set_next_run(&tx, next)?;
    tx.commit()?;
    Ok((added, added > 0 || known.as_deref() != Some(cursor)))
}

pub fn set_next_run(c: &Connection, at: i64) -> AppResult<()> {
    c.execute("UPDATE catalog_tool SET next_run_at = ?1", [at])?;
    Ok(())
}

/// The user has seen how many catalogs were switched off.
pub fn forget_switched_off(c: &Connection) -> AppResult<()> {
    c.execute("UPDATE catalog_tool SET switched_off = 0", [])?;
    Ok(())
}

/// Returns how many entries were not there before.
fn store_items(
    tx: &Transaction<'_>,
    id: i64,
    name: &str,
    items: &[Prepared],
    etag: Option<&str>,
    modified: Option<&str>,
    now: i64,
) -> AppResult<u32> {
    tx.execute_batch("CREATE TEMP TABLE IF NOT EXISTS catalog_seen (item_key TEXT PRIMARY KEY); DELETE FROM catalog_seen;")?;
    // A new row always gets a higher id than every row there is.
    let last_id: i64 = tx.query_row("SELECT COALESCE(MAX(id), 0) FROM catalog_items", [], |r| r.get(0))?;
    {
        let mut upsert = tx.prepare(
            "INSERT INTO catalog_items (source_id, item_key, title, clean_title, cover_key, version_hint, file_size,
                 file_size_bytes, magnet_uri, direct_uris_json, upload_date, upload_ts, cover_url, installed_bytes)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14)
             ON CONFLICT (source_id, item_key) DO UPDATE SET
                 title = excluded.title, clean_title = excluded.clean_title, cover_key = excluded.cover_key, version_hint = excluded.version_hint,
                 file_size = excluded.file_size, file_size_bytes = excluded.file_size_bytes, magnet_uri = excluded.magnet_uri,
                 direct_uris_json = excluded.direct_uris_json, upload_date = excluded.upload_date,
                 upload_ts = excluded.upload_ts, cover_url = excluded.cover_url, installed_bytes = excluded.installed_bytes
             WHERE title IS NOT excluded.title OR clean_title IS NOT excluded.clean_title OR cover_key IS NOT excluded.cover_key
                 OR version_hint IS NOT excluded.version_hint OR file_size IS NOT excluded.file_size
                 OR file_size_bytes IS NOT excluded.file_size_bytes OR magnet_uri IS NOT excluded.magnet_uri
                 OR direct_uris_json IS NOT excluded.direct_uris_json OR upload_ts IS NOT excluded.upload_ts
                 OR upload_date IS NOT excluded.upload_date OR cover_url IS NOT excluded.cover_url
                 OR installed_bytes IS NOT excluded.installed_bytes",
        )?;
        let mut seen = tx.prepare("INSERT OR IGNORE INTO catalog_seen (item_key) VALUES (?1)")?;
        for item in items {
            let e = &item.entry;
            let links = serde_json::to_string(&e.direct_uris).map_err(|err| AppError::InvalidInput(err.to_string()))?;
            let bytes = e.file_size_bytes.and_then(|b| i64::try_from(b).ok());
            upsert.execute(params![
                id,
                item.item_key,
                e.title,
                item.clean_title,
                item.cover_key,
                item.version_hint,
                e.file_size,
                bytes,
                e.magnet,
                links,
                e.upload_date,
                e.upload_ts,
                item.cover_url,
                item.installed_bytes.and_then(|b| i64::try_from(b).ok())
            ])?;
            seen.execute([&item.item_key])?;
        }
    }
    tx.execute("DELETE FROM catalog_items WHERE source_id = ?1 AND item_key NOT IN (SELECT item_key FROM catalog_seen)", [id])?;
    tx.execute("DELETE FROM catalog_seen", [])?;
    let (count, added): (u32, u32) =
        tx.query_row("SELECT COUNT(*), COUNT(*) FILTER (WHERE id > ?2) FROM catalog_items WHERE source_id = ?1", [id, last_id], |r| {
            Ok((r.get(0)?, r.get(1)?))
        })?;
    tx.execute(
        "UPDATE catalog_sources SET name = ?2, item_count = ?3, etag = ?4, last_modified = ?5, last_fetched_at = ?6, last_error = NULL,
             last_error_code = NULL, cleaner_version = ?7
         WHERE id = ?1",
        params![id, name, count, etag, modified, now, title_clean::CLEANER_VERSION],
    )?;
    Ok(added)
}

/// The source answered "not modified".
pub fn set_not_modified(c: &Connection, id: i64, etag: Option<&str>, modified: Option<&str>, now: i64) -> AppResult<()> {
    c.execute(
        "UPDATE catalog_sources SET etag = ?2, last_modified = ?3, last_fetched_at = ?4, last_error = NULL, last_error_code = NULL
         WHERE id = ?1",
        params![id, etag, modified, now],
    )?;
    Ok(())
}

/// Records a failed refresh: the Turkish text and, when it has one, the code.
pub fn set_error(c: &Connection, id: i64, message: &str, code: Option<&ErrorCode>, now: i64) -> AppResult<()> {
    let code = code.map(serde_json::to_string).transpose().map_err(|e| AppError::InvalidInput(e.to_string()))?;
    c.execute(
        "UPDATE catalog_sources SET last_error = ?2, last_error_code = ?3, last_fetched_at = ?4 WHERE id = ?1",
        params![id, message, code, now],
    )?;
    Ok(())
}

pub fn set_enabled(c: &Connection, id: i64, enabled: bool) -> AppResult<()> {
    if c.execute("UPDATE catalog_sources SET enabled = ?2 WHERE id = ?1", params![id, enabled])? == 0 {
        return Err(AppError::NotFound("Katalog kaynağı".into()));
    }
    Ok(())
}

/// Deletes a JSON source; its entries (and their index rows) go with it. The
/// catalog's own source can only be switched off.
pub fn delete_source(c: &Connection, id: i64) -> AppResult<()> {
    if c.execute("DELETE FROM catalog_sources WHERE id = ?1 AND kind = 'json'", [id])? == 0 {
        return Err(AppError::NotFound("Katalog kaynağı".into()));
    }
    Ok(())
}

/// The FTS5 expression for what the user typed: every word as a quoted
/// prefix (`"silk"*`), all required. Quoting keeps FTS operators and
/// punctuation from being read as syntax. `None` = no words.
pub fn fts_query(text: &str) -> Option<String> {
    let words: Vec<String> = text
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .take(MAX_QUERY_WORDS)
        .map(|w| format!("\"{}\"*", w.chars().take(MAX_WORD_CHARS).collect::<String>().to_lowercase()))
        .collect();
    (!words.is_empty()).then(|| words.join(" "))
}

const PAGE_FROM: &str = "FROM catalog_items i JOIN catalog_sources s ON s.id = i.source_id";
const PAGE_FILTER: &str = "WHERE s.enabled = 1
           AND (?1 IS NULL OR i.source_id IN (SELECT value FROM json_each(?1)))
           AND (?2 IS NULL OR i.id IN (SELECT rowid FROM catalog_items_fts WHERE catalog_items_fts MATCH ?2))";

/// The entries of one page: source ids (JSON list), FTS expression, limit, offset.
fn page_sql(sort: CatalogSort) -> String {
    let order = match sort {
        // Unknown dates come last by themselves (SQLite sorts NULL lowest).
        // Saying so (`upload_ts IS NULL, …`) would keep the index on the date
        // from being used: 90 ms instead of 0.1 ms with 100 000 entries.
        CatalogSort::Newest => "i.upload_ts DESC, i.id DESC",
        CatalogSort::Title => "i.clean_title COLLATE NOCASE, i.title COLLATE NOCASE, i.id",
        CatalogSort::SizeDesc => "i.file_size_bytes IS NULL, i.file_size_bytes DESC, i.id DESC",
        CatalogSort::SizeAsc => "i.file_size_bytes IS NULL, i.file_size_bytes ASC, i.id DESC",
    };
    format!(
        "SELECT i.id, i.source_id, s.name, i.title, i.clean_title, i.cover_key, i.version_hint, i.file_size, i.file_size_bytes,
                i.magnet_uri IS NOT NULL, i.direct_uris_json, i.upload_ts, cv.image_path, cv.status, cv.checked_at,
                i.installed_bytes
         {PAGE_FROM}
         LEFT JOIN catalog_covers cv ON cv.normalized_title = i.cover_key
         {PAGE_FILTER}
         ORDER BY {order} LIMIT ?3 OFFSET ?4"
    )
}

/// One page of entries of enabled sources, with the cover each has cached.
pub fn query(c: &Connection, q: &CatalogQuery, fts: Option<&str>, offset: u32, limit: u32, now: i64) -> AppResult<(Vec<CatalogItem>, u32)> {
    let sources = q.source_ids.as_ref().map(serde_json::to_string).transpose().map_err(|e| AppError::InvalidInput(e.to_string()))?;
    let count = format!("SELECT COUNT(*) {PAGE_FROM} {PAGE_FILTER}");
    let total: u32 = c.query_row(&count, params![sources, fts], |r| r.get(0))?;
    let mut stmt = c.prepare(&page_sql(q.sort))?;
    let rows = stmt.query_map(params![sources, fts, limit, offset], |r| {
        let links: String = r.get(10)?;
        let image: Option<String> = r.get(12)?;
        let status: Option<String> = r.get(13)?;
        let checked_at: Option<i64> = r.get(14)?;
        let (cover_path, cover_checked) = cover_state(status.as_deref(), image, checked_at, now);
        Ok(CatalogItem {
            id: r.get(0)?,
            source_id: r.get(1)?,
            source_name: r.get(2)?,
            title: r.get(3)?,
            clean_title: r.get(4)?,
            cover_key: r.get(5)?,
            version_hint: r.get(6)?,
            file_size: r.get(7)?,
            file_size_bytes: r.get::<_, Option<i64>>(8)?.and_then(|b| u64::try_from(b).ok()),
            installed_bytes: r.get::<_, Option<i64>>(15)?.and_then(|b| u64::try_from(b).ok()),
            has_magnet: r.get(9)?,
            direct_hosts: hosts(&links),
            upload_ts: r.get(11)?,
            cover_path,
            cover_checked,
            library_match: LibraryMatch::None,
        })
    })?;
    Ok((rows.collect::<rusqlite::Result<_>>()?, total))
}

/// What a card shows of its cover: a found file that still exists, or
/// "looked up, none" until a `not_found` expires.
fn cover_state(status: Option<&str>, image: Option<String>, checked_at: Option<i64>, now: i64) -> (Option<String>, bool) {
    match status {
        Some("found") => match image.filter(|p| std::path::Path::new(p).is_file()) {
            Some(path) => (Some(path), true),
            None => (None, false),
        },
        Some("not_found") => (None, checked_at.is_some_and(|t| now - t < COVER_RETRY_SECS)),
        _ => (None, false),
    }
}

fn hosts(links_json: &str) -> Vec<String> {
    let links: Vec<String> = serde_json::from_str(links_json).unwrap_or_default();
    links
        .iter()
        .filter_map(|l| reqwest::Url::parse(l).ok().and_then(|u| u.host_str().map(|h| h.trim_start_matches("www.").to_owned())))
        .collect()
}

/// Library games (read-only; see the module comment).
pub fn library(c: &Connection) -> AppResult<Vec<LibraryGame>> {
    let mut stmt = c.prepare("SELECT title, install_dir, added_at FROM games WHERE gone_at IS NULL")?;
    let rows = stmt.query_map([], |r| {
        let (title, dir, added): (String, String, i64) = (r.get(0)?, r.get(1)?, r.get(2)?);
        Ok(LibraryGame::new(&title, &dir, added))
    })?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// The entry's title and stored magnet.
pub fn download_source(c: &Connection, id: i64) -> AppResult<(String, Option<String>)> {
    c.query_row("SELECT title, magnet_uri FROM catalog_items WHERE id = ?1", [id], |r| Ok((r.get(0)?, r.get(1)?)))
        .optional()?
        .ok_or_else(|| AppError::NotFound("Katalog kaydı".into()))
}

/// The entry's `index`-th `https` link.
pub fn direct_link(c: &Connection, id: i64, index: usize) -> AppResult<String> {
    let links: String = c
        .query_row("SELECT direct_uris_json FROM catalog_items WHERE id = ?1", [id], |r| r.get(0))
        .optional()?
        .ok_or_else(|| AppError::NotFound("Katalog kaydı".into()))?;
    let links: Vec<String> = serde_json::from_str(&links).unwrap_or_default();
    links.into_iter().nth(index).ok_or_else(|| AppError::NotFound("Bağlantı".into()))
}

/// A cover to look for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CoverTarget {
    pub key: String,
    pub title: String,
}

/// Of `keys`, those some catalog entry has, with one of its clean titles.
pub fn cover_targets(c: &Connection, keys: &[String]) -> AppResult<Vec<CoverTarget>> {
    if keys.is_empty() {
        return Ok(Vec::new());
    }
    let marks = vec!["?"; keys.len()].join(", ");
    let mut stmt = c.prepare(&format!(
        "SELECT cover_key, MIN(clean_title) FROM catalog_items WHERE cover_key IN ({marks}) GROUP BY cover_key"
    ))?;
    let rows = stmt.query_map(params_from_iter(keys), |r| Ok(CoverTarget { key: r.get(0)?, title: r.get(1)? }))?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// The site's own picture for `key`, if some entry has one.
pub fn site_cover(c: &Connection, key: &str) -> AppResult<Option<String>> {
    Ok(c.query_row("SELECT MAX(cover_url) FROM catalog_items WHERE cover_key = ?1", [key], |r| r.get(0))?)
}

/// The cached cover of `key`: `Some(Some(path))` found, `Some(None)` looked
/// up recently without luck, `None` = ask the network.
pub fn cached_cover(c: &Connection, key: &str, now: i64) -> AppResult<Option<Option<String>>> {
    let row: Option<(String, Option<String>, i64)> = c
        .query_row("SELECT status, image_path, checked_at FROM catalog_covers WHERE normalized_title = ?1", [key], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?))
        })
        .optional()?;
    Ok(row.and_then(|(status, image, checked_at)| match cover_state(Some(&status), image, Some(checked_at), now) {
        (Some(path), _) => Some(Some(path)),
        (None, true) => Some(None),
        (None, false) => None,
    }))
}

pub fn set_cover(c: &Connection, key: &str, app_id: Option<u32>, image_path: Option<&str>, now: i64) -> AppResult<()> {
    let status = if image_path.is_some() { "found" } else { "not_found" };
    c.execute(
        "INSERT INTO catalog_covers (normalized_title, steam_app_id, image_path, status, checked_at) VALUES (?1, ?2, ?3, ?4, ?5)
         ON CONFLICT (normalized_title) DO UPDATE SET steam_app_id = excluded.steam_app_id, image_path = excluded.image_path,
             status = excluded.status, checked_at = excluded.checked_at",
        params![key, app_id, image_path, status, now],
    )?;
    Ok(())
}

/// Puts the library status on each card.
pub fn mark_library(items: &mut [CatalogItem], games: &[LibraryGame]) {
    for item in items {
        item.library_match = super::matching::library_match(&super::matching::keys(&item.clean_title, &item.cover_key), item.upload_ts, item.version_hint.as_deref(), games);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::db::Db;

    const HASH: &str = "0123456789abcdef0123456789abcdef01234567";

    fn entry(title: &str, date: &str, ts: i64, bytes: Option<u64>, magnet: bool) -> ParsedEntry {
        ParsedEntry {
            title: title.into(),
            file_size: bytes.map(|b| format!("{b} B")),
            file_size_bytes: bytes,
            magnet: magnet.then(|| format!("magnet:?xt=urn:btih:{HASH}")),
            direct_uris: if magnet { vec![] } else { vec!["https://www.files.example.com/a".into()] },
            upload_date: Some(date.into()),
            upload_ts: Some(ts),
        }
    }

    fn catalog() -> Vec<ParsedEntry> {
        vec![
            entry("Hollow Knight: Silksong (v1.0.28324, MULTi10) [FitGirl Repack]", "2025-09-05", 300, Some(5_000), true),
            entry("Hades II [Build 18235563] (Early Access)", "2025-05-01", 200, Some(9_000), false),
            entry("Pokémon Legends Z-A (v1.0.1)", "2025-10-16", 400, None, true),
            entry("Elden Ring: Deluxe Edition (v1.10 + DLC) [DODI Repack]", "2024-01-01", 100, Some(70_000), true),
        ]
    }

    fn page(c: &Connection, q: CatalogQuery) -> AppResult<(Vec<String>, u32)> {
        let fts = fts_query(&q.query);
        let (items, total) = query(c, &q, fts.as_deref(), 0, 24, 0)?;
        Ok((items.into_iter().map(|i| i.clean_title).collect(), total))
    }

    fn with_source(c: &mut Connection) -> AppResult<i64> {
        insert_source(c, NewSource { url: "https://a.test/c.json", name: "A", enabled: true }, &prepare(catalog()), Some("e1"), None, 10)
    }

    #[test]
    fn a_source_is_stored_with_its_entries_and_searched_by_prefix() -> AppResult<()> {
        let db = Db::open_in_memory()?;
        db.run_blocking(|c| {
            let id = with_source(c)?;
            let source = source(c, id)?;
            assert_eq!((source.item_count, source.enabled, source.last_fetched_at), (4, true, Some(10)));
            assert!(matches!(insert_source(c, NewSource { url: "https://a.test/c.json", name: "A", enabled: true }, &[], None, None, 11), Err(AppError::Conflict(_))));

            let (newest, total) = page(c, CatalogQuery::default())?;
            assert_eq!(total, 4);
            assert_eq!(newest, ["Pokémon Legends Z-A", "Hollow Knight: Silksong", "Hades II", "Elden Ring"]);
            assert_eq!(page(c, CatalogQuery { query: "silk".into(), ..Default::default() })?.0, ["Hollow Knight: Silksong"]);
            assert_eq!(page(c, CatalogQuery { query: "pokemon".into(), ..Default::default() })?.0, ["Pokémon Legends Z-A"], "accents fold");
            assert_eq!(page(c, CatalogQuery { query: "fitgirl".into(), ..Default::default() })?.0.len(), 1, "full titles are searched too");
            assert_eq!(page(c, CatalogQuery { query: "\"elden\" OR NEAR(".into(), ..Default::default() })?.0, Vec::<String>::new(), "operators are words, not syntax");
            Ok(())
        })
    }

    #[test]
    fn filters_sorting_and_paging() -> AppResult<()> {
        let db = Db::open_in_memory()?;
        db.run_blocking(|c| {
            let id = with_source(c)?;
            let other = insert_source(c, NewSource { url: "https://b.test/c.json", name: "B", enabled: true }, &prepare(vec![entry("Stardew Valley", "x", 1, None, false)]), None, None, 10)?;
            let of = |ids: &[i64]| CatalogQuery { source_ids: Some(ids.to_vec()), ..Default::default() };
            assert_eq!((page(c, of(&[other]))?.1, page(c, of(&[id, other]))?.1, page(c, of(&[]))?.1), (1, 5, 0), "several sources, or none at all");
            assert_eq!((source(c, id)?.has_magnets, source(c, other)?.has_magnets), (true, false));
            delete_source(c, other)?;
            let by_size = page(c, CatalogQuery { sort: CatalogSort::SizeDesc, ..Default::default() })?.0;
            assert_eq!(by_size, ["Elden Ring", "Hades II", "Hollow Knight: Silksong", "Pokémon Legends Z-A"], "unknown size last");
            let small = page(c, CatalogQuery { sort: CatalogSort::SizeAsc, ..Default::default() })?.0;
            assert_eq!(small.first().map(String::as_str), Some("Hollow Knight: Silksong"));
            let by_name = page(c, CatalogQuery { sort: CatalogSort::Title, ..Default::default() })?.0;
            assert_eq!(by_name, ["Elden Ring", "Hades II", "Hollow Knight: Silksong", "Pokémon Legends Z-A"]);

            let (second, total) = query(c, &CatalogQuery::default(), None, 2, 2, 0)?;
            assert_eq!((second.len(), total), (2, 4));
            assert_eq!(second[0].clean_title, "Hades II");
            assert_eq!(second[0].direct_hosts, ["files.example.com"], "hosts only, links stay in Rust");

            set_enabled(c, id, false)?;
            assert_eq!(page(c, CatalogQuery::default())?.1, 0, "a switched-off source is not listed");
            assert_eq!(page(c, CatalogQuery { source_ids: Some(vec![id + 1]), ..Default::default() })?.1, 0);
            Ok(())
        })
    }

    #[test]
    fn the_newest_page_reads_the_date_index_and_puts_unknown_dates_last() -> AppResult<()> {
        let db = Db::open_in_memory()?;
        db.run_blocking(|c| {
            let mut entries = catalog();
            for (title, at) in [("Undated A", 1), ("Undated B", 2)] {
                let mut undated = entry(title, "", 0, Some(at), true);
                (undated.upload_date, undated.upload_ts) = (None, None);
                // First in the file: the order must come from the date.
                entries.insert(0, undated);
            }
            insert_source(c, NewSource { url: "https://a.test/c.json", name: "A", enabled: true }, &prepare(entries), None, None, 10)?;
            let newest = page(c, CatalogQuery::default())?.0;
            assert_eq!(newest[..4], ["Pokémon Legends Z-A", "Hollow Knight: Silksong", "Hades II", "Elden Ring"]);
            assert!(newest[4].starts_with("Undated") && newest[5].starts_with("Undated"), "{newest:?}");

            let sql = format!("EXPLAIN QUERY PLAN {}", page_sql(CatalogSort::Newest));
            let mut stmt = c.prepare(&sql)?;
            let plan = stmt.query_map(params![None::<&str>, None::<&str>, 24, 0], |r| r.get::<_, String>(3))?.collect::<rusqlite::Result<Vec<_>>>()?;
            assert!(plan.iter().any(|step| step.contains("idx_catalog_items_newest")), "{plan:#?}");
            assert!(!plan.iter().any(|step| step.ends_with("TEMP B-TREE FOR ORDER BY")), "nothing is sorted from scratch: {plan:#?}");
            Ok(())
        })
    }

    #[test]
    fn refreshing_keeps_ids_updates_changes_and_drops_what_left() -> AppResult<()> {
        let db = Db::open_in_memory()?;
        db.run_blocking(|c| {
            let id = with_source(c)?;
            let (before, _) = query(c, &CatalogQuery::default(), None, 0, 24, 0)?;
            let silksong_id = before.iter().find(|i| i.clean_title.starts_with("Hollow")).map(|i| i.id);

            let mut next = catalog();
            next.remove(3); // Elden Ring left the catalog
            next[0].file_size_bytes = Some(6_000); // Silksong changed size
            next.push(entry("Stardew Valley v1.6.8 [GOG]", "2025-11-01", 500, Some(1), true));
            assert_eq!(replace_items(c, id, "A2", &prepare(next), Some("e2"), None, 20)?, 1, "one entry is new");

            let (after, total) = query(c, &CatalogQuery::default(), None, 0, 24, 0)?;
            assert_eq!(total, 4);
            let silksong = after.iter().find(|i| i.clean_title.starts_with("Hollow"));
            assert_eq!(silksong.map(|i| i.id), silksong_id, "same entry, same id");
            assert_eq!(silksong.and_then(|i| i.file_size_bytes), Some(6_000));
            assert!(after.iter().all(|i| i.clean_title != "Elden Ring"));
            assert_eq!(page(c, CatalogQuery { query: "elden".into(), ..Default::default() })?.1, 0, "the index forgot it too");
            assert_eq!(page(c, CatalogQuery { query: "stardew".into(), ..Default::default() })?.1, 1);
            assert_eq!(source(c, id)?.name, "A2");
            Ok(())
        })
    }

    #[test]
    fn a_failed_refresh_keeps_its_code_until_the_next_success() -> AppResult<()> {
        let db = Db::open_in_memory()?;
        db.run_blocking(|c| {
            let id = with_source(c)?;
            let coded = ErrorCode::with("net.status", "status", 403);
            set_error(c, id, "Sunucu 403 yanıtı verdi", Some(&coded), 20)?;
            let failed = source(c, id)?;
            assert_eq!((failed.last_error.as_deref(), failed.last_error_code), (Some("Sunucu 403 yanıtı verdi"), Some(coded)));
            set_error(c, id, "Katalog okunamadı", None, 21)?;
            assert_eq!(source(c, id)?.last_error_code, None, "an uncoded error clears the old code");
            set_error(c, id, "x", Some(&ErrorCode::new("net.connect")), 22)?;
            set_not_modified(c, id, None, None, 23)?;
            let ok = source(c, id)?;
            assert_eq!((ok.last_error, ok.last_error_code), (None, None));
            Ok(())
        })
    }

    #[test]
    fn removing_a_source_cascades_to_entries_and_index() -> AppResult<()> {
        let db = Db::open_in_memory()?;
        db.run_blocking(|c| {
            let id = with_source(c)?;
            insert_source(c, NewSource { url: "https://b.test/c.json", name: "B", enabled: true }, &prepare(vec![entry("Hades II", "x", 1, None, true)]), None, None, 10)?;
            delete_source(c, id)?;
            let left: i64 = c.query_row("SELECT COUNT(*) FROM catalog_items", [], |r| r.get(0))?;
            let indexed: i64 = c.query_row("SELECT COUNT(*) FROM catalog_items_fts WHERE catalog_items_fts MATCH '\"silksong\"'", [], |r| r.get(0))?;
            assert_eq!((left, indexed), (1, 0));
            assert!(matches!(delete_source(c, id), Err(AppError::NotFound(_))));
            Ok(())
        })
    }

    #[test]
    fn library_match_marks_installed_and_possible_updates() -> AppResult<()> {
        let db = Db::open_in_memory()?;
        db.run_blocking(|c| {
            with_source(c)?;
            c.execute_batch(
                "INSERT INTO games (id, title, exe_path, install_dir, added_at, updated_at) VALUES
                    ('s', 'Hollow Knight Silksong', 'C:\\S\\s.exe', 'D:\\Games\\Hollow Knight Silksong v1.0.20000', 1000, 0),
                    ('e', 'ELDEN RING', 'C:\\E\\e.exe', 'D:\\Games\\ELDEN RING', 1000, 0);",
            )?;
            let (mut items, _) = query(c, &CatalogQuery::default(), None, 0, 24, 0)?;
            mark_library(&mut items, &library(c)?);
            let status = |name: &str| items.iter().find(|i| i.clean_title.starts_with(name)).map(|i| i.library_match);
            assert_eq!(status("Hollow"), Some(LibraryMatch::PossibleUpdate), "newer version than the folder");
            assert_eq!(status("Elden"), Some(LibraryMatch::Installed), "uploaded before the game was added");
            assert_eq!(status("Hades"), Some(LibraryMatch::None));
            Ok(())
        })
    }

    #[test]
    fn covers_are_cached_by_title_and_not_found_expires() -> AppResult<()> {
        let db = Db::open_in_memory()?;
        db.run_blocking(|c| {
            with_source(c)?;
            let targets = cover_targets(c, &["hades 2".into(), "not in any catalog".into()])?;
            assert_eq!(targets, [CoverTarget { key: "hades 2".into(), title: "Hades II".into() }]);
            assert_eq!(site_cover(c, "hades 2")?, None);
            assert_eq!(cached_cover(c, "hades 2", 0)?, None, "never looked up");
            set_cover(c, "hades 2", None, None, 100)?;
            assert_eq!(cached_cover(c, "hades 2", 100 + COVER_RETRY_SECS - 1)?, Some(None), "recently not found");
            assert_eq!(cached_cover(c, "hades 2", 100 + COVER_RETRY_SECS)?, None, "retried after a week");
            set_cover(c, "hades 2", Some(1145350), Some("C:\\definitely\\missing.jpg"), 200)?;
            assert_eq!(cached_cover(c, "hades 2", 200)?, None, "a found cover whose file is gone is looked up again");
            let (items, _) = query(c, &CatalogQuery { query: "hades".into(), ..Default::default() }, fts_query("hades").as_deref(), 0, 24, 200)?;
            assert_eq!(items.first().map(|i| (i.cover_path.clone(), i.cover_checked)), Some((None, false)));
            Ok(())
        })
    }

    #[test]
    fn the_first_reading_of_the_tool_switches_the_older_catalogs_off_once() -> AppResult<()> {
        let db = Db::open_in_memory()?;
        db.run_blocking(|c| {
            let old = with_source(c)?;
            let off = insert_source(c, NewSource { url: "https://b.test/c.json", name: "B", enabled: false }, &[], None, None, 10)?;
            let tool = ensure_tool_source(c, "tool:", "T", 20)?;
            assert_eq!(ensure_tool_source(c, "tool:", "T", 30)?, tool);
            let since = insert_source(c, NewSource { url: "https://c.test/c.json", name: "C", enabled: true }, &[], None, None, 30)?;
            let game = |title: &str| [Prepared::new(entry(title, "x", 1, None, true), "post:1".into(), Some("https://p.test/a.jpg".into()))];
            assert_eq!(source_rows(c, None)?.len(), 2, "the tool is no address to fetch");

            set_cover(c, "hades 2", None, None, 39)?;
            set_cover(c, "stardew valley", None, None, 39)?;
            set_enabled(c, tool, false)?;
            assert!(matches!(store_tool(c, tool, "T", &game("Hades II v1"), "c1", 40, 99), Err(AppError::Cancelled)), "switched off meanwhile");
            assert_eq!((source(c, old)?.enabled, tool_row(c)?.first_read_at), (true, None), "and nothing was touched");
            set_enabled(c, tool, true)?;
            assert_eq!(store_tool(c, tool, "T", &game("Hades II v1"), "c1", 40, 99)?, (1, true));
            assert_eq!(cached_cover(c, "hades 2", 41)?, None, "looked up once more, with the site's picture");
            assert_eq!(cached_cover(c, "stardew valley", 41)?, Some(None));
            let on = |c: &Connection| -> AppResult<Vec<i64>> { Ok(sources(c)?.into_iter().filter(|s| s.enabled).map(|s| s.id).collect()) };
            assert_eq!(on(c)?, [tool, since], "the user's own choice since then stays; the tool stands first");
            let row = tool_row(c)?;
            assert_eq!(row, ToolRow { enabled: true, failed: false, first_read_at: Some(40), next_run_at: 99, switched_off: 1 });

            set_enabled(c, old, true)?;
            forget_switched_off(c)?;
            assert_eq!(store_tool(c, tool, "T", &game("Hades II v1"), "c1", 50, 99)?, (0, false));
            assert_eq!(store_tool(c, tool, "T", &game("Hades III v2"), "c2", 50, 99)?, (0, true));
            assert_eq!((on(c)?, tool_row(c)?.switched_off, tool_row(c)?.first_read_at), (vec![tool, old, since], 0, Some(40)));
            let (found, _) = page(c, CatalogQuery { query: "III".into(), ..Default::default() })?;
            assert_eq!(found, ["Hades III"], "renamed, and found by its new name");
            assert_eq!(site_cover(c, "hades 3")?.as_deref(), Some("https://p.test/a.jpg"));

            // A size told later is a change of its own, and so is one taken back.
            let room = |c: &Connection| -> AppResult<Option<u64>> {
                Ok(query(c, &CatalogQuery::default(), Some("\"III\"*"), 0, 10, 0)?.0.first().and_then(|item| item.installed_bytes))
            };
            for told in [Some(5 << 30), None] {
                let mut sized = game("Hades III v2");
                sized[0].installed_bytes = told;
                store_tool(c, tool, "T", &sized, "c3", 60, 99)?;
                assert_eq!(room(c)?, told);
            }

            assert!(delete_source(c, tool).is_err());
            delete_source(c, off)?;
            Ok(())
        })
    }

    #[test]
    fn typed_text_becomes_a_safe_prefix_query() {
        assert_eq!(fts_query("  Silk  song "), Some("\"silk\"* \"song\"*".into()));
        assert_eq!(fts_query("Baldur's Gate 3"), Some("\"baldur\"* \"s\"* \"gate\"* \"3\"*".into()));
        assert_eq!(fts_query("\"x\" OR y*"), Some("\"x\"* \"or\"* \"y\"*".into()));
        assert_eq!(fts_query("—  ** "), None);
    }
}
