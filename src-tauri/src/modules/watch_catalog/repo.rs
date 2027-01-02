//! SQL of the watch catalog (`watch_entries`, `watch_source`).

use std::collections::HashSet;

use rusqlite::{Connection, OptionalExtension, Row, params};

use super::model::{Kind, WatchDetail, WatchEntry, WatchEpisode, WatchSeason};
use super::read::{self, List, Season};
use crate::core::error::{AppError, AppResult, ErrorCode};
use crate::core::source_tool::{DAY, Stored};

/// A picture that could not be had is asked for again after this long.
const COVER_AGAIN: i64 = 7 * DAY;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SourceRow {
    pub first_read_at: Option<i64>,
    pub next_run_at: i64,
    pub last_error: Option<String>,
    pub last_error_code: Option<ErrorCode>,
}

pub fn source_row(c: &Connection) -> AppResult<SourceRow> {
    Ok(c.query_row("SELECT first_read_at, next_run_at, last_error, last_error_code FROM watch_source", [], |r| {
        let code: Option<String> = r.get(3)?;
        Ok(SourceRow { first_read_at: r.get(0)?, next_run_at: r.get(1)?, last_error: r.get(2)?, last_error_code: code.and_then(|code| serde_json::from_str(&code).ok()) })
    })?)
}

pub fn set_error(c: &Connection, message: &str, code: Option<&ErrorCode>, next: i64) -> AppResult<()> {
    let code = code.map(text).transpose()?;
    c.execute("UPDATE watch_source SET last_error = ?1, last_error_code = ?2, next_run_at = ?3", params![message, code, next])?;
    Ok(())
}

const fn kind_text(kind: Kind) -> &'static str {
    match kind {
        Kind::Film => "film",
        Kind::Series => "series",
    }
}

/// What the program lists takes the place of what was listed before. A cover
/// stays as long as its address does.
pub fn store(c: &mut Connection, list: &List, now: i64, next: i64) -> AppResult<Stored> {
    let tx = c.transaction()?;
    let known: Option<String> = tx.query_row("SELECT cursor FROM watch_source", [], |r| r.get(0))?;
    let before: HashSet<String> = tx.prepare("SELECT id FROM watch_entries")?.query_map([], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?;
    let mut added = 0;
    {
        let mut put = tx.prepare(
            "INSERT INTO watch_entries (id, kind, anime, name, original_name, year, genres, seconds, summary, cover_url, added_at, magnet, seasons)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, COALESCE(?11, ?12), ?13, ?14)
             ON CONFLICT (id) DO UPDATE SET kind = excluded.kind, anime = excluded.anime, name = excluded.name, original_name = excluded.original_name,
                 year = excluded.year, genres = excluded.genres, seconds = excluded.seconds, summary = excluded.summary,
                 cover_path = CASE WHEN cover_url IS excluded.cover_url THEN cover_path END,
                 cover_missing_at = CASE WHEN cover_url IS excluded.cover_url THEN cover_missing_at END,
                 cover_url = excluded.cover_url, added_at = COALESCE(?11, added_at), magnet = excluded.magnet, seasons = excluded.seasons",
        )?;
        for e in &list.entries {
            put.execute(params![
                e.id,
                kind_text(e.kind),
                e.anime,
                e.name,
                e.original_name,
                e.year,
                text(&e.genres)?,
                e.seconds,
                e.summary,
                e.cover_url,
                e.added_at,
                now,
                e.magnet,
                text(&e.seasons)?,
            ])?;
            added += u32::from(!before.contains(&e.id));
        }
        let listed: HashSet<&str> = list.entries.iter().map(|e| e.id.as_str()).collect();
        let mut drop = tx.prepare("DELETE FROM watch_entries WHERE id = ?1")?;
        for gone in before.iter().filter(|id| !listed.contains(id.as_str())) {
            drop.execute([gone])?;
        }
    }
    tx.execute(
        "UPDATE watch_source SET first_read_at = COALESCE(first_read_at, ?1), next_run_at = ?2, cursor = ?3, last_error = NULL, last_error_code = NULL",
        params![now, next, list.cursor],
    )?;
    tx.commit()?;
    Ok(Stored { added, changed: added > 0 || known.as_deref() != Some(list.cursor.as_str()) })
}

fn text<T: serde::Serialize>(value: &T) -> AppResult<String> {
    Ok(serde_json::to_string(value).map_err(std::io::Error::other)?)
}

fn json<T: serde::de::DeserializeOwned>(r: &Row<'_>, at: usize) -> rusqlite::Result<T> {
    let text: String = r.get(at)?;
    serde_json::from_str(&text).map_err(|err| rusqlite::Error::FromSqlConversionFailure(at, rusqlite::types::Type::Text, Box::new(err)))
}

pub fn list(c: &Connection, now: i64) -> AppResult<Vec<WatchEntry>> {
    let sql = "SELECT id, kind, anime, name, original_name, year, genres, seconds, cover_path, cover_url IS NOT NULL AND cover_path IS NULL
             AND (cover_missing_at IS NULL OR cover_missing_at NOT BETWEEN ?1 AND ?2), added_at, magnet, seasons FROM watch_entries";
    let mut all = c.prepare(sql)?;
    let entries = all.query_map([now - COVER_AGAIN, now], |r| {
        let (kind, magnet, seasons): (String, Option<String>, Vec<Season>) = (r.get(1)?, r.get(11)?, json(r, 12)?);
        Ok(WatchEntry {
            id: r.get(0)?,
            kind: if kind == "film" { Kind::Film } else { Kind::Series },
            anime: r.get(2)?,
            name: r.get(3)?,
            original_name: r.get(4)?,
            year: r.get(5)?,
            genres: json(r, 6)?,
            seconds: r.get(7)?,
            cover_path: r.get(8)?,
            cover_waits: r.get(9)?,
            added_at: r.get(10)?,
            episodes: u32::try_from(seasons.iter().map(|s| s.episodes.len()).sum::<usize>()).unwrap_or(u32::MAX),
            batch: seasons.iter().any(|s| s.magnet.is_some()),
            offer: read::offer(magnet.as_deref(), &seasons),
        })
    })?;
    Ok(entries.collect::<rusqlite::Result<_>>()?)
}

pub fn detail(c: &Connection, id: &str) -> AppResult<WatchDetail> {
    let found = c.query_row("SELECT summary, seasons FROM watch_entries WHERE id = ?1", [id], |r| Ok((r.get(0)?, json::<Vec<Season>>(r, 1)?))).optional()?;
    let (summary, seasons) = found.ok_or_else(missing)?;
    let episode = |e: read::Episode| WatchEpisode {
        number: e.number,
        name: e.name,
        seconds: e.seconds,
        has_download: e.magnet.is_some(),
        released_at: e.released_at,
        quality: e.quality,
        bytes: e.bytes,
    };
    let season = |s: Season| WatchSeason { number: s.number, has_download: s.magnet.is_some(), batch_span: s.span, episodes: s.episodes.into_iter().map(episode).collect() };
    Ok(WatchDetail { summary, seasons: seasons.into_iter().map(season).collect() })
}

/// The magnet of what was asked for, and what the download is called.
pub fn download(c: &Connection, id: &str, season: Option<u32>, episode: Option<u32>) -> AppResult<(String, String)> {
    let found = c.query_row("SELECT name, magnet, seasons FROM watch_entries WHERE id = ?1", [id], |r| Ok((r.get(0)?, r.get(1)?, json(r, 2)?))).optional()?;
    let (name, magnet, seasons): (String, Option<String>, Vec<Season>) = found.ok_or_else(missing)?;
    let (link, part) = read::wanted(magnet.as_deref(), &seasons, season, episode).ok_or_else(|| AppError::NotFound("İndirme bağlantısı".into()))?;
    Ok((link.to_owned(), format!("{name} {part}").trim_end().to_owned()))
}

fn missing() -> AppError {
    AppError::NotFound("Katalogdaki yapım".into())
}

/// Where the picture of `id` is, if it still has to be fetched.
pub fn cover_to_fetch(c: &Connection, id: &str) -> AppResult<Option<String>> {
    Ok(c.query_row("SELECT cover_url FROM watch_entries WHERE id = ?1 AND cover_path IS NULL", [id], |r| r.get(0)).optional()?.flatten())
}

/// `path` = `None`: there is none to be had. Only while the address is still that one.
pub fn set_cover(c: &Connection, id: &str, url: &str, path: Option<&str>, now: i64) -> AppResult<()> {
    c.execute("UPDATE watch_entries SET cover_path = ?3, cover_missing_at = ?4 WHERE id = ?1 AND cover_url = ?2", params![id, url, path, path.is_none().then_some(now)])?;
    Ok(())
}

pub fn cover_paths(c: &Connection) -> AppResult<HashSet<String>> {
    Ok(c.prepare("SELECT cover_path FROM watch_entries WHERE cover_path IS NOT NULL")?.query_map([], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?)
}
