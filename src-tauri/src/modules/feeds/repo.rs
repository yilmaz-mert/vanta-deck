//! SQL of the feeds module. Plain functions over a connection.
//!
//! Reads the `games` table (titles only, read-only) so items can be matched
//! to the library — the same narrow exception `cloud_save` has.

use rusqlite::{Connection, ErrorCode, OptionalExtension, params};

use super::model::{DownloadKind, Feed, FeedItem, FeedSettings, MetaPair};
use super::parse::ParsedItem;
use crate::core::error::{AppError, AppResult};

/// Items kept per source; older ones are dropped on every refresh.
pub const KEEP_ITEMS: u32 = 200;

/// What a refresh needs to know about a source.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FeedRow {
    pub id: i64,
    pub url: String,
    pub etag: Option<String>,
    pub last_modified: Option<String>,
}

pub fn feeds(c: &Connection) -> AppResult<Vec<Feed>> {
    let mut stmt = c.prepare(
        "SELECT f.id, f.url, f.title, f.last_error, f.last_fetched_at,
                (SELECT count(*) FROM feed_items i WHERE i.feed_id = f.id),
                (SELECT count(*) FROM feed_items i WHERE i.feed_id = f.id AND i.read_at IS NULL),
                f.search_url_template
         FROM feeds f ORDER BY f.title COLLATE NOCASE, f.id",
    )?;
    let rows = stmt.query_map([], |r| {
        Ok(Feed {
            id: r.get(0)?,
            url: r.get(1)?,
            title: r.get(2)?,
            last_error: r.get(3)?,
            last_fetched_at: r.get(4)?,
            item_count: r.get(5)?,
            unread_count: r.get(6)?,
            search_url_template: r.get(7)?,
        })
    })?;
    Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
}

pub fn feed_rows(c: &Connection) -> AppResult<Vec<FeedRow>> {
    let mut stmt = c.prepare("SELECT id, url, etag, last_modified FROM feeds ORDER BY id")?;
    let rows = stmt.query_map([], |r| {
        Ok(FeedRow { id: r.get(0)?, url: r.get(1)?, etag: r.get(2)?, last_modified: r.get(3)? })
    })?;
    Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
}

pub fn insert_feed(c: &Connection, url: &str, title: &str, search_template: Option<&str>, now: i64) -> AppResult<i64> {
    let inserted = c.execute(
        "INSERT INTO feeds (url, title, search_url_template, added_at) VALUES (?1, ?2, ?3, ?4)",
        params![url, title, search_template, now],
    );
    match inserted {
        Ok(_) => Ok(c.last_insert_rowid()),
        Err(rusqlite::Error::SqliteFailure(e, _)) if e.code == ErrorCode::ConstraintViolation => {
            Err(AppError::Conflict("Bu kaynak zaten ekli".into()))
        }
        Err(e) => Err(e.into()),
    }
}

/// Removes a source and its items; returns the picture files they had.
/// `(id, title, url, search template)` of the sources that can be searched
/// (all of them, or just `feed_id`).
pub fn searchable(c: &Connection, feed_id: Option<i64>) -> AppResult<Vec<(i64, String, String, String)>> {
    let mut stmt = c.prepare(
        "SELECT id, title, url, search_url_template FROM feeds
         WHERE search_url_template IS NOT NULL AND (?1 IS NULL OR id = ?1) ORDER BY id",
    )?;
    let rows = stmt.query_map([feed_id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?;
    Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
}

pub fn feed_url(c: &Connection, id: i64) -> AppResult<String> {
    c.query_row("SELECT url FROM feeds WHERE id = ?1", [id], |r| r.get(0))
        .optional()?
        .ok_or_else(|| AppError::NotFound("Haber kaynağı".into()))
}

pub fn set_search_template(c: &Connection, id: i64, template: Option<&str>) -> AppResult<()> {
    c.execute("UPDATE feeds SET search_url_template = ?2 WHERE id = ?1", params![id, template])?;
    Ok(())
}

pub fn delete_feed(c: &Connection, id: i64) -> AppResult<Vec<String>> {
    let paths = image_paths(c, "feed_id = ?1", params![id])?;
    c.execute("DELETE FROM feeds WHERE id = ?1", [id])?;
    Ok(paths)
}

fn image_paths(c: &Connection, condition: &str, args: impl rusqlite::Params) -> AppResult<Vec<String>> {
    let mut stmt = c.prepare(&format!("SELECT image_path FROM feed_items WHERE image_path IS NOT NULL AND {condition}"))?;
    let rows = stmt.query_map(args, |r| r.get::<_, String>(0))?;
    Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
}

/// A good answer: remember the validators, clear the error.
pub fn set_fetched(c: &Connection, id: i64, title: Option<&str>, etag: Option<&str>, last_modified: Option<&str>, now: i64) -> AppResult<()> {
    c.execute(
        "UPDATE feeds SET title = coalesce(?2, title), etag = ?3, last_modified = ?4, last_error = NULL, last_fetched_at = ?5 WHERE id = ?1",
        params![id, title.filter(|t| !t.is_empty()), etag, last_modified, now],
    )?;
    Ok(())
}

pub fn set_error(c: &Connection, id: i64, message: &str, now: i64) -> AppResult<()> {
    c.execute("UPDATE feeds SET last_error = ?2, last_fetched_at = ?3 WHERE id = ?1", params![id, message, now])?;
    Ok(())
}

/// Stores `items` (an item seen again keeps its read mark and picture) and
/// returns how many were new.
pub fn upsert_items(c: &mut Connection, feed_id: i64, items: &[ParsedItem], now: i64) -> AppResult<u32> {
    let tx = c.transaction()?;
    let before: u32 = tx.query_row("SELECT count(*) FROM feed_items WHERE feed_id = ?1", [feed_id], |r| r.get(0))?;
    {
        let mut stmt = tx.prepare_cached(
            "INSERT INTO feed_items (feed_id, guid, title, summary, url, image_url, published_at, fetched_at,
                                    meta_json, magnet, enclosure_url, enclosure_bytes)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)
             ON CONFLICT(feed_id, guid) DO UPDATE SET
                title = excluded.title, summary = excluded.summary, url = excluded.url,
                meta_json = excluded.meta_json, magnet = excluded.magnet,
                enclosure_url = excluded.enclosure_url, enclosure_bytes = excluded.enclosure_bytes,
                image_path = CASE WHEN feed_items.image_url IS excluded.image_url THEN feed_items.image_path END,
                image_url = excluded.image_url, published_at = excluded.published_at",
        )?;
        for i in items {
            let meta = serde_json::to_string(&i.meta).map_err(|e| AppError::InvalidInput(e.to_string()))?;
            let bytes = i.enclosure_bytes.and_then(|b| i64::try_from(b).ok());
            stmt.execute(params![
                feed_id, i.guid, i.title, i.summary, i.url, i.image_url, i.published_at, now, meta, i.magnet, i.enclosure_url, bytes
            ])?;
        }
    }
    let after: u32 = tx.query_row("SELECT count(*) FROM feed_items WHERE feed_id = ?1", [feed_id], |r| r.get(0))?;
    tx.commit()?;
    Ok(after.saturating_sub(before))
}

/// Drops all but the newest `keep` items; returns the picture files they had.
pub fn prune(c: &mut Connection, feed_id: i64, keep: u32) -> AppResult<Vec<String>> {
    let tx = c.transaction()?;
    let old: Vec<(i64, Option<String>)> = {
        let mut stmt = tx.prepare(
            "SELECT id, image_path FROM feed_items WHERE feed_id = ?1
             ORDER BY coalesce(published_at, fetched_at) DESC, id DESC LIMIT -1 OFFSET ?2",
        )?;
        let rows = stmt.query_map(params![feed_id, keep], |r| Ok((r.get(0)?, r.get(1)?)))?;
        rows.collect::<rusqlite::Result<Vec<_>>>()?
    };
    for (id, _) in &old {
        tx.execute("DELETE FROM feed_items WHERE id = ?1", [id])?;
    }
    // Items of one source can share a picture file; keep it while one still uses it.
    let mut free = Vec::new();
    for path in old.into_iter().filter_map(|(_, path)| path).filter(|p| !p.is_empty()) {
        let used: u32 = tx.query_row("SELECT count(*) FROM feed_items WHERE feed_id = ?1 AND image_path = ?2", params![feed_id, path], |r| r.get(0))?;
        if used == 0 && !free.contains(&path) {
            free.push(path);
        }
    }
    tx.commit()?;
    Ok(free)
}

/// Newest items that have a remote picture but no local copy yet.
pub fn items_missing_image(c: &Connection, feed_id: i64, limit: u32) -> AppResult<Vec<(i64, String)>> {
    let mut stmt = c.prepare(
        "SELECT id, image_url FROM feed_items WHERE feed_id = ?1 AND image_url IS NOT NULL AND image_path IS NULL
         ORDER BY coalesce(published_at, fetched_at) DESC, id DESC LIMIT ?2",
    )?;
    let rows = stmt.query_map(params![feed_id, limit], |r| Ok((r.get(0)?, r.get(1)?)))?;
    Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
}

pub fn set_image_path(c: &Connection, item_id: i64, path: &str) -> AppResult<()> {
    c.execute("UPDATE feed_items SET image_path = ?2 WHERE id = ?1", params![item_id, path])?;
    Ok(())
}

/// A picture that cannot be fetched is not asked for again until the feed
/// changes its address: an empty path means "tried, no picture", and a
/// refresh keeps it while `image_url` stays the same.
pub fn mark_image_failed(c: &Connection, item_id: i64) -> AppResult<()> {
    c.execute("UPDATE feed_items SET image_path = '' WHERE id = ?1", [item_id])?;
    Ok(())
}

/// Every item (newest first) of one source or all, unmatched.
pub fn items(c: &Connection, feed_id: Option<i64>, unread_only: bool) -> AppResult<Vec<FeedItem>> {
    let mut stmt = c.prepare(
        "SELECT i.id, i.feed_id, f.title, i.title, i.summary, i.url IS NOT NULL, i.image_path, i.published_at, i.read_at IS NOT NULL,
                i.meta_json, CASE WHEN i.magnet IS NOT NULL THEN 'magnet' WHEN i.enclosure_url IS NOT NULL THEN 'file' END, i.enclosure_bytes
         FROM feed_items i JOIN feeds f ON f.id = i.feed_id
         WHERE (?1 IS NULL OR i.feed_id = ?1) AND (?2 = 0 OR i.read_at IS NULL)
         ORDER BY coalesce(i.published_at, i.fetched_at) DESC, i.id DESC",
    )?;
    let rows = stmt.query_map(params![feed_id, unread_only], |r| {
        Ok(FeedItem {
            id: r.get(0)?,
            feed_id: r.get(1)?,
            feed_title: r.get(2)?,
            title: r.get(3)?,
            summary: r.get(4)?,
            has_link: r.get(5)?,
            image_path: r.get::<_, Option<String>>(6)?.filter(|p| !p.is_empty()),
            published_at: r.get(7)?,
            read: r.get(8)?,
            meta: serde_json::from_str::<Vec<MetaPair>>(&r.get::<_, String>(9)?).unwrap_or_default(),
            download: match r.get::<_, Option<String>>(10)?.as_deref() {
                Some("magnet") => Some(DownloadKind::Magnet),
                Some("file") => Some(DownloadKind::TorrentFile),
                _ => None,
            },
            download_bytes: r.get::<_, Option<i64>>(11)?.and_then(|b| u64::try_from(b).ok()),
            matches: Vec::new(),
        })
    })?;
    Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
}

/// Unread items' `(feed id, title)`, so the service can leave hidden ones
/// out of each source's unread count.
pub fn unread_titles(c: &Connection) -> AppResult<Vec<(i64, String)>> {
    let mut stmt = c.prepare("SELECT feed_id, title FROM feed_items WHERE read_at IS NULL")?;
    let rows = stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?;
    Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
}

pub fn item_url(c: &Connection, id: i64) -> AppResult<String> {
    let url: Option<Option<String>> =
        c.query_row("SELECT url FROM feed_items WHERE id = ?1", [id], |r| r.get(0)).optional()?;
    url.flatten().ok_or_else(|| AppError::NotFound("Haber bağlantısı".into()))
}

/// The title and stored download addresses (magnet, `.torrent`) of an item.
pub fn download_source(c: &Connection, id: i64) -> AppResult<(String, Option<String>, Option<String>)> {
    c.query_row("SELECT title, magnet, enclosure_url FROM feed_items WHERE id = ?1", [id], |r| {
        Ok((r.get(0)?, r.get(1)?, r.get(2)?))
    })
    .optional()?
    .ok_or_else(|| AppError::NotFound("Haber".into()))
}

pub fn mark_read(c: &mut Connection, ids: &[i64], now: i64) -> AppResult<()> {
    let tx = c.transaction()?;
    for id in ids {
        tx.execute("UPDATE feed_items SET read_at = ?2 WHERE id = ?1 AND read_at IS NULL", params![id, now])?;
    }
    tx.commit()?;
    Ok(())
}

pub fn mark_all_read(c: &Connection, feed_id: Option<i64>, now: i64) -> AppResult<()> {
    c.execute(
        "UPDATE feed_items SET read_at = ?2 WHERE read_at IS NULL AND (?1 IS NULL OR feed_id = ?1)",
        params![feed_id, now],
    )?;
    Ok(())
}

pub fn settings(c: &Connection) -> AppResult<FeedSettings> {
    let (interval_mins, keywords, blocked): (u32, String, String) = c.query_row(
        "SELECT interval_mins, keywords_json, blocked_json FROM feed_settings WHERE id = 1",
        [],
        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
    )?;
    Ok(FeedSettings {
        interval_mins,
        keywords: serde_json::from_str(&keywords).unwrap_or_default(),
        blocked: serde_json::from_str(&blocked).unwrap_or_default(),
    })
}

pub fn set_settings(c: &Connection, s: &FeedSettings) -> AppResult<()> {
    let keywords = serde_json::to_string(&s.keywords).map_err(|e| AppError::InvalidInput(e.to_string()))?;
    let blocked = serde_json::to_string(&s.blocked).map_err(|e| AppError::InvalidInput(e.to_string()))?;
    c.execute(
        "UPDATE feed_settings SET interval_mins = ?1, keywords_json = ?2, blocked_json = ?3 WHERE id = 1",
        params![s.interval_mins, keywords, blocked],
    )?;
    Ok(())
}

/// Titles of the library's games (read-only).
pub fn library_titles(c: &Connection) -> AppResult<Vec<String>> {
    let mut stmt = c.prepare("SELECT title FROM games")?;
    let rows = stmt.query_map([], |r| r.get::<_, String>(0))?;
    Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::db::Db;

    fn item(guid: &str, title: &str, at: i64, image: Option<&str>) -> ParsedItem {
        ParsedItem {
            guid: guid.into(),
            title: title.into(),
            summary: String::new(),
            url: Some(format!("https://n.test/{guid}")),
            image_url: image.map(Into::into),
            image_candidates: image.map(Into::into).into_iter().collect(),
            published_at: Some(at),
            meta: Vec::new(),
            magnet: None,
            enclosure_url: None,
            enclosure_bytes: None,
        }
    }

    #[test]
    fn a_source_is_added_once_and_removed_with_its_items() -> AppResult<()> {
        let db = Db::open_in_memory()?;
        db.run_blocking(|c| {
            let id = insert_feed(c, "https://a.test/feed", "A", None, 1)?;
            assert!(matches!(insert_feed(c, "https://a.test/feed", "A again", None, 2), Err(AppError::Conflict(_))));
            upsert_items(c, id, &[item("1", "One", 10, Some("https://i.test/1.png"))], 5)?;
            let (_, path) = (0, "C:/img/1.jpg");
            let (item_id, _) = items_missing_image(c, id, 5)?.remove(0);
            set_image_path(c, item_id, path)?;
            assert_eq!(delete_feed(c, id)?, [path]);
            assert_eq!(c.query_row("SELECT count(*) FROM feed_items", [], |r| r.get::<_, u32>(0))?, 0);
            Ok(())
        })
    }

    #[test]
    fn items_seen_again_keep_their_read_mark_and_picture() -> AppResult<()> {
        let db = Db::open_in_memory()?;
        db.run_blocking(|c| {
            let id = insert_feed(c, "https://a.test/f", "A", None, 1)?;
            assert_eq!(upsert_items(c, id, &[item("1", "One", 10, Some("https://i.test/1.png"))], 5)?, 1);
            let item_id = items(c, None, false)?[0].id;
            mark_read(c, &[item_id], 6)?;
            set_image_path(c, item_id, "C:/img/1.jpg")?;

            // The same item again, retitled, same picture; plus a new one.
            let again = [item("1", "One (edited)", 10, Some("https://i.test/1.png")), item("2", "Two", 20, None)];
            assert_eq!(upsert_items(c, id, &again, 7)?, 1);
            let all = items(c, None, false)?;
            assert_eq!(all.iter().map(|i| i.title.as_str()).collect::<Vec<_>>(), ["Two", "One (edited)"]);
            assert!(all[1].read && all[1].image_path.as_deref() == Some("C:/img/1.jpg"));
            assert!(!all[0].read);
            assert_eq!(feeds(c)?[0].unread_count, 1);

            // A changed picture is fetched again.
            upsert_items(c, id, &[item("1", "One", 10, Some("https://i.test/other.png"))], 8)?;
            assert_eq!(items_missing_image(c, id, 5)?.len(), 1);
            Ok(())
        })
    }

    #[test]
    fn only_the_newest_items_are_kept() -> AppResult<()> {
        let db = Db::open_in_memory()?;
        db.run_blocking(|c| {
            let id = insert_feed(c, "https://a.test/f", "A", None, 1)?;
            let many: Vec<ParsedItem> = (0..10).map(|n| item(&n.to_string(), &format!("T{n}"), n, None)).collect();
            upsert_items(c, id, &many, 50)?;
            prune(c, id, 4)?;
            let left = items(c, None, false)?;
            assert_eq!(left.iter().map(|i| i.title.as_str()).collect::<Vec<_>>(), ["T9", "T8", "T7", "T6"]);
            Ok(())
        })
    }

    #[test]
    fn an_item_seen_again_is_enriched_but_keeps_its_read_mark_and_picture() -> AppResult<()> {
        let db = Db::open_in_memory()?;
        db.run_blocking(|c| {
            let id = insert_feed(c, "https://a.test/f", "A", None, 1)?;
            // First seen the way an older version stored it: prose only.
            upsert_items(c, id, &[item("1", "Game", 10, Some("https://i.test/c.png"))], 5)?;
            let item_id = items(c, None, false)?[0].id;
            mark_read(c, &[item_id], 6)?;
            set_image_path(c, item_id, "C:/img/c.jpg")?;
            assert!(items(c, None, false)?[0].download.is_none());

            let mut richer = item("1", "Game", 10, Some("https://i.test/c.png"));
            richer.summary = "A real summary".into();
            richer.meta = vec![MetaPair { key: "Boyut".into(), value: "5 GB".into() }];
            richer.magnet = Some("magnet:?xt=urn:btih:0123456789abcdef0123456789abcdef01234567".into());
            richer.enclosure_url = Some("https://a.test/g.torrent".into());
            richer.enclosure_bytes = Some(5_000);
            assert_eq!(upsert_items(c, id, &[richer], 7)?, 0, "not a new item");
            let got = &items(c, None, false)?[0];
            assert_eq!(got.summary, "A real summary");
            assert_eq!(got.meta, [MetaPair { key: "Boyut".into(), value: "5 GB".into() }]);
            assert_eq!((got.download, got.download_bytes), (Some(DownloadKind::Magnet), Some(5_000)));
            assert!(got.read, "the read mark survives");
            assert_eq!(got.image_path.as_deref(), Some("C:/img/c.jpg"), "so does the local picture");

            // Without a magnet the .torrent enclosure is the download.
            let mut file_only = item("1", "Game", 10, Some("https://i.test/c.png"));
            file_only.enclosure_url = Some("https://a.test/g.torrent".into());
            upsert_items(c, id, &[file_only], 8)?;
            assert_eq!(items(c, None, false)?[0].download, Some(DownloadKind::TorrentFile));
            assert_eq!(download_source(c, item_id)?, ("Game".into(), None, Some("https://a.test/g.torrent".into())));
            assert!(download_source(c, item_id + 1000).is_err());
            Ok(())
        })
    }

    #[test]
    fn unread_titles_lists_only_unread_items() -> AppResult<()> {
        let db = Db::open_in_memory()?;
        db.run_blocking(|c| {
            let id = insert_feed(c, "https://a.test/f", "A", None, 1)?;
            upsert_items(c, id, &[item("1", "One", 1, None), item("2", "Two", 2, None)], 5)?;
            let first = items(c, None, false)?.into_iter().find(|i| i.title == "One").map_or(0, |i| i.id);
            mark_read(c, &[first], 6)?;
            assert_eq!(unread_titles(c)?, [(id, "Two".to_owned())]);
            Ok(())
        })
    }

    #[test]
    fn a_picture_shared_by_two_items_outlives_the_pruned_one() -> AppResult<()> {
        let db = Db::open_in_memory()?;
        db.run_blocking(|c| {
            let id = insert_feed(c, "https://a.test/f", "A", None, 1)?;
            let same = Some("https://i.test/same.png");
            upsert_items(c, id, &[item("old", "Old", 1, same), item("new", "New", 2, same), item("lone", "Lone", 0, Some("https://i.test/lone.png"))], 5)?;
            for (item_id, _) in items_missing_image(c, id, 5)? {
                let path = if item_id == items(c, None, false)?.iter().find(|i| i.title == "Lone").map_or(0, |i| i.id) { "C:/img/lone.jpg" } else { "C:/img/same.jpg" };
                set_image_path(c, item_id, path)?;
            }
            // Keep the two newest: "Lone" goes, "Old" and "New" stay and still use same.jpg.
            assert_eq!(prune(c, id, 2)?, ["C:/img/lone.jpg"]);
            // Keep one: "Old" goes, but "New" still uses same.jpg.
            assert!(prune(c, id, 1)?.is_empty());
            Ok(())
        })
    }

    #[test]
    fn a_failed_picture_is_not_retried_until_its_address_changes() -> AppResult<()> {
        let db = Db::open_in_memory()?;
        db.run_blocking(|c| {
            let id = insert_feed(c, "https://a.test/f", "A", None, 1)?;
            upsert_items(c, id, &[item("1", "One", 1, Some("https://i.test/dead.png"))], 5)?;
            let (item_id, _) = items_missing_image(c, id, 5)?.remove(0);
            mark_image_failed(c, item_id)?;
            upsert_items(c, id, &[item("1", "One", 1, Some("https://i.test/dead.png"))], 6)?;
            assert!(items_missing_image(c, id, 5)?.is_empty());
            assert!(items(c, None, false)?[0].image_path.is_none());
            upsert_items(c, id, &[item("1", "One", 1, Some("https://i.test/alive.png"))], 7)?;
            assert_eq!(items_missing_image(c, id, 5)?.len(), 1);
            Ok(())
        })
    }

    #[test]
    fn read_marks_filters_and_settings() -> AppResult<()> {
        let db = Db::open_in_memory()?;
        db.run_blocking(|c| {
            let a = insert_feed(c, "https://a.test/f", "A", None, 1)?;
            let b = insert_feed(c, "https://b.test/f", "B", None, 1)?;
            upsert_items(c, a, &[item("1", "A1", 1, None), item("2", "A2", 2, None)], 5)?;
            upsert_items(c, b, &[item("1", "B1", 3, None)], 5)?;
            assert_eq!(items(c, Some(a), false)?.len(), 2);
            mark_all_read(c, Some(a), 9)?;
            assert_eq!(items(c, None, true)?.len(), 1);
            mark_all_read(c, None, 9)?;
            assert!(items(c, None, true)?.is_empty());

            assert_eq!(settings(c)?, FeedSettings { interval_mins: 30, keywords: vec![], blocked: vec![] });
            set_settings(c, &FeedSettings { interval_mins: 0, keywords: vec!["gpu".into()], blocked: vec!["weather".into()] })?;
            assert_eq!((settings(c)?.keywords, settings(c)?.blocked), (vec!["gpu".to_owned()], vec!["weather".to_owned()]));
            Ok(())
        })
    }

    #[test]
    fn library_titles_come_from_the_games_table() -> AppResult<()> {
        let db = Db::open_in_memory()?;
        db.run_blocking(|c| {
            c.execute(
                "INSERT INTO games (id, title, exe_path, install_dir, added_at, updated_at) VALUES ('g', 'Hades', 'C:\\H.exe', 'C:\\', 0, 0)",
                [],
            )?;
            assert_eq!(library_titles(c)?, ["Hades"]);
            Ok(())
        })
    }
}
