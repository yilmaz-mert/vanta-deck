//! SQL of the library of films (`media_*` tables). Two kinds of writers meet
//! here, and the rule between them is in the statements themselves: what runs
//! by itself never touches a row somebody has decided about (`by_user`).

use std::path::PathBuf;

use rusqlite::{Connection, OptionalExtension, Row, params};

use super::model::Kind;
use crate::core::error::{AppError, AppResult};
use crate::core::playable::PlayRole;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Title {
    pub id: String,
    pub kind: Kind,
    pub anime: bool,
    pub name: String,
    pub year: Option<u32>,
    /// Somebody said what it is.
    pub by_user: bool,
    pub added_at: i64,
}

/// Files called this belong to `title`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Name {
    pub key: String,
    pub kind: Kind,
    pub year: Option<u32>,
    pub title: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pack {
    /// The download's info hash.
    pub id: String,
    /// It is in no download any more.
    pub on_disk: bool,
    pub name: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileRow {
    /// The player's ([`id_of`](crate::modules::media::names::id_of)).
    pub id: String,
    pub pack: String,
    pub listed: String,
    pub path: PathBuf,
    pub bytes: u64,
    pub role: PlayRole,
    /// It was there whole once.
    pub whole: bool,
    pub title: Option<String>,
    /// Somebody said where it belongs: then the three below count, and its name does not.
    pub by_user: bool,
    pub season: Option<u32>,
    pub episode: Option<u32>,
    pub extra: bool,
    pub added_at: i64,
    pub gone_at: Option<i64>,
    /// How long it says it is. `None`: not read yet; 0: it says nothing.
    pub seconds: Option<u32>,
}

/// All of it. A few thousand rows at most.
#[derive(Debug, Default)]
pub struct Kept {
    pub titles: Vec<Title>,
    pub names: Vec<Name>,
    pub packs: Vec<Pack>,
    pub files: Vec<FileRow>,
}

fn title_of(r: &Row<'_>) -> rusqlite::Result<Title> {
    Ok(Title { id: r.get(0)?, kind: Kind::from_tag(&r.get::<_, String>(1)?), anime: r.get(2)?, name: r.get(3)?, year: r.get(4)?, by_user: r.get(5)?, added_at: r.get(6)? })
}

const TITLE: &str = "SELECT id, kind, anime, name, year, by_user, added_at FROM media_titles";

pub fn kept(c: &Connection) -> AppResult<Kept> {
    let titles = c.prepare(&format!("{TITLE} ORDER BY added_at, id"))?.query_map([], title_of)?.collect::<Result<_, _>>()?;
    let names = c
        .prepare("SELECT name_key, kind, year, title FROM media_names ORDER BY name_key, kind, year")?
        .query_map([], |r| Ok(Name { key: r.get(0)?, kind: Kind::from_tag(&r.get::<_, String>(1)?), year: Some(r.get(2)?).filter(|year| *year > 0), title: r.get(3)? }))?
        .collect::<Result<_, _>>()?;
    let packs = c
        .prepare("SELECT id, origin = 'disk', name FROM media_packs ORDER BY id")?
        .query_map([], |r| Ok(Pack { id: r.get(0)?, on_disk: r.get(1)?, name: r.get(2)? }))?
        .collect::<Result<_, _>>()?;
    let files = c
        .prepare("SELECT id, pack, listed, path, bytes, role = 'video', whole, title, by_user, season, episode, extra, added_at, gone_at, seconds FROM media_files ORDER BY pack, listed")?
        .query_map([], |r| {
            Ok(FileRow {
                id: r.get(0)?,
                pack: r.get(1)?,
                listed: r.get(2)?,
                path: PathBuf::from(r.get::<_, String>(3)?),
                bytes: u64::try_from(r.get::<_, i64>(4)?).unwrap_or(0),
                role: if r.get(5)? { PlayRole::Video } else { PlayRole::Subtitle },
                whole: r.get(6)?,
                title: r.get(7)?,
                by_user: r.get(8)?,
                season: r.get(9)?,
                episode: r.get(10)?,
                extra: r.get(11)?,
                added_at: r.get(12)?,
                gone_at: r.get(13)?,
                seconds: r.get(14)?,
            })
        })?
        .collect::<Result<_, _>>()?;
    Ok(Kept { titles, names, packs, files })
}

// ── What runs by itself ───────────────────────────────────────────────────

pub fn put_pack(c: &Connection, pack: &Pack) -> AppResult<()> {
    let origin = if pack.on_disk { "disk" } else { "download" };
    c.prepare_cached("INSERT INTO media_packs (id, origin, name) VALUES (?1, ?2, ?3) ON CONFLICT (id) DO UPDATE SET origin = excluded.origin, name = excluded.name")?
        .execute(params![pack.id, origin, pack.name])?;
    Ok(())
}

/// Where a file is and how it is. Whose it is stays as it was.
pub fn put_file(c: &Connection, file: &FileRow) -> AppResult<()> {
    let role = if file.role == PlayRole::Video { "video" } else { "subtitle" };
    c.prepare_cached(
        "INSERT INTO media_files (id, pack, listed, path, bytes, role, whole, added_at, gone_at, seconds) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)
         ON CONFLICT (id) DO UPDATE SET listed = excluded.listed, path = excluded.path, bytes = excluded.bytes, role = excluded.role, whole = excluded.whole, gone_at = excluded.gone_at, seconds = excluded.seconds",
    )?
    .execute(params![file.id, file.pack, file.listed, file.path.to_string_lossy(), i64::try_from(file.bytes).unwrap_or(i64::MAX), role, file.whole, file.added_at, file.gone_at, file.seconds])?;
    Ok(())
}

/// How long a file says it is; 0: it says nothing.
pub fn measured(c: &Connection, file: &str, seconds: u32) -> AppResult<()> {
    c.prepare_cached("UPDATE media_files SET seconds = ?2 WHERE id = ?1")?.execute(params![file, seconds])?;
    Ok(())
}

/// Once a file belongs somewhere, its name does not move it.
pub fn belongs(c: &Connection, file: &str, title: &str) -> AppResult<()> {
    c.prepare_cached("UPDATE media_files SET title = ?2 WHERE id = ?1 AND by_user = 0 AND title IS NULL")?.execute([file, title])?;
    Ok(())
}

pub fn add_title(c: &Connection, title: &Title) -> AppResult<()> {
    c.execute(
        "INSERT INTO media_titles (id, kind, anime, name, year, by_user, added_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
        params![title.id, title.kind.tag(), title.anime, title.name, title.year, title.by_user, title.added_at],
    )?;
    Ok(())
}

/// A name that is taken stays where it is.
pub fn add_name(c: &Connection, name: &Name, by_user: bool) -> AppResult<()> {
    c.execute(
        "INSERT INTO media_names (name_key, kind, year, title, by_user) VALUES (?1, ?2, ?3, ?4, ?5) ON CONFLICT DO NOTHING",
        params![name.key, name.kind.tag(), name.year.unwrap_or(0), name.title, by_user],
    )?;
    Ok(())
}

// ── What somebody decided ─────────────────────────────────────────────────

pub fn title(c: &Connection, id: &str) -> AppResult<Title> {
    c.query_row(&format!("{TITLE} WHERE id = ?1"), [id], title_of).optional()?.ok_or_else(|| AppError::NotFound("Yapım".into()))
}

/// The title files of this name go to.
pub fn called(c: &Connection, key: &str, kind: Kind, year: Option<u32>) -> AppResult<Option<String>> {
    let found = c.query_row("SELECT title FROM media_names WHERE name_key = ?1 AND kind = ?2 AND year = ?3", params![key, kind.tag(), year.unwrap_or(0)], |r| r.get(0));
    Ok(found.optional()?)
}

pub fn decide_title(c: &Connection, title: &Title) -> AppResult<()> {
    c.execute(
        "UPDATE media_titles SET kind = ?2, anime = ?3, name = ?4, year = ?5, by_user = 1 WHERE id = ?1",
        params![title.id, title.kind.tag(), title.anime, title.name, title.year],
    )?;
    c.execute("UPDATE media_names SET by_user = 1 WHERE title = ?1", [&title.id])?;
    Ok(())
}

pub fn decide_name(c: &Connection, name: &Name) -> AppResult<()> {
    c.execute(
        "INSERT INTO media_names (name_key, kind, year, title, by_user) VALUES (?1, ?2, ?3, ?4, 1)
         ON CONFLICT (name_key, kind, year) DO UPDATE SET title = excluded.title, by_user = 1",
        params![name.key, name.kind.tag(), name.year.unwrap_or(0), name.title],
    )?;
    Ok(())
}

/// Everything of `id` is `into`'s from now on.
pub fn merge(c: &Connection, id: &str, into: &str) -> AppResult<()> {
    c.execute("UPDATE media_files SET title = ?2 WHERE title = ?1", [id, into])?;
    c.execute("UPDATE media_names SET title = ?2, by_user = 1 WHERE title = ?1", [id, into])?;
    c.execute("DELETE FROM media_titles WHERE id = ?1", [id])?;
    Ok(())
}

pub fn decide_file(c: &Connection, file: &str, title: &str, season: Option<u32>, episode: Option<u32>, extra: bool) -> AppResult<()> {
    c.execute("UPDATE media_files SET title = ?2, season = ?3, episode = ?4, extra = ?5, by_user = 1 WHERE id = ?1", params![file, title, season, episode, extra])?;
    Ok(())
}

/// A file somebody has not decided about goes along with one they have.
pub fn goes_along(c: &Connection, file: &str, title: &str) -> AppResult<()> {
    c.execute("UPDATE media_files SET title = ?2 WHERE id = ?1 AND by_user = 0", [file, title])?;
    Ok(())
}

/// `id`, if nothing is left of it, not even a file that went.
pub fn drop_if_empty(c: &Connection, id: &str) -> AppResult<()> {
    c.execute("DELETE FROM media_titles WHERE id = ?1 AND NOT EXISTS (SELECT 1 FROM media_files WHERE title = ?1)", [id])?;
    Ok(())
}
