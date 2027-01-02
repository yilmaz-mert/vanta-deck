//! SQL of the library of films (`media_*` tables). Two kinds of writers meet
//! here, and the rule between them is in the statements themselves: what runs
//! by itself never touches a row somebody has decided about (`by_user`).

use std::path::{Path, PathBuf};

use rusqlite::{Connection, OptionalExtension, Row, params};

use super::model::Kind;
use crate::core::error::{AppError, AppResult};
use crate::core::playable::PlayRole;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Title {
    pub id: String,
    pub kind: Kind,
    /// As it is stored: the folder its files lie in counts too ([`AnimeFolder`]).
    pub anime: bool,
    /// Somebody said whether it is one: then the folder does not count.
    pub anime_by_user: bool,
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

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Pack {
    /// The download's info hash, or a name of our own (`disk:…`).
    pub id: String,
    /// It is in no download, or not any more.
    pub on_disk: bool,
    pub name: String,
    /// The [`Root`] it was found in.
    pub root: Option<i64>,
    /// Other films lie beside it.
    pub shares_folder: bool,
}

/// A folder the user added.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Root {
    pub id: i64,
    pub path: PathBuf,
    pub added_at: i64,
}

/// A folder somebody said that of, whether the library reads it or a folder
/// around it. What lies deeper and says something else counts for itself.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AnimeFolder {
    pub path: PathBuf,
    pub anime: bool,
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

impl Default for FileRow {
    fn default() -> Self {
        Self {
            id: String::new(),
            pack: String::new(),
            listed: String::new(),
            path: PathBuf::new(),
            bytes: 0,
            role: PlayRole::Video,
            whole: false,
            title: None,
            by_user: false,
            season: None,
            episode: None,
            extra: false,
            added_at: 0,
            gone_at: None,
            seconds: None,
        }
    }
}

/// All of it but what was left out. A few thousand rows at most.
#[derive(Debug, Default)]
pub struct Kept {
    pub titles: Vec<Title>,
    pub names: Vec<Name>,
    pub packs: Vec<Pack>,
    pub files: Vec<FileRow>,
}

fn title_of(r: &Row<'_>) -> rusqlite::Result<Title> {
    Ok(Title { id: r.get(0)?, kind: Kind::from_tag(&r.get::<_, String>(1)?), anime: r.get(2)?, name: r.get(3)?, year: r.get(4)?, by_user: r.get(5)?, added_at: r.get(6)?, anime_by_user: r.get(7)? })
}

const TITLE: &str = "SELECT id, kind, anime, name, year, by_user, added_at, anime_by_user FROM media_titles";

pub fn kept(c: &Connection) -> AppResult<Kept> {
    let titles = c.prepare(&format!("{TITLE} ORDER BY added_at, id"))?.query_map([], title_of)?.collect::<Result<_, _>>()?;
    let names = c
        .prepare("SELECT name_key, kind, year, title FROM media_names ORDER BY name_key, kind, year")?
        .query_map([], |r| Ok(Name { key: r.get(0)?, kind: Kind::from_tag(&r.get::<_, String>(1)?), year: Some(r.get(2)?).filter(|year| *year > 0), title: r.get(3)? }))?
        .collect::<Result<_, _>>()?;
    let packs = c
        .prepare("SELECT id, origin = 'disk', name, root, shares_folder FROM media_packs ORDER BY id")?
        .query_map([], |r| Ok(Pack { id: r.get(0)?, on_disk: r.get(1)?, name: r.get(2)?, root: r.get(3)?, shares_folder: r.get(4)? }))?
        .collect::<Result<_, _>>()?;
    let files = c.prepare(&format!("{FILE} WHERE left_out IS NULL ORDER BY pack, listed"))?.query_map([], file_of)?.collect::<Result<_, _>>()?;
    Ok(Kept { titles, names, packs, files })
}

const FILE: &str = "SELECT id, pack, listed, path, bytes, role = 'video', whole, title, by_user, season, episode, extra, added_at, gone_at, seconds, left_out = 'user' FROM media_files";

fn file_of(r: &Row<'_>) -> rusqlite::Result<FileRow> {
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
}

/// What is there and not in the list; with `true`, because somebody wanted it so.
pub fn left_out(c: &Connection) -> AppResult<Vec<(FileRow, bool)>> {
    Ok(c.prepare(&format!("{FILE} WHERE left_out IS NOT NULL ORDER BY pack, listed"))?.query_map([], |r| Ok((file_of(r)?, r.get(15)?)))?.collect::<Result<_, _>>()?)
}

pub fn roots(c: &Connection) -> AppResult<Vec<Root>> {
    let rows = c.prepare("SELECT id, path, added_at FROM media_roots ORDER BY added_at, id")?.query_map([], |r| Ok(Root { id: r.get(0)?, path: PathBuf::from(r.get::<_, String>(1)?), added_at: r.get(2)? }))?.collect::<Result<_, _>>()?;
    Ok(rows)
}

pub fn anime_folders(c: &Connection) -> AppResult<Vec<AnimeFolder>> {
    let rows = c.prepare("SELECT path, anime FROM media_anime_folders ORDER BY path")?.query_map([], |r| Ok(AnimeFolder { path: PathBuf::from(r.get::<_, String>(0)?), anime: r.get(1)? }))?.collect::<Result<_, _>>()?;
    Ok(rows)
}

// ── What runs by itself ───────────────────────────────────────────────────

pub fn put_pack(c: &Connection, pack: &Pack) -> AppResult<()> {
    let origin = if pack.on_disk { "disk" } else { "download" };
    c.prepare_cached(
        "INSERT INTO media_packs (id, origin, name, root, shares_folder) VALUES (?1, ?2, ?3, ?4, ?5)
         ON CONFLICT (id) DO UPDATE SET origin = excluded.origin, name = excluded.name, root = excluded.root, shares_folder = excluded.shares_folder",
    )?
    .execute(params![pack.id, origin, pack.name, pack.root, pack.shares_folder])?;
    Ok(())
}

/// Where a file is and how it is, and it is in the list. Whose it is stays as it was.
pub fn put_file(c: &Connection, file: &FileRow) -> AppResult<()> {
    let role = if file.role == PlayRole::Video { "video" } else { "subtitle" };
    c.prepare_cached(
        "INSERT INTO media_files (id, pack, listed, path, bytes, role, whole, added_at, gone_at, seconds) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)
         ON CONFLICT (id) DO UPDATE SET listed = excluded.listed, path = excluded.path, bytes = excluded.bytes, role = excluded.role, whole = excluded.whole, gone_at = excluded.gone_at, seconds = excluded.seconds, left_out = NULL",
    )?
    .execute(params![file.id, file.pack, file.listed, file.path.to_string_lossy(), i64::try_from(file.bytes).unwrap_or(i64::MAX), role, file.whole, file.added_at, file.gone_at, file.seconds])?;
    Ok(())
}

/// Where a file is now, in the list or not. One that never was whole is no more so there.
pub fn put_path(c: &Connection, file: &str, path: &Path) -> AppResult<()> {
    c.prepare_cached("UPDATE media_files SET path = ?2, gone_at = CASE WHEN whole THEN NULL ELSE gone_at END WHERE id = ?1")?.execute(params![file, path.to_string_lossy()])?;
    Ok(())
}

/// The folder a pack is in now.
pub fn put_pack_root(c: &Connection, pack: &str, root: Option<i64>) -> AppResult<()> {
    c.prepare_cached("UPDATE media_packs SET root = ?2 WHERE id = ?1")?.execute(params![pack, root])?;
    Ok(())
}

pub fn shares_folder(c: &Connection, pack: &str, shares: bool) -> AppResult<()> {
    c.prepare_cached("UPDATE media_packs SET shares_folder = ?2 WHERE id = ?1 AND shares_folder != ?2 AND origin = 'disk'")?.execute(params![pack, shares])?;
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

/// `to` is the same film as `from`, and what somebody said of that one counts for it.
pub fn is_same_film(c: &Connection, from: &str, to: &str) -> AppResult<()> {
    c.execute("UPDATE media_files SET (title, by_user, season, episode, extra) = (SELECT title, by_user, season, episode, extra FROM media_files WHERE id = ?1) WHERE id = ?2 AND title IS NULL", [from, to])?;
    Ok(())
}

pub fn add_title(c: &Connection, title: &Title) -> AppResult<()> {
    c.execute(
        "INSERT INTO media_titles (id, kind, anime, name, year, by_user, added_at, anime_by_user) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
        params![title.id, title.kind.tag(), title.anime, title.name, title.year, title.by_user, title.added_at, title.anime_by_user],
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

/// Whether it is an anime is not among it ([`decide_anime`]).
pub fn decide_title(c: &Connection, title: &Title) -> AppResult<()> {
    c.execute("UPDATE media_titles SET kind = ?2, name = ?3, year = ?4, by_user = 1 WHERE id = ?1", params![title.id, title.kind.tag(), title.name, title.year])?;
    c.execute("UPDATE media_names SET by_user = 1 WHERE title = ?1", [&title.id])?;
    Ok(())
}

pub fn decide_anime(c: &Connection, title: &str, anime: bool) -> AppResult<()> {
    c.execute("UPDATE media_titles SET anime = ?2, anime_by_user = 1 WHERE id = ?1", params![title, anime])?;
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

/// What somebody said of `id` counts for `into` too, unless they said it of that one itself.
pub fn carry_anime(c: &Connection, id: &str, into: &str) -> AppResult<()> {
    c.execute(
        "UPDATE media_titles SET anime = (SELECT anime FROM media_titles WHERE id = ?1), anime_by_user = 1
         WHERE id = ?2 AND anime_by_user = 0 AND EXISTS (SELECT 1 FROM media_titles WHERE id = ?1 AND anime_by_user = 1)",
        [id, into],
    )?;
    Ok(())
}

/// Everything of `id` is `into`'s from now on, and what somebody said of it
/// where nobody said anything of `into`.
pub fn merge(c: &Connection, id: &str, into: &str) -> AppResult<()> {
    carry_anime(c, id, into)?;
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

pub fn add_root(c: &Connection, path: &Path, now: i64) -> AppResult<i64> {
    c.execute("INSERT INTO media_roots (path, added_at) VALUES (?1, ?2)", params![path.to_string_lossy(), now])?;
    Ok(c.last_insert_rowid())
}

/// `anime: None`: nobody says anything of the folder any more.
pub fn put_anime_folder(c: &Connection, path: &Path, anime: Option<bool>) -> AppResult<()> {
    let path = path.to_string_lossy();
    match anime {
        Some(anime) => c.execute("INSERT INTO media_anime_folders (path, anime) VALUES (?1, ?2) ON CONFLICT (path) DO UPDATE SET anime = excluded.anime", params![path, anime])?,
        None => c.execute("DELETE FROM media_anime_folders WHERE path = ?1", [path])?,
    };
    Ok(())
}

pub fn put_root(c: &Connection, root: &Root) -> AppResult<()> {
    c.execute("UPDATE media_roots SET path = ?2 WHERE id = ?1", params![root.id, root.path.to_string_lossy()])?;
    Ok(())
}

/// The folder goes off the list; what was found in it is `heir`'s from now on,
/// or leaves the list too.
pub fn remove_root(c: &Connection, id: i64, heir: Option<Option<i64>>) -> AppResult<()> {
    match heir {
        Some(heir) => c.execute("UPDATE media_packs SET root = ?2 WHERE root = ?1", params![id, heir])?,
        None => c.execute("UPDATE media_files SET left_out = 'folder' WHERE left_out IS NULL AND pack IN (SELECT id FROM media_packs WHERE root = ?1 AND origin = 'disk')", [id])?,
    };
    c.execute("DELETE FROM media_roots WHERE id = ?1", [id])?;
    Ok(())
}

/// Somebody does not want a title in the list, or wants it back: only what is
/// in no download. Gives how many files that were.
pub fn leave_out(c: &Connection, title: &str, out: bool) -> AppResult<usize> {
    let sql = if out {
        "UPDATE media_files SET left_out = 'user' WHERE title = ?1 AND left_out IS NULL AND pack IN (SELECT id FROM media_packs WHERE origin = 'disk')"
    } else {
        "UPDATE media_files SET left_out = NULL WHERE title = ?1 AND left_out = 'user'"
    };
    Ok(c.execute(sql, [title])?)
}

/// Somebody wanted its title again after the file itself was gone: it is one that
/// was deleted from now on, and no longer one that nobody wanted.
pub fn wanted_again(c: &Connection, file: &str, now: i64) -> AppResult<()> {
    c.execute("UPDATE media_files SET left_out = NULL, gone_at = COALESCE(gone_at, ?2) WHERE id = ?1", params![file, now])?;
    Ok(())
}

/// A file that was found and is not wanted: it is not asked about again.
pub fn unwanted(c: &Connection, file: &str) -> AppResult<()> {
    c.execute("UPDATE media_files SET left_out = 'user' WHERE id = ?1", [file])?;
    Ok(())
}

/// Nothing is left of it, not even a file that went.
pub fn is_empty(c: &Connection, id: &str) -> AppResult<bool> {
    Ok(c.query_row("SELECT NOT EXISTS (SELECT 1 FROM media_files WHERE title = ?1)", [id], |r| r.get(0))?)
}

pub fn drop_title(c: &Connection, id: &str) -> AppResult<()> {
    c.execute("DELETE FROM media_titles WHERE id = ?1", [id])?;
    Ok(())
}
