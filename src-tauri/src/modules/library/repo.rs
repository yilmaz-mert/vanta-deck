//! SQL for the library tables. Plain functions over a borrowed connection:
//! callers pick the thread (`Db::run`) and the transaction boundary.
//! No filesystem or network access here.

use rusqlite::{Connection, OptionalExtension, Row, params};

use std::collections::{HashMap, HashSet};

use super::copies::{self, Answer, Record, Session, Shelf, Standing, SteamTime};
use super::model::{
    ArtworkKind, Game, GameDetails, GameName, IgnoredPath, ImportReport, LibrarySettings, NewGame, Origin, PlayState, ScanRoot, SessionSource,
    Source, Store,
};
use super::mover::MoveError;
use super::news::PatchNote;
use super::origin::Installed;
use super::pcgw::{Controller, PcgwSummary, Support};
use super::steam;
use super::stores;
use super::tracker::Heartbeat;
use crate::core::error::{AppError, AppResult, ErrorCode};
use crate::core::event_bus::PlaySpan;
use crate::core::store_roots::steam_mark;
use crate::core::title::normalize_title;

const GAME_COLUMNS: &str = "id, title, exe_path, install_dir, launch_args, cover_path, hero_path, \
     logo_path, accent_color, steamgriddb_id, total_playtime_secs, last_played_at, is_favorite, \
     added_at, updated_at, steam_app_id, launch_via_steam, run_as_admin, notes, store, store_id, launch_via_store, play_state, play_state_at, origin, \
     art_looked_at IS NOT NULL";

fn game_from_row(row: &Row<'_>) -> rusqlite::Result<Game> {
    let steam_app_id: Option<u32> = row.get(15)?;
    let install_dir: String = row.get(3)?;
    let store = store_of(row.get::<_, Option<String>>(19)?.as_deref(), steam_app_id, &install_dir);
    let store_id = if store == Some(Store::Steam) { steam_app_id.map(|id| id.to_string()) } else { store.and(row.get(20)?) };
    Ok(Game {
        id: row.get(0)?,
        title: row.get(1)?,
        exe_path: row.get(2)?,
        install_dir,
        launch_args: row.get(4)?,
        cover_path: row.get(5)?,
        hero_path: row.get(6)?,
        logo_path: row.get(7)?,
        accent_color: row.get(8)?,
        steamgriddb_id: row.get(9)?,
        art_looked: row.get(25)?,
        total_playtime_secs: row.get(10)?,
        last_played_at: row.get(11)?,
        is_favorite: row.get(12)?,
        play_state: row.get::<_, Option<String>>(22)?.as_deref().and_then(PlayState::parse),
        play_state_at: row.get(23)?,
        added_at: row.get(13)?,
        updated_at: row.get(14)?,
        steam_app_id,
        launch_via_steam: row.get(16)?,
        store,
        store_id,
        launch_via_store: row.get(21)?,
        origin: row.get::<_, Option<String>>(24)?.as_deref().and_then(Origin::parse),
        copies: None,
        run_as_admin: row.get(17)?,
        notes: row.get(18)?,
    })
}

/// A record's store. Steam keeps its own columns: its games say so here too,
/// one badge for every store.
fn store_of(stored: Option<&str>, steam_app_id: Option<u32>, install_dir: &str) -> Option<Store> {
    let steam = || (steam_app_id.is_some() || steam::in_steam_library(install_dir)).then_some(Store::Steam);
    stored.and_then(Store::parse).or_else(steam)
}

/// The library as it is shown: games set aside ([`set_gone`]) are not in it.
pub fn list_games(conn: &Connection) -> AppResult<Vec<Game>> {
    games_where(conn, "gone_at IS NULL")
}

/// The game played last, by the rule of the tray widget (`lastGame` in
/// `src/features/tray/tray-view.ts`), but only one that was played: `playing`
/// (it runs now), else the newest last-played date, then the newest record.
pub fn last_game(conn: &Connection, playing: Option<&str>) -> AppResult<Option<GameName>> {
    let mut stmt = conn.prepare_cached(
        "SELECT id, title FROM games WHERE gone_at IS NULL AND (last_played_at IS NOT NULL OR id = ?1)
         ORDER BY id = ?1 DESC, last_played_at DESC, added_at DESC, title COLLATE NOCASE LIMIT 1",
    )?;
    Ok(stmt.query_row([playing], |r| Ok(GameName { id: r.get(0)?, title: r.get(1)? })).optional()?)
}

/// Records of games that are not on this PC any more.
pub fn games_aside(conn: &Connection) -> AppResult<Vec<Game>> {
    games_where(conn, "gone_at IS NOT NULL")
}

fn games_where(conn: &Connection, filter: &str) -> AppResult<Vec<Game>> {
    let mut stmt = conn.prepare_cached(&format!("SELECT {GAME_COLUMNS} FROM games WHERE {filter} ORDER BY title COLLATE NOCASE"))?;
    let mut games = stmt.query_map([], game_from_row)?.collect::<rusqlite::Result<Vec<_>>>()?;
    if !games.is_empty() {
        let shelf = copies_shelf(conn, None)?;
        games.iter_mut().for_each(|game| shelf.fill(game));
    }
    Ok(games)
}

/// Sets a record aside with its playtime and notes, or takes it out again
/// (`None`). `false`: it was that way already, or is not there any more.
pub fn set_gone(conn: &Connection, id: &str, at: Option<i64>) -> AppResult<bool> {
    let changed = conn.execute("UPDATE games SET gone_at = ?2 WHERE id = ?1 AND (gone_at IS NULL) <> (?2 IS NULL)", params![id, at])?;
    Ok(changed > 0)
}

pub fn find_game(conn: &Connection, id: &str) -> AppResult<Option<Game>> {
    let mut stmt = conn.prepare_cached(&format!("SELECT {GAME_COLUMNS} FROM games WHERE id = ?1"))?;
    let Some(mut game) = stmt.query_row([id], game_from_row).optional()? else { return Ok(None) };
    copies_shelf(conn, Some(id))?.fill(&mut game);
    Ok(Some(game))
}

/// Like [`find_game`] but a missing id is an error.
pub fn get_game(conn: &Connection, id: &str) -> AppResult<Game> {
    find_game(conn, id)?.ok_or_else(|| AppError::NotFound("Oyun".into()))
}

/// Lower-cased exe paths already in the library (for scan previews).
pub fn known_exe_paths(conn: &Connection) -> AppResult<Vec<String>> {
    let mut stmt = conn.prepare_cached("SELECT exe_path FROM games WHERE gone_at IS NULL")?;
    let paths = stmt.query_map([], |r| r.get::<_, String>(0))?.collect::<rusqlite::Result<Vec<_>>>()?;
    // Not SQLite's `lower`: it knows ASCII only, and the scan compares with Rust's.
    Ok(paths.into_iter().map(|path| path.to_lowercase()).collect())
}

/// Inserts every game whose exe is not in the library yet, in one transaction;
/// one that was set aside or removed comes back as it was ([`come_back`]).
/// Returns the ids of all of them alongside the counts.
pub fn insert_games(conn: &mut Connection, games: &[NewGame], now: i64) -> AppResult<(ImportReport, Vec<String>)> {
    let tx = conn.transaction()?;
    let mut ids = Vec::with_capacity(games.len());
    {
        let mut stmt = tx.prepare_cached(
            "INSERT INTO games (id, title, exe_path, install_dir, added_at, updated_at, launch_via_steam)
             VALUES (?1, ?2, ?3, ?4, ?5, ?5, ?6)
             ON CONFLICT(exe_path) DO UPDATE SET gone_at = NULL WHERE gone_at IS NOT NULL
             RETURNING id",
        )?;
        for game in games {
            let id = id_for(&tx, &game.exe_path, None, None)?;
            let via_steam = steam::in_steam_library(&game.install_dir);
            let row = params![id, game.title, game.exe_path, game.install_dir, now, via_steam];
            if let Some(added) = stmt.query_row(row, |r| r.get::<_, String>(0)).optional()? {
                if added == id {
                    come_back(&tx, &id)?;
                }
                ids.push(added);
            }
        }
    }
    tx.commit()?;
    let report = ImportReport { added: ids.len(), skipped: games.len() - ids.len() };
    Ok((report, ids))
}

/// A game a store lists, about to be inserted (Step 16 F1).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewStoreGame {
    pub game: NewGame,
    pub store: Store,
    pub store_id: String,
    /// Start it through its store at first.
    pub via_store: bool,
}

/// Inserts the picked store games in one transaction. A store game the
/// library has already is skipped (one set aside comes back, in the folder the
/// store names now); a game a folder scan added with the same `.exe` takes its
/// store instead of a second record.
/// Steam games keep their own columns. Returns the ids of the added and the
/// linked games alongside the counts.
pub fn insert_store_games(conn: &mut Connection, games: &[NewStoreGame], now: i64) -> AppResult<(ImportReport, Vec<String>)> {
    let tx = conn.transaction()?;
    let mut ids = Vec::with_capacity(games.len());
    {
        let mut existing = tx.prepare_cached(
            "SELECT id, gone_at IS NOT NULL, install_dir, exe_path FROM games
             WHERE (store = ?1 AND store_id = ?2) OR (?1 IS NULL AND steam_app_id = ?3)",
        )?;
        let mut back = tx.prepare_cached("UPDATE games SET gone_at = NULL WHERE id = ?1")?;
        // Nothing happens when another record has that `.exe`: it is the game now.
        let mut back_elsewhere = tx.prepare_cached("UPDATE OR IGNORE games SET gone_at = NULL, install_dir = ?2, exe_path = ?3 WHERE id = ?1")?;
        let mut insert = tx.prepare_cached(
            "INSERT INTO games (id, title, exe_path, install_dir, added_at, updated_at, launch_via_steam, steam_app_id, store, store_id, launch_via_store)
             VALUES (?1, ?2, ?3, ?4, ?5, ?5, ?6, ?7, ?8, ?9, ?10)
             ON CONFLICT(exe_path) DO UPDATE SET
                store = excluded.store, store_id = excluded.store_id, launch_via_store = excluded.launch_via_store,
                steam_app_id = coalesce(games.steam_app_id, excluded.steam_app_id), gone_at = NULL
             WHERE games.store IS NULL AND (excluded.store IS NOT NULL OR games.steam_app_id IS NULL OR games.gone_at IS NOT NULL)
             RETURNING id",
        )?;
        for new in games {
            let steam_id = (new.store == Store::Steam).then(|| new.store_id.parse::<u32>().ok()).flatten();
            let store = (new.store != Store::Steam).then(|| new.store.as_str());
            let found: Option<(String, bool, String, String)> =
                existing.query_row(params![store, new.store_id, steam_id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))).optional()?;
            if let Some((id, gone, install_dir, exe_path)) = found {
                if gone {
                    let changed = if stores::lies_in(&install_dir, &exe_path, &new.game.install_dir) {
                        back.execute([&id])?
                    } else {
                        back_elsewhere.execute(params![id, new.game.install_dir, new.game.exe_path])?
                    };
                    if changed > 0 {
                        ids.push(id);
                    }
                }
                continue;
            }
            let via_steam = new.store == Store::Steam && new.via_store;
            let via_store = new.store != Store::Steam && new.via_store;
            let store_id = store.map(|_| new.store_id.as_str());
            let id = id_for(&tx, &new.game.exe_path, steam_id, store.zip(store_id))?;
            let row = params![
                id,
                new.game.title,
                new.game.exe_path,
                new.game.install_dir,
                now,
                via_steam,
                steam_id,
                store,
                store_id,
                via_store
            ];
            if let Some(added) = insert.query_row(row, |r| r.get::<_, String>(0)).optional()? {
                if added == id {
                    come_back(&tx, &id)?;
                }
                ids.push(added);
            }
        }
    }
    tx.commit()?;
    let report = ImportReport { added: ids.len(), skipped: games.len() - ids.len() };
    Ok((report, ids))
}

/// The id a game about to be added gets: the one it had when it was removed
/// (the same `.exe`, Steam app or store game), else a new one.
fn id_for(tx: &Connection, exe_path: &str, steam_app: Option<u32>, store: Option<(&str, &str)>) -> AppResult<String> {
    let (store, store_id) = store.unzip();
    let kept = tx
        .prepare_cached(
            "SELECT id FROM kept_copies WHERE exe_path = ?1 OR steam_app_id = ?2 OR (source = ?3 AND store_id = ?4)
             ORDER BY coalesce(exe_path = ?1, 0) DESC, removed_at DESC, id LIMIT 1",
        )?
        .query_row(params![exe_path, steam_app, store, store_id], |r| r.get(0))
        .optional()?;
    Ok(kept.unwrap_or_else(|| uuid::Uuid::new_v4().to_string()))
}

/// The record just added under `id` takes back what was kept of the removed one
/// with that id: its hours, its notes and what else the user said about it.
/// When there was none, another copy with the same title that was removed, or
/// set aside because Windows uninstalled it, still gives its notes, its state
/// and its star; its hours wait for the user's answer (`copies`).
fn come_back(tx: &Connection, id: &str) -> AppResult<()> {
    let kept: Option<(Option<String>, Option<u32>)> =
        tx.query_row("SELECT source, steam_app_id FROM kept_copies WHERE id = ?1", [id], |r| Ok((r.get(0)?, r.get(1)?))).optional()?;
    let Some((source, app)) = kept else { return said_of_another(tx, id) };
    tx.execute(
        "UPDATE games SET notes = k.notes, launch_args = k.launch_args, play_state = k.play_state, play_state_at = k.play_state_at,
            is_favorite = k.is_favorite, run_as_admin = k.run_as_admin
         FROM kept_copies k WHERE games.id = ?1 AND k.id = ?1",
        [id],
    )?;
    // The copy it was then may be another one now: its sessions take that along.
    // One of Steam's without an app id says nothing yet.
    let mark = steam_mark(source.as_deref(), app, "").filter(|_| app.is_some() || source.as_deref() != Some("steam"));
    tx.execute(
        "INSERT INTO play_sessions (game_id, started_at, ended_at, duration_secs, source, steam_app)
         SELECT copy_id, started_at, ended_at, duration_secs, source, coalesce(steam_app, ?2) FROM kept_sessions WHERE copy_id = ?1",
        params![id, mark],
    )?;
    tx.execute(
        "UPDATE games SET (total_playtime_secs, last_played_at) =
            (SELECT coalesce(sum(duration_secs), 0), max(ended_at) FROM play_sessions WHERE game_id = ?1) WHERE id = ?1",
        [id],
    )?;
    tx.execute("DELETE FROM kept_copies WHERE id = ?1", [id])?;
    Ok(())
}

fn said_of_another(tx: &Connection, id: &str) -> AppResult<()> {
    let (title, app): (String, Option<u32>) = tx.query_row("SELECT title, steam_app_id FROM games WHERE id = ?1", [id], |r| Ok((r.get(0)?, r.get(1)?)))?;
    let key = copies::key(&title);
    if key.is_empty() {
        return Ok(());
    }
    let mut stmt = tx.prepare_cached(
        "SELECT id, title, steam_app_id, notes, play_state, play_state_at, is_favorite, removed_at AS left_at FROM kept_copies
            WHERE notes <> '' OR play_state IS NOT NULL OR is_favorite
         UNION ALL
         SELECT id, title, steam_app_id, notes, play_state, play_state_at, is_favorite, gone_at FROM games
            WHERE gone_at IS NOT NULL AND id <> ?1 AND (notes <> '' OR play_state IS NOT NULL OR is_favorite)
         ORDER BY left_at DESC, id",
    )?;
    let kept = stmt.query_map([id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?.collect::<rusqlite::Result<Vec<(String, String, Option<u32>)>>>()?;
    // Two different Steam apps are two games, whatever they are called.
    let same = kept.into_iter().find(|(_, title, other)| copies::key(title) == key && !matches!((app, other), (Some(a), Some(b)) if a != *b));
    if let Some((kept, ..)) = same {
        tx.execute(
            "UPDATE games SET notes = k.notes, play_state = k.play_state, play_state_at = k.play_state_at, is_favorite = k.is_favorite
             FROM (SELECT id, notes, play_state, play_state_at, is_favorite FROM kept_copies
                   UNION ALL SELECT id, notes, play_state, play_state_at, is_favorite FROM games WHERE gone_at IS NOT NULL) k
             WHERE games.id = ?1 AND k.id = ?2",
            [id, kept.as_str()],
        )?;
    }
    Ok(())
}

/// A game the library has from a folder scan turned out to be a store's:
/// it takes that store (and keeps starting from its `.exe`). `false`: it has
/// a store already, or another record is that store game.
pub fn link_store(conn: &Connection, id: &str, store: Store, store_id: &str) -> AppResult<bool> {
    let changed = conn.execute(
        "UPDATE games SET store = ?2, store_id = ?3
         WHERE id = ?1 AND store IS NULL AND gone_at IS NULL
           AND NOT EXISTS (SELECT 1 FROM games WHERE store = ?2 AND store_id = ?3)",
        params![id, store.as_str(), store_id],
    )?;
    Ok(changed > 0)
}

/// "<Mağaza> üzerinden başlat": Steam's own column for Steam games.
pub fn set_launch_via_store(conn: &Connection, id: &str, steam: bool, enabled: bool, now: i64) -> AppResult<Game> {
    let sql = if steam {
        "UPDATE games SET launch_via_steam = ?2, updated_at = ?3 WHERE id = ?1"
    } else {
        "UPDATE games SET launch_via_store = ?2, updated_at = ?3 WHERE id = ?1"
    };
    if conn.execute(sql, params![id, enabled, now])? == 0 {
        return Err(AppError::NotFound("Oyun".into()));
    }
    get_game(conn, id)
}

/// The user's edit, in the caller's transaction. A record that names another
/// folder now may be another Steam app or store game (or none): its sessions
/// first take along what its copy was until then.
pub fn update_details(tx: &Connection, id: &str, details: &GameDetails, now: i64) -> AppResult<Game> {
    let GameDetails { title, exe_path, install_dir, launch_args, launch_via_steam } = details;
    if let Some(copy) = copy_of(tx, id)?
        && copy.install_dir != *install_dir
        && let Some(mark) = steam_mark(copy.store.as_deref(), copy.steam_app_id, &copy.install_dir)
    {
        tx.execute("UPDATE play_sessions SET steam_app = ?2 WHERE game_id = ?1 AND steam_app IS NULL", params![id, mark])?;
    }
    let changed = tx
        .execute(
            // A game that moved may be another Steam app or store game (or none);
            // one with another name may be another SteamGridDB entry, and nobody
            // was asked for its pictures yet.
            "UPDATE games SET title = ?2, exe_path = ?3, install_dir = ?4, launch_args = ?5, updated_at = ?6,
                launch_via_steam = ?7, steam_app_id = CASE WHEN install_dir = ?4 THEN steam_app_id END,
                steamgriddb_id = CASE WHEN title = ?2 THEN steamgriddb_id END,
                art_looked_at = CASE WHEN title = ?2 THEN art_looked_at END,
                store = CASE WHEN install_dir = ?4 THEN store END, store_id = CASE WHEN install_dir = ?4 THEN store_id END,
                origin = CASE WHEN install_dir = ?4 THEN origin END
             WHERE id = ?1",
            params![id, title, exe_path, install_dir, launch_args, now, launch_via_steam],
        )
        .map_err(exe_taken)?;
    if changed == 0 {
        return Err(AppError::NotFound("Oyun".into()));
    }
    get_game(tx, id)
}

/// The columns that say which copy of a game a record is.
struct CopyColumns {
    store: Option<String>,
    steam_app_id: Option<u32>,
    install_dir: String,
    origin: Option<String>,
}

fn copy_of(conn: &Connection, id: &str) -> AppResult<Option<CopyColumns>> {
    let row = conn
        .query_row("SELECT store, steam_app_id, install_dir, origin FROM games WHERE id = ?1", [id], |r| {
            Ok(CopyColumns { store: r.get(0)?, steam_app_id: r.get(1)?, install_dir: r.get(2)?, origin: r.get(3)? })
        })
        .optional()?;
    Ok(row)
}

/// The game's folder was moved: both paths change together, and only while the
/// record still says what it said when the move began (`game`).
/// `store_launch_off` turns off starting through the store in the same update
/// (a move its store's record does not follow, `mover::store_record_left_behind`).
pub fn relocate_game(conn: &mut Connection, game: &Game, install_dir: &str, exe_path: &str, store_launch_off: bool, now: i64) -> AppResult<Game> {
    let tx = conn.transaction()?;
    let changed = tx
        .execute(
            "UPDATE games SET install_dir = ?2, exe_path = ?3, updated_at = ?4,
                launch_via_store = CASE WHEN ?7 THEN 0 ELSE launch_via_store END
             WHERE id = ?1 AND install_dir = ?5 AND exe_path = ?6",
            params![game.id, install_dir, exe_path, now, game.install_dir, game.exe_path, store_launch_off],
        )
        .map_err(exe_taken)?;
    if changed == 0 {
        return Err(MoveError::RecordChanged.into());
    }
    let moved = get_game(&tx, &game.id)?;
    tx.commit()?;
    Ok(moved)
}

/// `games.exe_path` is unique.
fn exe_taken(err: rusqlite::Error) -> AppError {
    match err {
        rusqlite::Error::SqliteFailure(e, _) if e.code == rusqlite::ErrorCode::ConstraintViolation => {
            AppError::Conflict("Bu çalıştırılabilir dosya başka bir oyuna ait".into())
        }
        other => other.into(),
    }
}

/// The launch arguments and notes (both validated by the caller); `None`
/// leaves that one as it is.
pub fn set_extras(conn: &Connection, id: &str, launch_args: Option<&str>, notes: Option<&str>, now: i64) -> AppResult<Game> {
    let changed = conn.execute(
        "UPDATE games SET launch_args = coalesce(?2, launch_args), notes = coalesce(?3, notes), updated_at = ?4 WHERE id = ?1",
        params![id, launch_args, notes, now],
    )?;
    if changed == 0 {
        return Err(AppError::NotFound("Oyun".into()));
    }
    get_game(conn, id)
}

pub fn set_favorite(conn: &Connection, id: &str, favorite: bool, now: i64) -> AppResult<Game> {
    let changed =
        conn.execute("UPDATE games SET is_favorite = ?2, updated_at = ?3 WHERE id = ?1", params![id, favorite, now])?;
    if changed == 0 {
        return Err(AppError::NotFound("Oyun".into()));
    }
    get_game(conn, id)
}

/// "Oynuyorum / Bitirdim / Bıraktım" or nothing. Setting the state it
/// already has keeps its date; `None` clears both.
pub fn set_play_state(conn: &Connection, id: &str, state: Option<PlayState>, now: i64) -> AppResult<Game> {
    let changed = conn.execute(
        "UPDATE games SET play_state = ?2, updated_at = ?3, \
         play_state_at = CASE WHEN ?2 IS NULL THEN NULL WHEN play_state IS ?2 THEN play_state_at ELSE ?3 END \
         WHERE id = ?1",
        params![id, state.map(PlayState::as_str), now],
    )?;
    if changed == 0 {
        return Err(AppError::NotFound("Oyun".into()));
    }
    get_game(conn, id)
}

pub fn set_run_as_admin(conn: &Connection, id: &str, enabled: bool, now: i64) -> AppResult<Game> {
    let changed =
        conn.execute("UPDATE games SET run_as_admin = ?2, updated_at = ?3 WHERE id = ?1", params![id, enabled, now])?;
    if changed == 0 {
        return Err(AppError::NotFound("Oyun".into()));
    }
    get_game(conn, id)
}

pub fn library_settings(conn: &Connection) -> AppResult<LibrarySettings> {
    let capture_external = conn
        .query_row("SELECT capture_external FROM library_settings WHERE id = 1", [], |r| r.get(0))
        .optional()?
        .unwrap_or(true);
    Ok(LibrarySettings { capture_external })
}

pub fn set_library_settings(conn: &Connection, settings: &LibrarySettings) -> AppResult<()> {
    conn.execute(
        "INSERT INTO library_settings (id, capture_external) VALUES (1, ?1)
         ON CONFLICT(id) DO UPDATE SET capture_external = excluded.capture_external",
        [settings.capture_external],
    )?;
    Ok(())
}

pub fn set_steam_app_id(conn: &Connection, id: &str, app_id: u32) -> AppResult<()> {
    conn.execute("UPDATE games SET steam_app_id = ?2 WHERE id = ?1", params![id, app_id])?;
    // What was answered about this copy stands under its Steam app from now on.
    let node = copies::steam_node(app_id);
    conn.execute(
        "INSERT OR IGNORE INTO copy_answers (a, b, same, answered_at)
         SELECT min(?2, other), max(?2, other), same, answered_at
           FROM (SELECT CASE WHEN a = ?1 THEN b ELSE a END AS other, same, answered_at FROM copy_answers WHERE a = ?1 OR b = ?1)
          WHERE other <> ?2",
        [id, &node],
    )?;
    conn.execute("DELETE FROM copy_answers WHERE a = ?1 OR b = ?1", [id])?;
    // A page looked up by name may have been missed or wrong; the id is certain.
    forget_pcgw(conn, id)
}

/// The finished downloads that were installed, the last one first. Read-only:
/// the table is `torrent`'s (`docs/ARCHITECTURE.md` §3.4).
pub fn installed_downloads(conn: &Connection) -> AppResult<Vec<Installed>> {
    let mut stmt = conn.prepare_cached(
        "SELECT name, install_dir FROM completed_torrents WHERE install_dir IS NOT NULL ORDER BY installed_at DESC, id DESC",
    )?;
    let installed = stmt.query_map([], |r| Ok(Installed { name: r.get(0)?, folder: r.get(1)? }))?.collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(installed)
}

/// Every game's folder. Games set aside are in it too: one of them may have
/// been the reason that a folder is shared.
pub fn game_folders(conn: &Connection) -> AppResult<Vec<String>> {
    let mut stmt = conn.prepare_cached("SELECT install_dir FROM games")?;
    let folders = stmt.query_map([], |r| r.get(0))?.collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(folders)
}

/// Who packed the game in `install_dir`, stored because the download that says
/// so may go later. `false`: it has a store or an origin, or is in another
/// folder by now.
pub fn set_origin(conn: &Connection, id: &str, install_dir: &str, origin: Origin) -> AppResult<bool> {
    let changed = conn.execute(
        "UPDATE games SET origin = ?3 WHERE id = ?1 AND install_dir = ?2 AND origin IS NULL AND store IS NULL AND steam_app_id IS NULL",
        params![id, install_dir, origin.as_str()],
    )?;
    Ok(changed > 0)
}

/// How [`set_artwork`] treats a slot that already holds an image.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SlotWrite {
    /// The user chose this image: replace whatever is there.
    Replace,
    /// Automatic lookup of the game called `title`: never overwrite an image
    /// that is already set, nor give one to a game that has another name by now.
    FillEmpty { title: String },
}

/// Result of [`set_artwork`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SlotOutcome {
    /// Written; carries the path it replaced (to delete the old file).
    Written { previous: Option<String> },
    /// `FillEmpty` found the slot taken, or the game renamed or removed;
    /// nothing changed.
    Kept,
}

/// Points one artwork slot at `path` (or clears it), atomically with the
/// emptiness check.
pub fn set_artwork(
    conn: &mut Connection,
    id: &str,
    kind: ArtworkKind,
    path: Option<&str>,
    mode: SlotWrite,
    now: i64,
) -> AppResult<SlotOutcome> {
    let tx = conn.transaction()?;
    let column = kind.column();
    let found: Option<(Option<String>, String)> = tx
        .query_row(&format!("SELECT {column}, title FROM games WHERE id = ?1"), [id], |r| Ok((r.get(0)?, r.get(1)?)))
        .optional()?;
    let previous = match (found, &mode) {
        (Some((None, now_called)), SlotWrite::FillEmpty { title }) if now_called == *title => None,
        (_, SlotWrite::FillEmpty { .. }) => return Ok(SlotOutcome::Kept),
        (Some((previous, _)), SlotWrite::Replace) => previous,
        (None, SlotWrite::Replace) => return Err(AppError::NotFound("Oyun".into())),
    };
    tx.execute(&format!("UPDATE games SET {column} = ?2, updated_at = ?3 WHERE id = ?1"), params![id, path, now])?;
    if mode == SlotWrite::Replace {
        // The user decided about this game's pictures: no lookup by itself later.
        tx.execute("UPDATE games SET art_looked_at = coalesce(art_looked_at, ?2) WHERE id = ?1", params![id, now])?;
    }
    tx.commit()?;
    Ok(SlotOutcome::Written { previous })
}

/// Points a slot at another file of the same picture. `false`: the slot no
/// longer holds `from` (changed or cleared meanwhile), nothing was written.
pub fn swap_artwork(conn: &Connection, id: &str, kind: ArtworkKind, from: &str, to: &str) -> AppResult<bool> {
    let column = kind.column();
    let changed = conn.execute(&format!("UPDATE games SET {column} = ?3 WHERE id = ?1 AND {column} = ?2"), params![id, from, to])?;
    Ok(changed > 0)
}

/// The pictures a game's tone is worked out from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToneSource {
    pub id: String,
    pub cover_path: Option<String>,
    pub hero_path: Option<String>,
}

pub fn tone_source(conn: &Connection, id: &str) -> AppResult<ToneSource> {
    conn.query_row("SELECT id, cover_path, hero_path FROM games WHERE id = ?1", [id], |r| {
        Ok(ToneSource { id: r.get(0)?, cover_path: r.get(1)?, hero_path: r.get(2)? })
    })
    .optional()?
    .ok_or_else(|| AppError::NotFound("Oyun".into()))
}

/// Games in the library whose tone an older `version` of the tone finder
/// worked out (or none yet). A game set aside waits until it is back.
pub fn untoned(conn: &Connection, version: i64) -> AppResult<Vec<ToneSource>> {
    let mut stmt =
        conn.prepare_cached("SELECT id, cover_path, hero_path FROM games WHERE gone_at IS NULL AND tone_version < ?1 ORDER BY title COLLATE NOCASE")?;
    let games = stmt
        .query_map([version], |r| Ok(ToneSource { id: r.get(0)?, cover_path: r.get(1)?, hero_path: r.get(2)? }))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(games)
}

/// Stores the tone worked out from `source`'s pictures. `false`: a picture
/// changed meanwhile (its own tone follows it), nothing was written.
pub fn set_tone(conn: &Connection, source: &ToneSource, tone: Option<&str>, version: i64) -> AppResult<bool> {
    let changed = conn.execute(
        "UPDATE games SET accent_color = ?4, tone_version = ?5 WHERE id = ?1 AND cover_path IS ?2 AND hero_path IS ?3",
        params![source.id, source.cover_path, source.hero_path, tone, version],
    )?;
    Ok(changed > 0)
}

pub fn set_steamgriddb_id(conn: &Connection, id: &str, sgdb_id: i64) -> AppResult<()> {
    conn.execute("UPDATE games SET steamgriddb_id = ?2 WHERE id = ?1", params![id, sgdb_id])?;
    Ok(())
}

/// The entry a lookup matched the game with, unless it has another name than
/// `title` by now (`false`).
pub fn match_steamgriddb_id(conn: &Connection, id: &str, title: &str, sgdb_id: i64) -> AppResult<bool> {
    let changed = conn.execute("UPDATE games SET steamgriddb_id = ?3 WHERE id = ?1 AND title = ?2", params![id, title, sgdb_id])?;
    Ok(changed > 0)
}

/// Every source of pictures has answered for the game called `title` (with or
/// without one). Not noted when it has another name by now: that one was not asked for.
pub fn set_art_looked(conn: &Connection, id: &str, title: &str, now: i64) -> AppResult<()> {
    conn.execute("UPDATE games SET art_looked_at = ?3 WHERE id = ?1 AND title = ?2", params![id, title, now])?;
    Ok(())
}

/// Games without any picture that no lookup has got an answer for yet.
pub fn never_looked_up(conn: &Connection) -> AppResult<Vec<String>> {
    let mut stmt = conn.prepare(
        "SELECT id FROM games WHERE gone_at IS NULL AND art_looked_at IS NULL
           AND cover_path IS NULL AND hero_path IS NULL AND logo_path IS NULL
         ORDER BY title COLLATE NOCASE",
    )?;
    let ids = stmt.query_map([], |r| r.get(0))?.collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(ids)
}

/// What happens to the time played and the user's own words in a record that is deleted.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Hours {
    /// The game was removed: the same one added again gets all of it back
    /// (`come_back`), another copy may get its hours.
    Keep,
    /// It never was a game.
    Forget,
}

/// The desktop shortcut made for a game: where its file was put.
pub fn shortcut_path(conn: &Connection, id: &str) -> AppResult<Option<String>> {
    let mut stmt = conn.prepare_cached("SELECT path FROM game_shortcuts WHERE game_id = ?1")?;
    Ok(stmt.query_row([id], |r| r.get(0)).optional()?)
}

/// `None`: there is none any more.
pub fn set_shortcut_path(conn: &Connection, id: &str, path: Option<&str>) -> AppResult<()> {
    match path {
        Some(path) => conn.execute(
            "INSERT INTO game_shortcuts (game_id, path) VALUES (?1, ?2) ON CONFLICT(game_id) DO UPDATE SET path = excluded.path",
            params![id, path],
        )?,
        None => conn.execute("DELETE FROM game_shortcuts WHERE game_id = ?1", [id])?,
    };
    Ok(())
}

/// Less than this is not worth asking about later.
const KEPT_FROM_SECS: i64 = 60;

/// Deletes the record (sessions cascade), in the caller's transaction, and
/// keeps its hours, notes and settings or not. Never touches the game's files.
pub fn remove_game(tx: &Connection, id: &str, hours: Hours, now: i64) -> AppResult<Game> {
    let game = get_game(tx, id)?;
    let copy = copy_of(tx, id)?.ok_or_else(|| AppError::NotFound("Oyun".into()))?;
    let steam_app = if game.store == Some(Store::Steam) { copy.steam_app_id } else { None };
    if hours == Hours::Keep && (has_own_words(tx, id)? || worth_keeping(tx, id, steam_app)?) {
        let source = game.store.map(|s| s.as_str().to_owned()).or(copy.origin);
        tx.execute(
            "INSERT INTO kept_copies (id, title, source, steam_app_id, removed_at, exe_path, store_id, notes, launch_args,
                play_state, play_state_at, is_favorite, run_as_admin)
             SELECT id, title, ?2, ?3, ?4, exe_path, store_id, notes, launch_args, play_state, play_state_at, is_favorite, run_as_admin
             FROM games WHERE id = ?1",
            params![id, source, steam_app, now],
        )?;
        tx.execute(&format!("INSERT INTO kept_sessions (copy_id, started_at, ended_at, duration_secs, source, steam_app) {ENDED_SESSIONS}"), [id])?;
    }
    tx.execute("DELETE FROM games WHERE id = ?1", [id])?;
    forget_copy(tx, id, steam_app)?;
    Ok(game)
}

/// The sessions of one game with their end and length. One that was never
/// closed (its last write failed) ends where it was last seen; one never seen is none.
const ENDED_SESSIONS: &str = "SELECT game_id, started_at, coalesce(ended_at, last_seen_at), \
     coalesce(duration_secs, coalesce(ended_at, last_seen_at) - started_at), source, steam_app \
     FROM play_sessions WHERE game_id = ?1 AND coalesce(ended_at, last_seen_at) IS NOT NULL";

/// The user wrote or chose something for this game.
fn has_own_words(tx: &Connection, id: &str) -> AppResult<bool> {
    let sql = "SELECT notes <> '' OR launch_args <> '' OR play_state IS NOT NULL OR is_favorite OR run_as_admin FROM games WHERE id = ?1";
    Ok(tx.query_row(sql, [id], |r| r.get(0))?)
}

fn worth_keeping(tx: &Connection, id: &str, steam_app: Option<u32>) -> AppResult<bool> {
    let counted_by_steam: bool = tx.query_row("SELECT EXISTS(SELECT 1 FROM steam_playtime WHERE app_id = ?1)", [steam_app], |r| r.get(0))?;
    if counted_by_steam {
        return Ok(true);
    }
    let mut stmt = tx.prepare_cached(ENDED_SESSIONS)?;
    let secs = stmt.query_map([id], |r| r.get::<_, i64>(3))?.collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(secs.into_iter().fold(0, i64::saturating_add) >= KEPT_FROM_SECS)
}

/// The answers about a copy, and Steam's own time for it, go with its last record.
fn forget_copy(tx: &Connection, id: &str, steam_app: Option<u32>) -> AppResult<()> {
    let (node, left): (String, bool) = match steam_app {
        Some(app) => (
            copies::steam_node(app),
            tx.query_row(
                "SELECT EXISTS(SELECT 1 FROM games WHERE store IS NULL AND steam_app_id = ?1)
                     OR EXISTS(SELECT 1 FROM kept_copies WHERE steam_app_id = ?1)",
                [app],
                |r| r.get(0),
            )?,
        ),
        None => (id.to_owned(), tx.query_row("SELECT EXISTS(SELECT 1 FROM kept_copies WHERE id = ?1)", [id], |r| r.get(0))?),
    };
    if !left {
        tx.execute("DELETE FROM copy_answers WHERE a = ?1 OR b = ?1", [node])?;
        tx.execute("DELETE FROM steam_playtime WHERE app_id = ?1", [steam_app])?;
    }
    Ok(())
}

// ── Copies of one game (`library::copies`) ───────────────────────────────

/// Every copy with the user's answers and Steam's numbers, ready to fill any
/// game, or only the one with the id `only`. Sessions are read just for copies
/// that may have another one or that Steam counts.
pub fn copies_shelf(conn: &Connection, only: Option<&str>) -> AppResult<Shelf> {
    let mut shelf = Shelf::new(copy_records(conn)?, &shared_sessions(conn)?, &copy_answers(conn)?, steam_shown(conn)?);
    for (id, standing) in shelf.wanted(only) {
        let sessions = sessions_of(conn, &id, standing)?;
        shelf.add_sessions(id, sessions);
    }
    Ok(shelf)
}

/// Listed games, games set aside and removed ones: the hours of all of them count.
fn copy_records(conn: &Connection) -> AppResult<Vec<Record>> {
    let mut games = conn.prepare_cached(
        "SELECT g.id, g.title, g.store, g.steam_app_id, g.install_dir, g.origin, g.gone_at IS NOT NULL, n.title_key, n.steam_app_id
         FROM games g LEFT JOIN game_news_cache n ON n.game_id = g.id ORDER BY g.title COLLATE NOCASE, g.id",
    )?;
    let mut records = games
        .query_map([], |r| {
            let title: String = r.get(1)?;
            let app: Option<u32> = r.get(3)?;
            let store = store_of(r.get::<_, Option<String>>(2)?.as_deref(), app, &r.get::<_, String>(4)?);
            let origin = r.get::<_, Option<String>>(5)?.as_deref().and_then(Origin::parse);
            // Looked up for this title, not for an earlier one.
            let hint = r.get::<_, Option<String>>(7)?.filter(|key| *key == normalize_title(&title)).and(r.get(8)?);
            Ok(Record {
                id: r.get(0)?,
                title,
                source: Source::of(store, origin),
                app: app.filter(|_| store == Some(Store::Steam)),
                hint,
                standing: if r.get(6)? { Standing::Aside } else { Standing::Listed },
            })
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let mut kept = conn.prepare_cached("SELECT id, title, source, steam_app_id FROM kept_copies ORDER BY removed_at DESC, id")?;
    let kept = kept.query_map([], |r| {
        let source = r.get::<_, Option<String>>(2)?.map_or(Source::Other, |s| Source::parse(&s));
        Ok(Record { id: r.get(0)?, title: r.get(1)?, source, app: r.get(3)?, hint: None, standing: Standing::Kept })
    })?;
    for record in kept {
        records.push(record?);
    }
    Ok(records)
}

/// Copies of which one has a session from Drive that this PC recorded in the
/// other. The end is asked too: two games found running when Vanta Deck
/// opens start in the same second.
fn shared_sessions(conn: &Connection) -> AppResult<Vec<(String, String)>> {
    let spans = |sql: &str| -> AppResult<Vec<(String, (i64, i64))>> {
        let mut stmt = conn.prepare_cached(sql)?;
        let rows = stmt.query_map([], |r| Ok((r.get(0)?, (r.get(1)?, r.get(2)?))))?.collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows)
    };
    let mut from_drive: HashMap<(i64, i64), Vec<String>> = HashMap::new();
    for (id, span) in spans(
        "SELECT game_id, started_at, ended_at FROM play_sessions WHERE source = 'cloud' AND ended_at IS NOT NULL
         UNION ALL SELECT copy_id, started_at, ended_at FROM kept_sessions WHERE source = 'cloud'",
    )? {
        from_drive.entry(span).or_default().push(id);
    }
    if from_drive.is_empty() {
        return Ok(Vec::new());
    }
    let mut shared = HashSet::new();
    for (id, span) in spans(
        "SELECT game_id, started_at, ended_at FROM play_sessions WHERE source <> 'cloud' AND ended_at IS NOT NULL
         UNION ALL SELECT copy_id, started_at, ended_at FROM kept_sessions WHERE source <> 'cloud'",
    )? {
        let others = from_drive.get(&span).into_iter().flatten().filter(|other| **other != id);
        shared.extend(others.map(|other| (other.clone(), id.clone())));
    }
    Ok(shared.into_iter().collect())
}

fn copy_answers(conn: &Connection) -> AppResult<Vec<Answer>> {
    let mut stmt = conn.prepare_cached("SELECT a, b, same FROM copy_answers ORDER BY a, b")?;
    let answers = stmt.query_map([], |r| Ok(Answer { a: r.get(0)?, b: r.get(1)?, same: r.get(2)? }))?.collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(answers)
}

/// The user's answer on a game's page, in the caller's transaction: are the
/// copies in `others` (nodes its [`GameCopies`](super::model::GameCopies)
/// listed) the same game? The last answer about two copies counts.
pub fn answer_copies(tx: &Connection, id: &str, others: &[String], same: bool, now: i64) -> AppResult<()> {
    get_game(tx, id)?;
    let answers = copies_shelf(tx, Some(id))?
        .answer(id, others, same)
        .ok_or_else(|| AppError::InvalidCoded { message: "Bu oyunun kopyaları bu arada değişti".into(), code: ErrorCode::new("library.copiesChanged") })?;
    let mut stmt = tx.prepare_cached(
        "INSERT INTO copy_answers (a, b, same, answered_at) VALUES (?1, ?2, ?3, ?4)
         ON CONFLICT(a, b) DO UPDATE SET same = excluded.same, answered_at = excluded.answered_at",
    )?;
    for answer in &answers {
        stmt.execute(params![answer.a, answer.b, answer.same, now])?;
    }
    Ok(())
}

fn sessions_of(conn: &Connection, id: &str, standing: Standing) -> AppResult<Vec<Session>> {
    let mut stmt = conn.prepare_cached(match standing {
        Standing::Kept => "SELECT started_at, duration_secs, 0, source = 'cloud', steam_app FROM kept_sessions WHERE copy_id = ?1",
        Standing::Listed | Standing::Aside => {
            "SELECT started_at, coalesce(duration_secs, 0), ended_at IS NULL, source = 'cloud', steam_app FROM play_sessions WHERE game_id = ?1"
        }
    })?;
    let sessions = stmt
        .query_map([id], |r| Ok(Session { started_at: r.get(0)?, secs: r.get(1)?, open: r.get(2)?, cloud: r.get(3)?, mark: r.get(4)? }))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(sessions)
}

// ── Steam's own playtime (`steam_playtime`) ──────────────────────────────

fn steam_times(conn: &Connection) -> AppResult<HashMap<u32, SteamTime>> {
    let mut stmt = conn.prepare_cached("SELECT app_id, secs, own_secs FROM steam_playtime")?;
    let times = stmt
        .query_map([], |r| Ok((r.get(0)?, SteamTime { secs: r.get(1)?, own_secs: r.get(2)? })))?
        .collect::<rusqlite::Result<HashMap<_, _>>>()?;
    Ok(times)
}

/// Per app, Steam's number with what we recorded since on top.
fn steam_shown(conn: &Connection) -> AppResult<HashMap<u32, i64>> {
    let times = steam_times(conn)?;
    if times.is_empty() {
        return Ok(HashMap::new());
    }
    let ours = recorded_while_steam_counted(conn, false)?;
    Ok(times.into_iter().map(|(app, time)| (app, time.shown(ours.get(&app).copied().unwrap_or(0)))).collect())
}

/// Per Steam app, the time this PC recorded itself while that app counted it
/// too, over every copy there is or was. `running`: with the sessions that
/// still run, as far as their last heartbeat.
fn recorded_while_steam_counted(conn: &Connection, running: bool) -> AppResult<HashMap<u32, i64>> {
    let mut stmt = conn.prepare_cached(
        "SELECT s.steam_app, g.store, g.steam_app_id, g.install_dir, SUM(coalesce(s.duration_secs, s.last_seen_at - s.started_at, 0))
             FROM play_sessions s JOIN games g ON g.id = s.game_id
             WHERE s.source <> 'cloud' AND (?1 OR s.ended_at IS NOT NULL) GROUP BY s.game_id, s.steam_app
         UNION ALL
         SELECT s.steam_app, k.source, k.steam_app_id, '', SUM(s.duration_secs)
             FROM kept_sessions s JOIN kept_copies k ON k.id = s.copy_id
             WHERE s.source <> 'cloud' GROUP BY s.copy_id, s.steam_app",
    )?;
    let mut sums: HashMap<u32, i64> = HashMap::new();
    let rows = stmt.query_map([running], |r| {
        let own: Option<u32> = r.get(0)?;
        let mark = match own {
            Some(mark) => Some(mark),
            None => steam_mark(r.get::<_, Option<String>>(1)?.as_deref(), r.get(2)?, &r.get::<_, String>(3)?),
        };
        Ok((mark, r.get::<_, i64>(4)?))
    })?;
    for row in rows {
        if let (Some(app @ 1..), secs) = row? {
            let sum = sums.entry(app).or_default();
            *sum = sum.saturating_add(secs);
        }
    }
    Ok(sums)
}

/// The Steam apps some copy has: listed, set aside or removed with its hours kept.
pub fn steam_apps(conn: &Connection) -> AppResult<HashSet<u32>> {
    let mut stmt = conn.prepare_cached(
        "SELECT steam_app_id FROM games WHERE store IS NULL AND steam_app_id IS NOT NULL
         UNION SELECT steam_app_id FROM kept_copies WHERE steam_app_id IS NOT NULL",
    )?;
    let apps = stmt.query_map([], |r| r.get(0))?.collect::<rusqlite::Result<HashSet<_>>>()?;
    Ok(apps)
}

/// Takes what Steam's own files say, in minutes per app, in the caller's
/// transaction. A number only rises: after Steam is installed anew its files
/// are nearly empty for a while. Returns whether one did.
pub fn set_steam_minutes(tx: &Connection, minutes: &HashMap<u32, u64>) -> AppResult<bool> {
    let (apps, before, ours) = (steam_apps(tx)?, steam_times(tx)?, recorded_while_steam_counted(tx, true)?);
    let mut changed = false;
    for app in &apps {
        let secs = minutes.get(app).map_or(0, |m| i64::try_from(m.saturating_mul(60)).unwrap_or(i64::MAX));
        if let Some(now) = SteamTime::raised(before.get(app).copied(), secs, ours.get(app).copied().unwrap_or(0)) {
            tx.execute(
                "INSERT INTO steam_playtime (app_id, secs, own_secs) VALUES (?1, ?2, ?3)
                 ON CONFLICT(app_id) DO UPDATE SET secs = excluded.secs, own_secs = excluded.own_secs",
                params![app, now.secs, now.own_secs],
            )?;
            changed = true;
        }
    }
    for app in before.keys().filter(|app| !apps.contains(app)) {
        tx.execute("DELETE FROM steam_playtime WHERE app_id = ?1", [app])?;
    }
    Ok(changed)
}

/// The Steam accounts whose time the user wants to count; none at first.
pub fn steam_accounts(conn: &Connection) -> AppResult<Vec<u32>> {
    let json: Option<String> = conn.query_row("SELECT steam_accounts_json FROM library_settings WHERE id = 1", [], |r| r.get(0)).optional()?;
    // An unreadable choice is none: nothing is counted that was not picked.
    Ok(json.and_then(|json| serde_json::from_str(&json).ok()).unwrap_or_default())
}

/// Stores the picked accounts, in the caller's transaction. Returns whether it
/// is another choice.
///
/// Once an account is out, Steam's numbers so far say too much, and the next
/// look starts from nothing. Accounts that only came on top raise them like any
/// other rise ([`SteamTime::raised`]), so our time that Steam never counted stays.
pub fn set_steam_accounts(tx: &Connection, accounts: &[u32]) -> AppResult<bool> {
    let mut accounts = accounts.to_vec();
    accounts.sort_unstable();
    accounts.dedup();
    let before = steam_accounts(tx)?;
    if accounts == before {
        return Ok(false);
    }
    let json = serde_json::to_string(&accounts).map_err(|e| AppError::InvalidInput(e.to_string()))?;
    tx.execute(
        "INSERT INTO library_settings (id, steam_accounts_json) VALUES (1, ?1)
         ON CONFLICT(id) DO UPDATE SET steam_accounts_json = excluded.steam_accounts_json",
        [json],
    )?;
    if before.is_empty() || before.iter().any(|id| !accounts.contains(id)) {
        tx.execute("DELETE FROM steam_playtime", [])?;
    }
    Ok(true)
}

/// Opens a session row; returns its id.
pub fn start_session(conn: &Connection, game_id: &str, started_at: i64, source: SessionSource) -> AppResult<i64> {
    conn.execute(
        "INSERT INTO play_sessions (game_id, started_at, last_seen_at, source) VALUES (?1, ?2, ?2, ?3)",
        params![game_id, started_at, source.as_str()],
    )?;
    Ok(conn.last_insert_rowid())
}

/// Adds finished sessions played elsewhere (Cloud Save found them on Drive)
/// that this game lacks, by start, and their time to its total, in one
/// transaction; returns how many rows changed. Of a start the game has already
/// only the word about Steam is taken, when the session came from Drive without
/// one: the same sessions delivered twice add nothing.
pub fn import_sessions(conn: &mut Connection, game_id: &str, sessions: &[PlaySpan]) -> AppResult<usize> {
    let tx = conn.transaction()?;
    let exists: bool = tx.query_row("SELECT EXISTS(SELECT 1 FROM games WHERE id = ?1)", [game_id], |r| r.get(0))?;
    if !exists {
        return Ok(0);
    }
    let (mut added, mut learned, mut secs, mut last) = (0usize, 0usize, 0i64, 0i64);
    {
        let mut has = tx.prepare_cached("SELECT EXISTS(SELECT 1 FROM play_sessions WHERE game_id = ?1 AND started_at = ?2)")?;
        let mut insert = tx.prepare_cached(
            "INSERT INTO play_sessions (game_id, started_at, ended_at, duration_secs, source, steam_app) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        )?;
        let mut learn = tx.prepare_cached(
            "UPDATE play_sessions SET steam_app = ?3 WHERE game_id = ?1 AND started_at = ?2 AND source = 'cloud' AND steam_app IS NULL AND ?3 IS NOT NULL",
        )?;
        for s in sessions {
            if s.duration_secs < 0 || s.ended_at < s.started_at {
                continue;
            }
            if has.query_row(params![game_id, s.started_at], |r| r.get::<_, bool>(0))? {
                learned += learn.execute(params![game_id, s.started_at, s.steam_app])?;
                continue;
            }
            insert.execute(params![game_id, s.started_at, s.ended_at, s.duration_secs, SessionSource::Cloud.as_str(), s.steam_app])?;
            added += 1;
            secs = secs.saturating_add(s.duration_secs);
            last = last.max(s.ended_at);
        }
    }
    if added > 0 {
        tx.execute(
            "UPDATE games SET total_playtime_secs = total_playtime_secs + ?2, last_played_at = max(coalesce(last_played_at, 0), ?3) WHERE id = ?1",
            params![game_id, secs, last],
        )?;
    }
    tx.commit()?;
    Ok(added + learned)
}

/// Takes a last-played date another program knows, when it is newer than ours
/// by more than a minute: both saw the same session end, and our own end
/// stands. A date in the future (`now`) is none. Returns whether it was taken.
pub fn raise_last_played(conn: &Connection, id: &str, at: i64, now: i64) -> AppResult<bool> {
    let changed = conn.execute(
        "UPDATE games SET last_played_at = ?2 WHERE id = ?1 AND ?2 > coalesce(last_played_at, 0) + 60 AND ?2 <= ?3",
        params![id, at, now],
    )?;
    Ok(changed > 0)
}

/// Removes a session that never really started (the launch failed).
pub fn delete_session(conn: &Connection, session_id: i64) -> AppResult<()> {
    conn.execute("DELETE FROM play_sessions WHERE id = ?1 AND ended_at IS NULL", [session_id])?;
    Ok(())
}

/// Marks an open session as waiting for its game to appear (Steam launches):
/// if the app quits meanwhile, recovery drops it.
pub fn await_session(conn: &Connection, session_id: i64) -> AppResult<()> {
    conn.execute("UPDATE play_sessions SET last_seen_at = NULL WHERE id = ?1", [session_id])?;
    Ok(())
}

/// The awaited game appeared: the session starts now.
pub fn session_appeared(conn: &Connection, session_id: i64, at: i64) -> AppResult<()> {
    conn.execute(
        "UPDATE play_sessions SET started_at = ?2, last_seen_at = ?2 WHERE id = ?1 AND ended_at IS NULL",
        params![session_id, at],
    )?;
    Ok(())
}

/// Records how far running sessions are: when each was last alive and how long
/// it has been played.
pub fn touch_sessions(conn: &mut Connection, seen: &[Heartbeat]) -> AppResult<()> {
    let tx = conn.transaction()?;
    {
        let mut stmt = tx.prepare_cached(
            "UPDATE play_sessions SET last_seen_at = max(coalesce(last_seen_at, 0), ?2), duration_secs = ?3 WHERE id = ?1 AND ended_at IS NULL",
        )?;
        for Heartbeat { session_id, last_seen_at, played_secs } in seen {
            stmt.execute(params![session_id, last_seen_at, i64::try_from(*played_secs).unwrap_or(i64::MAX)])?;
        }
    }
    tx.commit()?;
    Ok(())
}

/// Closes a session and folds its duration into the game's totals, atomically
/// and once: a session that is closed already (recovered, finished before)
/// changes nothing, so its time is never counted twice. A game removed
/// mid-session simply has nothing left to update.
pub fn finish_session(conn: &mut Connection, session_id: i64, ended_at: i64, duration_secs: u64) -> AppResult<()> {
    let duration = i64::try_from(duration_secs).unwrap_or(i64::MAX);
    let tx = conn.transaction()?;
    let closed = tx.execute(
        "UPDATE play_sessions SET ended_at = ?2, duration_secs = ?3 WHERE id = ?1 AND ended_at IS NULL",
        params![session_id, ended_at, duration],
    )?;
    if closed == 1 {
        tx.execute(
            "UPDATE games SET total_playtime_secs = total_playtime_secs + ?2, last_played_at = ?3, updated_at = ?3
             WHERE id = (SELECT game_id FROM play_sessions WHERE id = ?1)",
            params![session_id, duration, ended_at],
        )?;
    }
    tx.commit()?;
    Ok(())
}

/// Closes sessions a previous run left open (app quit or crashed while a game
/// ran): each ends at its last heartbeat and counts what had been played by
/// then. Returns how many were recovered.
pub fn recover_open_sessions(conn: &mut Connection) -> AppResult<usize> {
    // Still waiting for Steam when the app quit: nothing was played.
    conn.execute("DELETE FROM play_sessions WHERE ended_at IS NULL AND last_seen_at IS NULL", [])?;
    let open: Vec<(i64, i64, i64)> = {
        // Left open by an earlier version, or before the first heartbeat: up to when it was last seen.
        let mut stmt = conn.prepare(
            "SELECT id, max(last_seen_at, started_at), coalesce(duration_secs, last_seen_at - started_at) FROM play_sessions WHERE ended_at IS NULL",
        )?;
        stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?.collect::<rusqlite::Result<Vec<_>>>()?
    };
    for (session_id, ended_at, played) in &open {
        finish_session(conn, *session_id, *ended_at, u64::try_from(*played).unwrap_or(0))?;
    }
    Ok(open.len())
}

pub fn list_scan_roots(conn: &Connection) -> AppResult<Vec<ScanRoot>> {
    let mut stmt = conn.prepare_cached("SELECT id, path, added_at FROM scan_roots ORDER BY added_at DESC, id DESC")?;
    let roots = stmt
        .query_map([], |r| Ok(ScanRoot { id: r.get(0)?, path: r.get(1)?, added_at: r.get(2)? }))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(roots)
}

/// Remembers a scanned folder. Re-adding an existing path is a no-op.
pub fn add_scan_root(conn: &Connection, path: &str, now: i64) -> AppResult<()> {
    conn.execute(
        "INSERT INTO scan_roots (path, added_at) VALUES (?1, ?2) ON CONFLICT(path) DO NOTHING",
        params![path, now],
    )?;
    Ok(())
}

/// Forgets a scanned folder (its record only, never anything on the disk) and
/// returns the ones that are left. Gone already is fine: the list says so.
pub fn remove_scan_root(conn: &Connection, id: i64) -> AppResult<Vec<ScanRoot>> {
    conn.execute("DELETE FROM scan_roots WHERE id = ?1", [id])?;
    list_scan_roots(conn)
}

// ── Folders that are not games ───────────────────────────────────────────

pub fn list_ignored_paths(conn: &Connection) -> AppResult<Vec<IgnoredPath>> {
    let mut stmt = conn.prepare_cached("SELECT id, path, added_at FROM library_ignored_paths ORDER BY added_at DESC, id DESC")?;
    let paths = stmt
        .query_map([], |r| Ok(IgnoredPath { id: r.get(0)?, path: r.get(1)?, added_at: r.get(2)? }))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(paths)
}

/// Hides a folder from scans. Hiding it twice is a no-op.
pub fn add_ignored_path(conn: &Connection, path: &str, now: i64) -> AppResult<()> {
    conn.execute(
        "INSERT INTO library_ignored_paths (path, added_at) VALUES (?1, ?2) ON CONFLICT(path) DO NOTHING",
        params![path, now],
    )?;
    Ok(())
}

/// Scans may offer the folder again. Returns the ones still hidden.
pub fn remove_ignored_path(conn: &Connection, id: i64) -> AppResult<Vec<IgnoredPath>> {
    conn.execute("DELETE FROM library_ignored_paths WHERE id = ?1", [id])?;
    list_ignored_paths(conn)
}

// ── Patch notes cache ────────────────────────────────────────────────────

/// One game's row of `game_news_cache`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewsCache {
    pub title_key: String,
    pub app_id: Option<u32>,
    pub items: Vec<PatchNote>,
    pub fetched_at: i64,
}

pub fn news_cache(c: &Connection, game_id: &str) -> AppResult<Option<NewsCache>> {
    let row = c
        .query_row(
            "SELECT title_key, steam_app_id, items_json, fetched_at FROM game_news_cache WHERE game_id = ?1",
            [game_id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get::<_, String>(2)?, r.get(3)?)),
        )
        .optional()?;
    // An unreadable row is only a cache miss.
    Ok(row.and_then(|(title_key, app_id, json, fetched_at)| {
        let items = serde_json::from_str(&json).ok()?;
        Some(NewsCache { title_key, app_id, items, fetched_at })
    }))
}

/// Does nothing if the game was removed meanwhile.
pub fn save_news_cache(c: &Connection, game_id: &str, cache: &NewsCache) -> AppResult<()> {
    let json = serde_json::to_string(&cache.items).map_err(|e| AppError::InvalidInput(e.to_string()))?;
    c.execute(
        "INSERT OR REPLACE INTO game_news_cache (game_id, title_key, steam_app_id, items_json, fetched_at)
         SELECT ?1, ?2, ?3, ?4, ?5 WHERE EXISTS (SELECT 1 FROM games WHERE id = ?1)",
        rusqlite::params![game_id, cache.title_key, cache.app_id, json, cache.fetched_at],
    )?;
    Ok(())
}

// ── PCGamingWiki cache ───────────────────────────────────────────────────

pub fn pcgw_cache(c: &Connection, game_id: &str) -> AppResult<Option<PcgwSummary>> {
    let row = c
        .query_row(
            "SELECT page_title, page_url, engine, ultrawide, high_fps, hdr, controller, status = 'found', checked_at
             FROM game_pcgw_cache WHERE game_id = ?1",
            [game_id],
            |r| {
                let support = |i: usize| -> rusqlite::Result<Support> { Ok(Support::from_stored(r.get::<_, Option<String>>(i)?.as_deref())) };
                Ok(PcgwSummary {
                    page_title: r.get(0)?,
                    page_url: r.get(1)?,
                    engine: r.get(2)?,
                    ultrawide: support(3)?,
                    high_fps: support(4)?,
                    hdr: support(5)?,
                    controller: Controller::from_stored(r.get::<_, Option<String>>(6)?.as_deref()),
                    found: r.get(7)?,
                    checked_at: r.get(8)?,
                })
            },
        )
        .optional()?;
    Ok(row)
}

/// Does nothing if the game was removed meanwhile.
pub fn save_pcgw_cache(c: &Connection, game_id: &str, s: &PcgwSummary) -> AppResult<()> {
    c.execute(
        "INSERT OR REPLACE INTO game_pcgw_cache
            (game_id, page_title, page_url, engine, ultrawide, high_fps, hdr, controller, status, checked_at)
         SELECT ?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10 WHERE EXISTS (SELECT 1 FROM games WHERE id = ?1)",
        params![
            game_id,
            s.page_title,
            s.page_url,
            s.engine,
            s.ultrawide.as_str(),
            s.high_fps.as_str(),
            s.hdr.as_str(),
            s.controller.as_str(),
            if s.found { "found" } else { "not_found" },
            s.checked_at,
        ],
    )?;
    Ok(())
}

/// The game may be another one now (renamed, moved, its app id found).
pub fn forget_pcgw(c: &Connection, game_id: &str) -> AppResult<()> {
    c.execute("DELETE FROM game_pcgw_cache WHERE game_id = ?1", [game_id])?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::db::Db;

    fn new_game(title: &str, exe: &str) -> NewGame {
        NewGame { title: title.into(), exe_path: exe.into(), install_dir: "C:\\Games".into() }
    }

    fn beat(session_id: i64, last_seen_at: i64, played_secs: u64) -> Heartbeat {
        Heartbeat { session_id, last_seen_at, played_secs }
    }

    #[test]
    fn another_programs_date_counts_only_when_it_is_newer() -> AppResult<()> {
        let db = Db::open_in_memory()?;
        db.run_blocking(|c| {
            let (_, ids) = insert_games(c, &[new_game("Hades", "C:\\Games\\Hades.exe")], 10)?;
            let id = &ids[0];
            assert!(raise_last_played(c, id, 5_000, 20_000)?, "nothing known yet");
            assert_eq!(get_game(c, id)?.last_played_at, Some(5_000));
            for (at, why) in [(4_000, "older"), (5_004, "the same end, a few seconds apart"), (20_001, "in the future")] {
                assert!(!raise_last_played(c, id, at, 20_000)?, "{why}");
            }
            assert!(raise_last_played(c, id, 9_000, 20_000)?);
            let game = get_game(c, id)?;
            assert_eq!((game.last_played_at, game.total_playtime_secs), (Some(9_000), 0), "no playtime comes with it");
            Ok(())
        })
    }

    #[test]
    fn import_skips_exes_already_in_the_library() -> AppResult<()> {
        let db = Db::open_in_memory()?;
        db.run_blocking(|c| {
            let (first, ids) = insert_games(c, &[new_game("Hades", "C:\\Games\\Hades\\Hades.exe")], 10)?;
            assert_eq!(first, ImportReport { added: 1, skipped: 0 });
            assert_eq!(ids.len(), 1);

            let batch = [new_game("Hades", "c:\\games\\hades\\hades.exe"), new_game("Celeste", "C:\\Games\\Celeste.exe")];
            let (second, _) = insert_games(c, &batch, 20)?;
            assert_eq!(second, ImportReport { added: 1, skipped: 1 });

            let titles: Vec<String> = list_games(c)?.into_iter().map(|g| g.title).collect();
            assert_eq!(titles, ["Celeste", "Hades"]);
            Ok(())
        })
    }

    #[test]
    fn play_state_is_set_kept_and_cleared() -> AppResult<()> {
        let db = Db::open_in_memory()?;
        db.run_blocking(|c| {
            let (_, ids) = insert_games(c, &[new_game("Hades", "C:\\Hades.exe")], 10)?;
            let id = &ids[0];
            assert_eq!((get_game(c, id)?.play_state, get_game(c, id)?.play_state_at), (None, None));

            let g = set_play_state(c, id, Some(PlayState::Playing), 20)?;
            assert_eq!((g.play_state, g.play_state_at), (Some(PlayState::Playing), Some(20)));
            let g = set_play_state(c, id, Some(PlayState::Playing), 30)?;
            assert_eq!(g.play_state_at, Some(20), "the same state keeps its date");
            let g = set_play_state(c, id, Some(PlayState::Finished), 40)?;
            assert_eq!((g.play_state, g.play_state_at, g.updated_at), (Some(PlayState::Finished), Some(40), 40));
            let g = set_play_state(c, id, None, 50)?;
            assert_eq!((g.play_state, g.play_state_at), (None, None));

            c.execute("UPDATE games SET play_state = 'someday' WHERE id = ?1", [id])?;
            assert_eq!(get_game(c, id)?.play_state, None, "an unknown name reads as nothing said");
            assert!(matches!(set_play_state(c, "missing", None, 1), Err(AppError::NotFound(_))));
            Ok(())
        })
    }

    #[test]
    fn the_last_game_is_the_one_played_last_that_is_still_here() -> AppResult<()> {
        let db = Db::open_in_memory()?;
        db.run_blocking(|c| {
            let mut ids = Vec::new();
            for (at, title) in [(10, "Celeste"), (20, "Hades"), (30, "Tunic")] {
                ids.extend(insert_games(c, &[new_game(title, &format!("C:\\{title}.exe"))], at)?.1);
            }
            let last = |c: &Connection, playing: Option<&str>| AppResult::Ok(last_game(c, playing)?.map(|g| g.title));
            assert_eq!(last(c, None)?, None, "the newest one was never played");
            assert_eq!(last(c, Some(&ids[2]))?.as_deref(), Some("Tunic"), "it is being played for the first time");

            for id in &ids[..2] {
                assert!(raise_last_played(c, id, 5_000, 20_000)?);
            }
            assert_eq!(last(c, None)?.as_deref(), Some("Hades"), "the same date: the newer record, as in the widget");
            assert!(raise_last_played(c, &ids[0], 6_000, 20_000)?, "Steam's date counts too");
            assert_eq!(last(c, None)?.as_deref(), Some("Celeste"));
            assert_eq!(last(c, Some(&ids[1]))?.as_deref(), Some("Hades"), "it runs now");
            assert_eq!(last(c, Some("missing"))?.as_deref(), Some("Celeste"));

            assert!(set_gone(c, &ids[0], Some(7_000))?);
            assert_eq!(last(c, None)?.as_deref(), Some("Hades"), "Steam removed it");
            assert_eq!(last(c, Some(&ids[0]))?.as_deref(), Some("Hades"));
            assert!(set_gone(c, &ids[0], None)?);
            assert_eq!(last(c, None)?.as_deref(), Some("Celeste"), "and it is back");
            remove_game(c, &ids[0], Hours::Keep, 8_000)?;
            remove_game(c, &ids[1], Hours::Keep, 8_000)?;
            assert_eq!(last(c, None)?, None);
            Ok(())
        })
    }

    #[test]
    fn a_game_set_aside_is_not_listed_and_comes_back_as_it_was() -> AppResult<()> {
        let db = Db::open_in_memory()?;
        db.run_blocking(|c| {
            let (_, ids) = insert_games(c, &[new_game("Hades", "C:\\Hades.exe"), new_game("Celeste", "C:\\Celeste.exe")], 10)?;
            set_extras(c, &ids[0], None, Some("Yama: 1.2"), 11)?;
            let before = get_game(c, &ids[0])?;
            assert!(set_gone(c, &ids[0], Some(20))?);
            assert!(!set_gone(c, &ids[0], Some(21))?, "once");
            assert_eq!(list_games(c)?.iter().map(|g| g.title.as_str()).collect::<Vec<_>>(), ["Celeste"]);
            assert_eq!(games_aside(c)?, std::slice::from_ref(&before));
            assert_eq!(known_exe_paths(c)?, ["c:\\celeste.exe"], "a scan offers it again");
            insert_games(c, &[new_game("Çöl", "D:\\ÇÖL Şehri\\Çöl.exe")], 22)?;
            assert!(known_exe_paths(c)?.contains(&"D:\\ÇÖL Şehri\\Çöl.exe".to_lowercase()), "as a scan writes it, not only in ASCII");
            c.execute("DELETE FROM games WHERE title = 'Çöl'", [])?;
            assert!(set_gone(c, &ids[0], None)? && !set_gone(c, &ids[0], None)?);
            assert_eq!(get_game(c, &ids[0])?, before);

            set_gone(c, &ids[0], Some(30))?;
            let (report, back) = insert_games(c, &[new_game("Hades (2)", "c:\\hades.EXE"), new_game("Celeste", "C:\\Celeste.exe")], 40)?;
            assert_eq!((report, back), (ImportReport { added: 1, skipped: 1 }, vec![ids[0].clone()]));
            assert_eq!(list_games(c)?.into_iter().find(|g| g.id == ids[0]), Some(before), "its own title, notes and playtime");
            assert!(!set_gone(c, "missing", Some(1))?);
            Ok(())
        })
    }

    #[test]
    fn sessions_from_drive_count_once() -> AppResult<()> {
        let db = Db::open_in_memory()?;
        db.run_blocking(|c| {
            let (_, ids) = insert_games(c, &[new_game("Hades", "C:\\H.exe")], 0)?;
            let id = &ids[0];
            let here = start_session(c, id, 100, SessionSource::App)?;
            finish_session(c, here, 400, 300)?;
            let span = |start: i64, secs: i64| PlaySpan { started_at: start, ended_at: start + secs, duration_secs: secs, steam_app: (secs == 60).then_some(0) };
            // One of them is the session this PC played itself.
            let found = vec![span(100, 300), span(1_000, 60), span(5_000, 600)];
            assert_eq!(import_sessions(c, id, &found)?, 2);
            let game = get_game(c, id)?;
            assert_eq!(game.total_playtime_secs, 960);
            assert_eq!(game.last_played_at, Some(5_600));
            assert_eq!(import_sessions(c, id, &found)?, 0, "delivered twice, counted once");
            assert_eq!(get_game(c, id)?.total_playtime_secs, 960);
            assert_eq!(import_sessions(c, "no-such-game", &found)?, 0);
            let said = |c: &Connection, start: i64| -> AppResult<(String, Option<u32>)> {
                Ok(c.query_row("SELECT source, steam_app FROM play_sessions WHERE started_at = ?1", [start], |r| Ok((r.get(0)?, r.get(1)?)))?)
            };
            assert_eq!(said(c, 1_000)?, ("cloud".into(), Some(0)), "with what Drive knew about Steam");
            assert_eq!(said(c, 5_000)?, ("cloud".into(), None));

            // Drive learned it since: the time is not added a second time.
            let marked = |start: i64, app: u32| PlaySpan { steam_app: Some(app), ..span(start, 600) };
            assert_eq!(import_sessions(c, id, &[marked(100, 7), marked(1_000, 7), marked(5_000, 0)])?, 1);
            assert_eq!(said(c, 5_000)?, ("cloud".into(), Some(0)));
            assert_eq!(said(c, 1_000)?, ("cloud".into(), Some(0)), "what was known stays");
            assert_eq!(said(c, 100)?, ("app".into(), None), "one this PC recorded goes by its copy");
            assert_eq!(import_sessions(c, id, &[marked(5_000, 0)])?, 0);
            assert_eq!(get_game(c, id)?.total_playtime_secs, 960);
            Ok(())
        })
    }

    #[test]
    fn finishing_a_session_accumulates_playtime() -> AppResult<()> {
        let db = Db::open_in_memory()?;
        db.run_blocking(|c| {
            let (_, ids) = insert_games(c, &[new_game("Hades", "C:\\H.exe")], 0)?;
            let id = &ids[0];

            let s1 = start_session(c, id, 100, SessionSource::App)?;
            finish_session(c, s1, 400, 300)?;
            let s2 = start_session(c, id, 1000, SessionSource::App)?;
            finish_session(c, s2, 1060, 60)?;

            let game = get_game(c, id)?;
            assert_eq!(game.total_playtime_secs, 360);
            assert_eq!(game.last_played_at, Some(1060));
            Ok(())
        })
    }

    /// A second copy of the app used to recover the session of a game that
    /// was still running, and its real end then counted it again.
    #[test]
    fn a_session_is_counted_once_however_often_it_is_finished() -> AppResult<()> {
        let db = Db::open_in_memory()?;
        db.run_blocking(|c| {
            let (_, ids) = insert_games(c, &[new_game("Hades", "C:\\H.exe")], 0)?;
            let session = start_session(c, &ids[0], 1_000, SessionSource::App)?;
            touch_sessions(c, &[beat(session, 11_800, 10_800)])?;
            assert_eq!(recover_open_sessions(c)?, 1, "closed at its last heartbeat, 3 h in");
            finish_session(c, session, 12_000, 11_000)?;
            finish_session(c, session, 13_000, 12_000)?;

            let game = get_game(c, &ids[0])?;
            assert_eq!(game.total_playtime_secs, 10_800, "3 h, not 6");
            assert_eq!(game.last_played_at, Some(11_800), "the first end stands");
            let row: (i64, i64) =
                c.query_row("SELECT ended_at, duration_secs FROM play_sessions WHERE id = ?1", [session], |r| Ok((r.get(0)?, r.get(1)?)))?;
            assert_eq!(row, (11_800, 10_800));
            finish_session(c, 9_999, 1, 1)?;
            assert_eq!(get_game(c, &ids[0])?, game, "an unknown session changes nothing");
            Ok(())
        })
    }

    #[test]
    fn finishing_a_session_of_a_removed_game_is_harmless() -> AppResult<()> {
        let db = Db::open_in_memory()?;
        db.run_blocking(|c| {
            let (_, ids) = insert_games(c, &[new_game("Hades", "C:\\H.exe")], 0)?;
            let session = start_session(c, &ids[0], 100, SessionSource::App)?;
            remove_game(c, &ids[0], Hours::Keep, 150)?;
            finish_session(c, session, 200, 100)?;
            assert!(list_games(c)?.is_empty());
            Ok(())
        })
    }

    #[test]
    fn steam_sessions_count_only_from_the_moment_the_game_appeared() -> AppResult<()> {
        let db = Db::open_in_memory()?;
        db.run_blocking(|c| {
            let (_, ids) = insert_games(c, &[new_game("Hades", "C:\\H.exe")], 0)?;
            let waiting = start_session(c, &ids[0], 100, SessionSource::App)?;
            await_session(c, waiting)?;
            assert_eq!(recover_open_sessions(c)?, 0);
            assert_eq!(get_game(c, &ids[0])?.last_played_at, None);

            let seen = start_session(c, &ids[0], 100, SessionSource::App)?;
            await_session(c, seen)?;
            session_appeared(c, seen, 140)?;
            touch_sessions(c, &[beat(seen, 200, 60)])?;
            assert_eq!(recover_open_sessions(c)?, 1);
            assert_eq!(get_game(c, &ids[0])?.total_playtime_secs, 60);
            Ok(())
        })
    }

    #[test]
    fn open_sessions_are_recovered_up_to_their_last_heartbeat() -> AppResult<()> {
        let db = Db::open_in_memory()?;
        db.run_blocking(|c| {
            let (_, ids) = insert_games(c, &[new_game("Hades", "C:\\H.exe")], 0)?;
            let done = start_session(c, &ids[0], 0, SessionSource::App)?;
            finish_session(c, done, 50, 50)?;
            // App quit while the game ran: last seen 300 s in.
            let open = start_session(c, &ids[0], 100, SessionSource::App)?;
            touch_sessions(c, &[beat(open, 400, 250)])?; // 50 s of it asleep
            touch_sessions(c, &[beat(open, 350, 250)])?; // never moves backwards
            // One an earlier version left open knows only when it was last seen.
            c.execute("INSERT INTO play_sessions (game_id, started_at, last_seen_at) VALUES (?1, 500, 540)", [&ids[0]])?;
            // A launch that crashed before any heartbeat counts zero.
            start_session(c, &ids[0], 1_000, SessionSource::App)?;

            assert_eq!(recover_open_sessions(c)?, 3);
            let game = get_game(c, &ids[0])?;
            assert_eq!(game.total_playtime_secs, 340);
            assert_eq!(game.last_played_at, Some(1_000));
            assert_eq!(recover_open_sessions(c)?, 0);
            Ok(())
        })
    }

    #[test]
    fn a_failed_launch_leaves_no_session() -> AppResult<()> {
        let db = Db::open_in_memory()?;
        db.run_blocking(|c| {
            let (_, ids) = insert_games(c, &[new_game("Hades", "C:\\H.exe")], 0)?;
            let session = start_session(c, &ids[0], 100, SessionSource::App)?;
            delete_session(c, session)?;
            assert_eq!(recover_open_sessions(c)?, 0);
            assert_eq!(get_game(c, &ids[0])?.last_played_at, None);
            Ok(())
        })
    }

    #[test]
    fn a_smaller_copy_never_replaces_a_picture_chosen_meanwhile() -> AppResult<()> {
        let db = Db::open_in_memory()?;
        db.run_blocking(|c| {
            let (_, ids) = insert_games(c, &[new_game("Hades", "C:\\H.exe")], 0)?;
            set_artwork(c, &ids[0], ArtworkKind::Hero, Some("old.png"), SlotWrite::Replace, 1)?;
            assert!(swap_artwork(c, &ids[0], ArtworkKind::Hero, "old.png", "small.jpg")?);
            assert_eq!(get_game(c, &ids[0])?.hero_path.as_deref(), Some("small.jpg"));
            assert!(!swap_artwork(c, &ids[0], ArtworkKind::Hero, "old.png", "other.jpg")?);
            assert_eq!(get_game(c, &ids[0])?.hero_path.as_deref(), Some("small.jpg"));
            Ok(())
        })
    }

    #[test]
    fn set_artwork_returns_the_replaced_path() -> AppResult<()> {
        let db = Db::open_in_memory()?;
        db.run_blocking(|c| {
            let (_, ids) = insert_games(c, &[new_game("Hades", "C:\\H.exe")], 0)?;
            let replace = || SlotWrite::Replace;
            assert_eq!(set_artwork(c, &ids[0], ArtworkKind::Cover, Some("a.png"), replace(), 1)?, SlotOutcome::Written {
                previous: None
            });
            assert_eq!(set_artwork(c, &ids[0], ArtworkKind::Cover, Some("b.png"), replace(), 2)?, SlotOutcome::Written {
                previous: Some("a.png".into())
            });
            assert_eq!(get_game(c, &ids[0])?.cover_path.as_deref(), Some("b.png"));
            assert!(matches!(
                set_artwork(c, "missing", ArtworkKind::Hero, None, replace(), 3),
                Err(AppError::NotFound(_))
            ));
            Ok(())
        })
    }

    #[test]
    fn automatic_artwork_never_overwrites_a_users_pick() -> AppResult<()> {
        let db = Db::open_in_memory()?;
        db.run_blocking(|c| {
            let (_, ids) = insert_games(c, &[new_game("Hades", "C:\\H.exe")], 0)?;
            set_artwork(c, &ids[0], ArtworkKind::Cover, Some("mine.png"), SlotWrite::Replace, 1)?;
            let fill = |title: &str| SlotWrite::FillEmpty { title: title.into() };
            let auto = set_artwork(c, &ids[0], ArtworkKind::Cover, Some("auto.png"), fill("Hades"), 2)?;
            assert_eq!(auto, SlotOutcome::Kept);
            assert_eq!(get_game(c, &ids[0])?.cover_path.as_deref(), Some("mine.png"));
            let hero = set_artwork(c, &ids[0], ArtworkKind::Hero, Some("hero.png"), fill("Hades"), 3)?;
            assert_eq!(hero, SlotOutcome::Written { previous: None });
            Ok(())
        })
    }

    /// The lookup takes seconds; the user may rename or remove the game meanwhile.
    #[test]
    fn a_lookup_by_an_old_name_writes_nothing() -> AppResult<()> {
        let db = Db::open_in_memory()?;
        db.run_blocking(|c| {
            let (_, ids) = insert_games(c, &[new_game("Hades", "C:\\H.exe")], 0)?;
            let old = SlotWrite::FillEmpty { title: "Hdaes".into() };
            assert_eq!(set_artwork(c, &ids[0], ArtworkKind::Logo, Some("old.png"), old.clone(), 1)?, SlotOutcome::Kept);
            assert_eq!(set_artwork(c, "removed", ArtworkKind::Logo, Some("old.png"), old, 1)?, SlotOutcome::Kept);
            assert!(!match_steamgriddb_id(c, &ids[0], "Hdaes", 9)?);
            set_art_looked(c, &ids[0], "Hdaes", 1)?;
            let game = get_game(c, &ids[0])?;
            assert_eq!((game.logo_path, game.steamgriddb_id, game.art_looked), (None, None, false));
            assert_eq!(never_looked_up(c)?, ids, "the new name has not been asked for");
            assert!(match_steamgriddb_id(c, &ids[0], "Hades", 9)?);
            Ok(())
        })
    }

    #[test]
    fn a_renamed_game_forgets_the_entry_its_old_name_was_matched_with() -> AppResult<()> {
        let db = Db::open_in_memory()?;
        db.run_blocking(|c| {
            let (_, ids) = insert_games(c, &[new_game("Hdaes", "C:\\H.exe")], 0)?;
            set_steamgriddb_id(c, &ids[0], 9)?;
            set_art_looked(c, &ids[0], "Hdaes", 1)?;
            let game = get_game(c, &ids[0])?;
            let mut details = GameDetails {
                title: game.title,
                exe_path: game.exe_path,
                install_dir: game.install_dir,
                launch_args: String::new(),
                launch_via_steam: false,
            };
            assert_eq!(update_details(c, &ids[0], &details, 1)?.steamgriddb_id, Some(9));
            assert!(never_looked_up(c)?.is_empty());
            details.title = "Hades".into();
            assert_eq!(update_details(c, &ids[0], &details, 2)?.steamgriddb_id, None);
            assert_eq!(never_looked_up(c)?, ids, "looked up at the next start if this lookup fails");
            Ok(())
        })
    }

    #[test]
    fn only_a_game_without_pictures_that_nobody_answered_for_is_looked_up_at_the_start() -> AppResult<()> {
        let db = Db::open_in_memory()?;
        db.run_blocking(|c| {
            let games = ["Hades", "Celeste", "Control", "Gone"].map(|t| new_game(t, &format!("C:\\{t}.exe")));
            let (_, ids) = insert_games(c, &games, 0)?;
            c.execute("UPDATE games SET gone_at = 1 WHERE title = 'Gone'", [])?;
            set_artwork(c, &ids[1], ArtworkKind::Logo, Some("mine.png"), SlotWrite::Replace, 1)?;
            assert_eq!(never_looked_up(c)?, [ids[2].clone(), ids[0].clone()]);
            set_art_looked(c, &ids[2], "Control", 5)?;
            assert_eq!(never_looked_up(c)?, [ids[0].clone()]);
            assert!(get_game(c, &ids[2])?.art_looked && !get_game(c, &ids[0])?.art_looked);

            // Filled while another source gave no answer, then removed by the user.
            set_artwork(c, &ids[0], ArtworkKind::Cover, Some("auto.png"), SlotWrite::FillEmpty { title: "Hades".into() }, 6)?;
            set_artwork(c, &ids[0], ArtworkKind::Cover, None, SlotWrite::Replace, 7)?;
            assert!(never_looked_up(c)?.is_empty(), "a removed picture stays away");
            Ok(())
        })
    }

    #[test]
    fn a_tone_is_worked_out_once_per_version_and_never_for_pictures_changed_meanwhile() -> AppResult<()> {
        let db = Db::open_in_memory()?;
        db.run_blocking(|c| {
            let (_, ids) = insert_games(c, &[new_game("Hades", "C:\\H.exe"), new_game("Celeste", "C:\\C.exe")], 0)?;
            set_artwork(c, &ids[0], ArtworkKind::Cover, Some("cover.png"), SlotWrite::Replace, 1)?;
            let untoned_ids = |c: &Connection, version| -> AppResult<Vec<String>> { Ok(untoned(c, version)?.into_iter().map(|s| s.id).collect()) };
            assert_eq!(untoned_ids(c, 1)?.len(), 2, "every game starts without a tone of this version");

            let hades = tone_source(c, &ids[0])?;
            assert_eq!((hades.cover_path.as_deref(), hades.hero_path.as_deref()), (Some("cover.png"), None));
            assert!(set_tone(c, &hades, Some("#864959"), 1)?);
            assert_eq!(get_game(c, &ids[0])?.accent_color.as_deref(), Some("#864959"));
            assert_eq!(untoned_ids(c, 1)?, [ids[1].clone()], "done once");
            assert_eq!(untoned_ids(c, 2)?.len(), 2, "a newer finder looks again");

            let celeste = tone_source(c, &ids[1])?;
            set_artwork(c, &ids[1], ArtworkKind::Hero, Some("hero.png"), SlotWrite::Replace, 2)?;
            assert!(!set_tone(c, &celeste, None, 1)?, "the pictures changed meanwhile");
            assert_eq!(untoned_ids(c, 1)?, [ids[1].clone()]);

            set_gone(c, &ids[1], Some(3))?;
            assert!(untoned_ids(c, 1)?.is_empty(), "a game set aside waits until it is back");
            assert!(matches!(tone_source(c, "missing"), Err(AppError::NotFound(_))));
            Ok(())
        })
    }

    #[test]
    fn steam_games_start_through_steam_and_forget_their_app_id_when_moved() -> AppResult<()> {
        let db = Db::open_in_memory()?;
        db.run_blocking(|c| {
            let mut hades = new_game("Hades", "D:\\S\\steamapps\\common\\Hades\\h.exe");
            hades.install_dir = "D:\\S\\steamapps\\common\\Hades".into();
            let (_, ids) = insert_games(c, &[hades.clone(), new_game("Other", "C:\\G\\o.exe")], 0)?;
            assert!(get_game(c, &ids[0])?.launch_via_steam);
            assert!(!get_game(c, &ids[1])?.launch_via_steam);
            set_steam_app_id(c, &ids[0], 1_145_360)?;
            let mut details = GameDetails {
                title: "Hades".into(),
                exe_path: hades.exe_path.clone(),
                install_dir: hades.install_dir.clone(),
                launch_args: String::new(),
                launch_via_steam: false,
            };
            let kept = update_details(c, &ids[0], &details, 1)?;
            assert_eq!((kept.steam_app_id, kept.launch_via_steam), (Some(1_145_360), false));
            details.install_dir = "C:\\Elsewhere".into();
            assert_eq!(update_details(c, &ids[0], &details, 2)?.steam_app_id, None);
            Ok(())
        })
    }

    fn store_game(store: Store, id: &str, exe: &str) -> NewStoreGame {
        NewStoreGame { game: new_game(id, exe), store, store_id: id.into(), via_store: store.starts_through_store() }
    }

    #[test]
    fn store_games_are_kept_once_and_take_over_a_scanned_record() -> AppResult<()> {
        let db = Db::open_in_memory()?;
        db.run_blocking(|c| {
            let (_, scanned) = insert_games(c, &[new_game("Control", "D:\\Epic\\Control\\c.exe")], 0)?;
            let picks = [
                store_game(Store::Epic, "n:i:Control", "D:\\Epic\\Control\\c.exe"),
                store_game(Store::Gog, "1423049311", "E:\\GOG\\cp.exe"),
                store_game(Store::Steam, "620", "D:\\S\\steamapps\\common\\Portal 2\\portal2.exe"),
            ];
            let (report, ids) = insert_store_games(c, &picks, 1)?;
            assert_eq!((report.added, report.skipped), (3, 0));
            assert_eq!(ids[0], scanned[0], "the scanned record is that Epic game: no second one");
            let control = get_game(c, &ids[0])?;
            assert_eq!((control.store, control.store_id.as_deref(), control.launch_via_store), (Some(Store::Epic), Some("n:i:Control"), true));
            let gog = get_game(c, &ids[1])?;
            assert_eq!((gog.store, gog.launch_via_store), (Some(Store::Gog), false), "GOG starts from its exe");
            let portal = get_game(c, &ids[2])?;
            assert_eq!((portal.store, portal.store_id.as_deref(), portal.steam_app_id, portal.launch_via_steam), (Some(Store::Steam), Some("620"), Some(620), true));

            let (again, _) = insert_store_games(c, &picks, 2)?;
            assert_eq!((again.added, again.skipped), (0, 3), "picked twice, kept once");
            set_gone(c, &ids[1], Some(3))?;
            let (back, back_ids) = insert_store_games(c, &picks[1..2], 4)?;
            assert_eq!((back.added, back_ids.as_slice()), (1, &ids[1..2]), "one set aside comes back as it was");

            let off = set_launch_via_store(c, &ids[0], false, false, 5)?;
            assert!(!off.launch_via_store);
            let steam_off = set_launch_via_store(c, &ids[2], true, false, 5)?;
            assert!(!steam_off.launch_via_steam && !steam_off.launch_via_store);
            Ok(())
        })
    }

    #[test]
    fn a_store_game_installed_in_another_folder_comes_back_there() -> AppResult<()> {
        let at = |id: &str, dir: &str, exe: &str| {
            let mut new = store_game(Store::Gog, id, &format!("{dir}\\{exe}"));
            new.game.install_dir = dir.into();
            new
        };
        let db = Db::open_in_memory()?;
        db.run_blocking(|c| {
            let (_, ids) = insert_store_games(c, &[at("1", "D:\\A", "g.exe")], 1)?;
            set_extras(c, &ids[0], None, Some("Yama: 1.2"), 2)?;
            set_gone(c, &ids[0], Some(3))?;
            let (report, _) = insert_store_games(c, &[at("1", "E:\\B", "g.exe")], 4)?;
            let game = get_game(c, &ids[0])?;
            assert_eq!((game.install_dir.as_str(), game.exe_path.as_str(), game.notes.as_str()), ("E:\\B", "E:\\B\\g.exe", "Yama: 1.2"));
            assert_eq!((report.added, list_games(c)?.len()), (1, 1));

            // The same folder: the `.exe` the user chose stays.
            c.execute("UPDATE games SET exe_path = 'E:\\B\\dx12.exe', gone_at = 5", [])?;
            insert_store_games(c, &[at("1", "e:\\b\\", "g.exe")], 6)?;
            assert_eq!(get_game(c, &ids[0])?.exe_path, "E:\\B\\dx12.exe");

            // Added there by a scan meanwhile: that record is the game now.
            set_gone(c, &ids[0], Some(7))?;
            insert_games(c, &[at("1", "F:\\C", "g.exe").game], 8)?;
            let (taken, _) = insert_store_games(c, &[at("1", "F:\\C", "g.exe")], 9)?;
            assert_eq!((taken.added, taken.skipped), (0, 1));
            assert_eq!(list_games(c)?.len(), 1, "the old one stays aside");
            Ok(())
        })
    }

    #[test]
    fn a_scanned_game_is_linked_to_its_store_once() -> AppResult<()> {
        let db = Db::open_in_memory()?;
        db.run_blocking(|c| {
            let (_, ids) = insert_games(c, &[new_game("A", "C:\\A\\a.exe"), new_game("B", "C:\\B\\b.exe")], 0)?;
            assert!(link_store(c, &ids[0], Store::Ubisoft, "4553")?);
            assert!(!link_store(c, &ids[1], Store::Ubisoft, "4553")?, "another record is that game");
            assert!(!link_store(c, &ids[0], Store::Ubisoft, "5059")?, "it has its store");
            let a = get_game(c, &ids[0])?;
            assert_eq!((a.store, a.store_id.as_deref(), a.launch_via_store), (Some(Store::Ubisoft), Some("4553"), false));
            let mut details = GameDetails { title: "A".into(), exe_path: a.exe_path, install_dir: "C:\\Elsewhere".into(), launch_args: String::new(), launch_via_steam: false };
            details.exe_path = "C:\\Elsewhere\\a.exe".into();
            assert_eq!(update_details(c, &ids[0], &details, 1)?.store, None, "moved by hand: another game now");
            Ok(())
        })
    }

    fn row_count(c: &Connection, table: &str) -> AppResult<i64> {
        Ok(c.query_row(&format!("SELECT COUNT(*) FROM {table}"), [], |r| r.get(0))?)
    }

    fn answer(c: &Connection, a: &str, b: &str) -> AppResult<()> {
        c.execute("INSERT INTO copy_answers (a, b, same, answered_at) VALUES (min(?1, ?2), max(?1, ?2), 1, 0)", [a, b])?;
        Ok(())
    }

    #[test]
    fn editing_a_game_into_another_folder_keeps_its_old_marks() -> AppResult<()> {
        let db = Db::open_in_memory()?;
        db.run_blocking(|c| {
            let (_, ids) = insert_store_games(c, &[store_game(Store::Steam, "620", "D:\\S\\steamapps\\common\\Portal 2\\p.exe")], 0)?;
            let id = &ids[0];
            let first = start_session(c, id, 100, SessionSource::App)?;
            finish_session(c, first, 200, 100)?;
            c.execute("INSERT INTO play_sessions (game_id, started_at, ended_at, duration_secs, source, steam_app) VALUES (?1, 300, 400, 100, 'cloud', 0)", [id])?;
            c.execute("UPDATE games SET origin = 'fitgirl'", [])?;
            let marks = |c: &Connection| -> AppResult<Vec<Option<u32>>> {
                Ok(c.prepare("SELECT steam_app FROM play_sessions ORDER BY started_at")?.query_map([], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?)
            };
            let game = get_game(c, id)?;
            let mut details = GameDetails {
                title: "Portal".into(),
                exe_path: game.exe_path,
                install_dir: game.install_dir,
                launch_args: String::new(),
                launch_via_steam: true,
            };
            update_details(c, id, &details, 1)?;
            assert_eq!(marks(c)?, [None, Some(0)], "a new name changes nothing about them");

            details.install_dir = "D:\\Games\\Portal 2".into();
            update_details(c, id, &details, 2)?;
            assert_eq!(marks(c)?, [Some(620), Some(0)], "Steam counted it, whatever the record is now");
            let origin: Option<String> = c.query_row("SELECT origin FROM games", [], |r| r.get(0))?;
            assert_eq!(origin, None);
            Ok(())
        })
    }

    #[test]
    fn a_removed_game_leaves_its_hours_and_answers() -> AppResult<()> {
        let db = Db::open_in_memory()?;
        db.run_blocking(|c| {
            let (_, ids) = insert_games(c, &[new_game("Hades", "C:\\H.exe"), new_game("Tried once", "C:\\T.exe")], 0)?;
            let (_, steam) = insert_store_games(c, &[store_game(Store::Steam, "620", "D:\\S\\steamapps\\common\\Portal 2\\p.exe")], 0)?;
            c.execute("UPDATE games SET origin = 'fitgirl' WHERE id = ?1", [&ids[0]])?;
            let done = start_session(c, &ids[0], 100, SessionSource::App)?;
            finish_session(c, done, 400, 250)?;
            // Its last write failed: seen until 540.
            c.execute("INSERT INTO play_sessions (game_id, started_at, last_seen_at, steam_app) VALUES (?1, 500, 540, 0)", [&ids[0]])?;
            c.execute("INSERT INTO play_sessions (game_id, started_at) VALUES (?1, 900)", [&ids[0]])?;
            let short = start_session(c, &ids[1], 100, SessionSource::App)?;
            finish_session(c, short, 130, 30)?;
            // Steam counted this one, though we never saw it run.
            c.execute("INSERT INTO steam_playtime (app_id, secs, own_secs) VALUES (620, 3600, 0)", [])?;
            answer(c, &ids[0], "steam:620")?;
            answer(c, &ids[1], "steam:620")?;

            for id in ids.iter().chain(&steam) {
                remove_game(c, id, Hours::Keep, 1_000)?;
            }
            assert!(list_games(c)?.is_empty());
            type Kept = (String, String, Option<String>, Option<u32>, i64);
            let kept: Vec<Kept> = c
                .prepare("SELECT id, title, source, steam_app_id, removed_at FROM kept_copies ORDER BY title")?
                .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)))?
                .collect::<rusqlite::Result<_>>()?;
            assert_eq!(
                kept,
                [
                    (steam[0].clone(), "620".into(), Some("steam".into()), Some(620), 1_000),
                    (ids[0].clone(), "Hades".into(), Some("fitgirl".into()), None, 1_000),
                ],
                "half a minute is not kept"
            );
            let sessions: Vec<(i64, i64, i64, Option<u32>)> = c
                .prepare("SELECT started_at, ended_at, duration_secs, steam_app FROM kept_sessions ORDER BY started_at")?
                .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?
                .collect::<rusqlite::Result<_>>()?;
            assert_eq!(sessions, [(100, 400, 250, None), (500, 540, 40, Some(0))]);
            assert_eq!(row_count(c, "copy_answers")?, 1, "only the answer about the copy that is gone for good goes");
            assert_eq!(row_count(c, "steam_playtime")?, 1);
            Ok(())
        })
    }

    #[test]
    fn a_removed_game_added_again_is_as_it_was() -> AppResult<()> {
        let db = Db::open_in_memory()?;
        db.run_blocking(|c| {
            let hades = new_game("Hades", "D:\\G\\Hades\\H.exe");
            let (_, ids) = insert_games(c, std::slice::from_ref(&hades), 0)?;
            let id = &ids[0];
            c.execute(
                "UPDATE games SET notes = 'Yama 1.2', launch_args = '-dx11', play_state = 'finished', play_state_at = 7, is_favorite = 1, run_as_admin = 1",
                [],
            )?;
            let session = start_session(c, id, 100, SessionSource::App)?;
            finish_session(c, session, 9_100, 9_000)?;
            let before = get_game(c, id)?;
            remove_game(c, id, Hours::Keep, 10_000)?;

            // Another folder: another copy. The user's words come along, the hours are asked about.
            let (_, other) = insert_games(c, &[new_game("HADES", "E:\\Hades\\h.exe"), new_game("Hades II", "E:\\H2\\h.exe")], 11_000)?;
            let copy = get_game(c, &other[0])?;
            assert_eq!((copy.notes.as_str(), copy.play_state, copy.is_favorite), ("Yama 1.2", before.play_state, true));
            assert_eq!((copy.launch_args.as_str(), copy.run_as_admin, copy.total_playtime_secs), ("", false, 0), "those belong to the folder");
            assert_eq!(get_game(c, &other[1])?.notes, "", "another game");
            for id in &other {
                remove_game(c, id, Hours::Forget, 12_000)?;
            }

            let (_, back) = insert_games(c, &[NewGame { exe_path: hades.exe_path.to_lowercase(), ..hades }], 20_000)?;
            assert_eq!(&back, &ids);
            let now = get_game(c, id)?;
            assert_eq!(now, Game { added_at: now.added_at, updated_at: now.updated_at, exe_path: now.exe_path.clone(), ..before });
            assert_eq!(row_count(c, "kept_copies")? + row_count(c, "kept_sessions")?, 0);
            Ok(())
        })
    }

    #[test]
    fn the_notes_of_a_game_windows_uninstalled_come_to_its_next_copy() -> AppResult<()> {
        let db = Db::open_in_memory()?;
        db.run_blocking(|c| {
            let (_, ids) = insert_games(c, &[new_game("Hades", "D:\\G\\Hades\\H.exe")], 0)?;
            c.execute("UPDATE games SET notes = 'Yama', is_favorite = 1", [])?;
            let session = start_session(c, &ids[0], 100, SessionSource::App)?;
            finish_session(c, session, 9_100, 9_000)?;
            // Still in the library: it is another copy the user has, and keeps its words.
            let (_, beside) = insert_games(c, &[new_game("Hades", "E:\\Hades\\H.exe")], 10)?;
            assert_eq!(get_game(c, &beside[0])?.notes, "");
            remove_game(c, &beside[0], Hours::Forget, 11)?;
            set_gone(c, &ids[0], Some(12))?;
            let (_, again) = insert_games(c, &[new_game("Hades", "E:\\Hades\\H.exe")], 20)?;
            let game = get_game(c, &again[0])?;
            assert_eq!((game.notes.as_str(), game.is_favorite, game.total_playtime_secs), ("Yama", true, 0), "the hours are asked about");
            Ok(())
        })
    }

    #[test]
    fn notes_are_kept_of_a_game_nobody_played() -> AppResult<()> {
        let db = Db::open_in_memory()?;
        db.run_blocking(|c| {
            let (_, ids) = insert_store_games(c, &[store_game(Store::Epic, "ns:item:app", "D:\\E\\Alan\\a.exe")], 0)?;
            set_extras(c, &ids[0], None, Some("Yama"), 1)?;
            remove_game(c, &ids[0], Hours::Keep, 2)?;
            let (_, moved) = insert_store_games(c, &[store_game(Store::Epic, "ns:item:app", "F:\\Alan\\a.exe")], 3)?;
            assert_eq!(moved, ids, "its store knows it, wherever it lies");
            assert_eq!(get_game(c, &ids[0])?.notes, "Yama");
            Ok(())
        })
    }

    #[test]
    fn not_a_game_leaves_nothing() -> AppResult<()> {
        let db = Db::open_in_memory()?;
        db.run_blocking(|c| {
            let (_, ids) = insert_games(c, &[new_game("OBS", "C:\\O.exe")], 0)?;
            let (_, steam) = insert_store_games(c, &[store_game(Store::Steam, "620", "D:\\S\\steamapps\\common\\Tool\\t.exe")], 0)?;
            for id in ids.iter().chain(&steam) {
                let session = start_session(c, id, 100, SessionSource::App)?;
                finish_session(c, session, 9_100, 9_000)?;
            }
            c.execute("INSERT INTO steam_playtime (app_id, secs, own_secs) VALUES (620, 9000, 9000)", [])?;
            answer(c, &ids[0], "steam:620")?;
            for id in ids.iter().chain(&steam) {
                remove_game(c, id, Hours::Forget, 10_000)?;
            }
            for table in ["games", "play_sessions", "kept_copies", "kept_sessions", "copy_answers", "steam_playtime"] {
                assert_eq!(row_count(c, table)?, 0, "{table}");
            }
            assert!(matches!(remove_game(c, &ids[0], Hours::Keep, 1), Err(AppError::NotFound(_))));
            Ok(())
        })
    }

    const H: i64 = 3_600;
    const HADES: u32 = 1_145_360;

    fn steam_hades() -> NewStoreGame {
        let mut new = store_game(Store::Steam, "1145360", "D:\\S\\steamapps\\common\\Hades\\h.exe");
        new.game.title = "Hades".into();
        new
    }

    /// A repack with 2 h and Steam's own copy with 1 h: their ids.
    fn two_copies(c: &mut Connection) -> AppResult<(String, String)> {
        let (_, repack) = insert_games(c, &[new_game("Hades", "D:\\Games\\Hades\\h.exe")], 0)?;
        let (_, steam) = insert_store_games(c, &[steam_hades()], 0)?;
        c.execute("UPDATE games SET origin = 'fitgirl' WHERE id = ?1", [&repack[0]])?;
        play(c, &repack[0], 1_000, 2 * H)?;
        play(c, &steam[0], 100_000, H)?;
        Ok((repack[0].clone(), steam[0].clone()))
    }

    fn play(c: &mut Connection, id: &str, started_at: i64, secs: i64) -> AppResult<()> {
        let session = start_session(c, id, started_at, SessionSource::App)?;
        finish_session(c, session, started_at + secs, u64::try_from(secs).unwrap_or(0))
    }

    fn steam_says(c: &Connection, minutes: u64) -> AppResult<bool> {
        set_steam_minutes(c, &HashMap::from([(HADES, minutes)]))
    }

    fn shown(c: &Connection, id: &str) -> AppResult<i64> {
        Ok(get_game(c, id)?.total_playtime_secs)
    }

    #[test]
    fn every_returned_game_carries_the_sum() -> AppResult<()> {
        let db = Db::open_in_memory()?;
        db.run_blocking(|c| {
            let (repack, steam) = two_copies(c)?;
            let (_, plain) = insert_games(c, &[new_game("Celeste", "C:\\C.exe")], 0)?;
            play(c, &plain[0], 10, 60)?;
            let node = copies::steam_node(HADES);
            assert_eq!((shown(c, &repack)?, shown(c, &steam)?), (2 * H, H), "nothing is added up unasked");

            assert!(matches!(answer_copies(c, "gone", std::slice::from_ref(&node), true, 5), Err(AppError::NotFound(_))));
            let refused = answer_copies(c, &repack, &plain, true, 5);
            assert!(matches!(refused, Err(AppError::InvalidCoded { ref code, .. }) if code.code == "library.copiesChanged"), "{refused:?}");
            answer_copies(c, &repack, std::slice::from_ref(&node), true, 5)?;

            let listed = list_games(c)?;
            let of = |id: &str| listed.iter().find(|g| g.id == id).map(|g| (g.total_playtime_secs, g.copies.is_some()));
            assert_eq!((of(&repack), of(&steam), of(&plain[0])), (Some((3 * H, true)), Some((3 * H, true)), Some((60, false))));
            let game = get_game(c, &repack)?;
            assert_eq!((game.total_playtime_secs, game.origin, game.store), (3 * H, Some(Origin::Fitgirl), None));
            assert_eq!(game.copies.map(|g| g.joined), Some(vec![node.clone()]));
            assert_eq!(set_favorite(c, &steam, true, 6)?.total_playtime_secs, 3 * H);
            assert_eq!(set_play_state(c, &steam, Some(PlayState::Playing), 7)?.total_playtime_secs, 3 * H);
            let own: i64 = c.query_row("SELECT total_playtime_secs FROM games WHERE id = ?1", [&steam], |r| r.get(0))?;
            assert_eq!(own, H, "the record keeps its own count");

            answer_copies(c, &steam, std::slice::from_ref(&repack), false, 8)?;
            assert_eq!((shown(c, &repack)?, shown(c, &steam)?), (2 * H, H));
            assert_eq!(row_count(c, "copy_answers")?, 1, "the last answer replaces the one before");
            Ok(())
        })
    }

    #[test]
    fn an_origin_is_stored_once_and_only_without_a_store() -> AppResult<()> {
        let db = Db::open_in_memory()?;
        db.run_blocking(|c| {
            let (_, ids) = insert_games(c, &[new_game("Hades", "D:\\Games\\Hades\\h.exe")], 0)?;
            let (_, steam) = insert_store_games(c, &[steam_hades()], 0)?;
            let (hades, folder) = (&ids[0], get_game(c, &ids[0])?.install_dir);
            assert!(!set_origin(c, hades, "D:\\Games\\Other", Origin::Dodi)?, "it was edited into another folder meanwhile");
            assert!(set_origin(c, hades, &folder, Origin::Fitgirl)?);
            assert!(!set_origin(c, hades, &folder, Origin::Dodi)?);
            assert_eq!(get_game(c, hades)?.origin, Some(Origin::Fitgirl));
            assert!(!set_origin(c, &steam[0], &get_game(c, &steam[0])?.install_dir, Origin::Dodi)?);

            for (hash, name, at) in [("aa", "Hades FitGirl", Some(5)), ("bb", "Hades DODI", Some(9)), ("cc", "Celeste", None)] {
                c.execute(
                    "INSERT INTO completed_torrents (info_hash, name, total_bytes, output_folder, completed_at, installed_at, install_dir)
                     VALUES (?1, ?2, 1, 'D:\\T', 1, ?3, iif(?3 IS NULL, NULL, 'D:\\Games\\Hades'))",
                    params![hash, name, at],
                )?;
            }
            let names: Vec<String> = installed_downloads(c)?.into_iter().map(|d| d.name).collect();
            assert_eq!(names, ["Hades DODI", "Hades FitGirl"], "the last installation first, no download that was not installed");
            Ok(())
        })
    }

    #[test]
    fn a_steam_game_added_again_is_joined_as_before() -> AppResult<()> {
        let db = Db::open_in_memory()?;
        db.run_blocking(|c| {
            let (repack, steam) = two_copies(c)?;
            steam_says(c, 100 * 60)?;
            answer_copies(c, &repack, &[copies::steam_node(HADES)], true, 5)?;
            remove_game(c, &steam, Hours::Keep, 10)?;
            assert_eq!(shown(c, &repack)?, 102 * H, "the hours of the removed copy still count");
            let (_, again) = insert_store_games(c, &[steam_hades()], 20)?;
            assert_eq!(again[0], steam, "the same record again");
            // What Drive gives back is the same session, and it is there already.
            let span = PlaySpan { started_at: 100_000, ended_at: 100_000 + H, duration_secs: H, steam_app: Some(HADES) };
            assert_eq!(import_sessions(c, &again[0], &[span])?, 0);
            assert_eq!((shown(c, &repack)?, shown(c, &again[0])?), (102 * H, 102 * H));
            let copies = get_game(c, &again[0])?.copies;
            assert_eq!(copies.map(|g| (g.joined, g.offered)), Some((vec![repack], vec![])), "nobody is asked again");
            Ok(())
        })
    }

    /// Copied into Steam's folder by hand: no manifest, so no app id, ever.
    #[test]
    fn a_removed_game_steam_does_not_know_gives_its_hours_back() -> AppResult<()> {
        let db = Db::open_in_memory()?;
        db.run_blocking(|c| {
            let game = steam_hades().game;
            let (_, old) = insert_games(c, std::slice::from_ref(&game), 0)?;
            play(c, &old[0], 1_000, 20 * H)?;
            remove_game(c, &old[0], Hours::Keep, 10)?;
            let (_, again) = insert_games(c, &[game], 20)?;
            assert_eq!(again, old, "the same `.exe`: nobody has to be asked");
            assert_eq!(shown(c, &again[0])?, 20 * H);
            // Installed through Steam into the same folder later.
            set_steam_app_id(c, &again[0], 1_145_360)?;
            assert_eq!(shown(c, &again[0])?, 20 * H);
            assert_eq!(row_count(c, "kept_copies")? + row_count(c, "kept_sessions")?, 0, "nothing is counted twice");
            Ok(())
        })
    }

    #[test]
    fn games_that_only_started_in_the_same_second_are_not_taken_for_one() -> AppResult<()> {
        let db = Db::open_in_memory()?;
        db.run_blocking(|c| {
            let (repack, steam) = two_copies(c)?;
            c.execute("UPDATE games SET title = 'Another Game' WHERE id = ?1", [&steam])?;
            let span = PlaySpan { started_at: 1_000, ended_at: 1_000 + H, duration_secs: H, steam_app: Some(0) };
            import_sessions(c, &steam, &[span])?;
            assert!(get_game(c, &repack)?.copies.is_none_or(|g| g.offered.is_empty()));
            Ok(())
        })
    }

    #[test]
    fn hours_drive_took_from_another_copy_wait_for_an_answer_under_any_name() -> AppResult<()> {
        let db = Db::open_in_memory()?;
        db.run_blocking(|c| {
            let (repack, steam) = two_copies(c)?;
            // What was played in the repack, by way of its folder on Drive.
            let span = PlaySpan { started_at: 1_000, ended_at: 1_000 + 2 * H, duration_secs: 2 * H, steam_app: Some(0) };
            assert_eq!(import_sessions(c, &steam, &[span])?, 1);
            c.execute("UPDATE games SET title = 'My Hades' WHERE id = ?1", [&steam])?;
            for removed in [false, true] {
                if removed {
                    remove_game(c, &repack, Hours::Keep, 10)?;
                }
                assert_eq!(shown(c, &steam)?, H);
                let offered: Vec<String> = get_game(c, &steam)?.copies.into_iter().flat_map(|g| g.offered).map(|o| o.node).collect();
                assert_eq!(offered, std::slice::from_ref(&repack));
            }
            answer_copies(c, &steam, &[repack], true, 20)?;
            assert_eq!(shown(c, &steam)?, 3 * H);
            Ok(())
        })
    }

    #[test]
    fn a_game_set_aside_still_counts_and_comes_back_joined() -> AppResult<()> {
        let db = Db::open_in_memory()?;
        db.run_blocking(|c| {
            let (repack, steam) = two_copies(c)?;
            answer_copies(c, &repack, &[copies::steam_node(HADES)], true, 5)?;
            set_gone(c, &steam, Some(10))?;
            let game = get_game(c, &repack)?;
            assert_eq!(game.total_playtime_secs, 3 * H);
            let removed: Vec<(Source, bool)> = game.copies.iter().flat_map(|g| &g.parts).map(|p| (p.source, p.removed)).collect();
            assert_eq!(removed, [(Source::Origin(Origin::Fitgirl), false), (Source::Store(Store::Steam), true)]);
            assert_eq!(game.copies.map(|g| g.twin), Some(false));
            set_gone(c, &steam, None)?;
            assert_eq!(shown(c, &steam)?, 3 * H);
            Ok(())
        })
    }

    #[test]
    fn a_copy_is_known_by_the_app_its_patch_notes_come_from() -> AppResult<()> {
        let db = Db::open_in_memory()?;
        db.run_blocking(|c| {
            let (repack, _) = two_copies(c)?;
            c.execute("UPDATE games SET title = 'Hds' WHERE id = ?1", [&repack])?;
            let offered = |c: &Connection| -> AppResult<usize> { Ok(get_game(c, &repack)?.copies.map_or(0, |g| g.offered.len())) };
            assert_eq!(offered(c)?, 0);
            let mut cache = NewsCache { title_key: "hds".into(), app_id: Some(HADES), items: Vec::new(), fetched_at: 1 };
            save_news_cache(c, &repack, &cache)?;
            assert_eq!(offered(c)?, 1);
            cache.title_key = "an earlier title".into();
            save_news_cache(c, &repack, &cache)?;
            assert_eq!(offered(c)?, 0);
            Ok(())
        })
    }

    #[test]
    fn steam_minutes_only_rise_until_the_accounts_change() -> AppResult<()> {
        let db = Db::open_in_memory()?;
        db.run_blocking(|c| {
            assert!(steam_accounts(c)?.is_empty(), "nothing is counted that was not picked");
            assert!(set_steam_accounts(c, &[7, 3, 7])?);
            assert_eq!(steam_accounts(c)?, [3, 7]);
            assert!(library_settings(c)?.capture_external, "the other setting stays");

            let (repack, steam) = two_copies(c)?;
            c.execute("UPDATE games SET steam_app_id = 620, store = 'epic', store_id = 'e' WHERE id = ?1", [&repack])?;
            assert_eq!(steam_apps(c)?, HashSet::from([HADES]), "another store's game is not Steam's to count");
            assert!(!steam_says(c, 0)?, "never played");
            assert!(set_steam_minutes(c, &HashMap::from([(HADES, 6_000), (620, 60), (440, 60)]))?);
            assert_eq!((row_count(c, "steam_playtime")?, shown(c, &steam)?), (1, 100 * H), "only games of the library");
            assert!(!steam_says(c, 5)?, "Steam was installed anew");
            assert!(!steam_says(c, 6_000)?);
            assert_eq!(shown(c, &steam)?, 100 * H);

            assert!(!set_steam_accounts(c, &[7, 3])?, "the same choice");
            assert_eq!(shown(c, &steam)?, 100 * H);
            assert!(set_steam_accounts(c, &[3])?);
            assert_eq!(shown(c, &steam)?, H, "without the other account's time");
            assert!(steam_says(c, 5 * 60)?);
            assert_eq!(shown(c, &steam)?, 5 * H);

            // No copy of it is left.
            c.execute("DELETE FROM games WHERE id = ?1", [&steam])?;
            assert!(!set_steam_minutes(c, &HashMap::new())?);
            assert_eq!(row_count(c, "steam_playtime")?, 0);
            c.execute("UPDATE library_settings SET steam_accounts_json = 'broken'", [])?;
            assert!(steam_accounts(c)?.is_empty());
            Ok(())
        })
    }

    #[test]
    fn one_more_account_takes_no_time_away() -> AppResult<()> {
        let db = Db::open_in_memory()?;
        db.run_blocking(|c| {
            let (_, ids) = insert_store_games(c, &[steam_hades()], 0)?;
            let id = &ids[0];
            set_steam_accounts(c, &[3])?;
            steam_says(c, 100 * 60)?;
            play(c, id, 200_000, 10 * H)?;
            assert_eq!(shown(c, id)?, 110 * H, "ten hours with Steam closed");

            assert!(set_steam_accounts(c, &[3, 7])?);
            assert!(!steam_says(c, 100 * 60)?, "that account never played it");
            assert_eq!(shown(c, id)?, 110 * H);
            assert!(set_steam_accounts(c, &[3, 7, 9])?);
            assert!(steam_says(c, 104 * 60)?);
            assert_eq!(shown(c, id)?, 110 * H, "four of the ten may be the ones that account has: never twice");

            assert!(set_steam_accounts(c, &[3, 7])?);
            assert_eq!(shown(c, id)?, 10 * H, "one is out: only what we recorded, until the next look");
            assert!(steam_says(c, 100 * 60)?);
            assert_eq!(shown(c, id)?, 100 * H);
            Ok(())
        })
    }

    #[test]
    fn a_rise_uses_up_only_its_own_time() -> AppResult<()> {
        // Steam's copy with 3 h of ours when Steam first said 100 h.
        let first_read = |case: fn(&mut Connection, &str) -> AppResult<()>| -> AppResult<()> {
            Db::open_in_memory()?.run_blocking(|c| {
                let (_, ids) = insert_store_games(c, &[steam_hades()], 0)?;
                play(c, &ids[0], 100_000, 3 * H)?;
                steam_says(c, 100 * 60)?;
                assert_eq!(shown(c, &ids[0])?, 100 * H);
                case(c, &ids[0])
            })
        };
        // Two sessions; Steam writes the first, then the second.
        first_read(|c, id| {
            play(c, id, 200_000, H)?;
            play(c, id, 300_000, H)?;
            assert_eq!(shown(c, id)?, 102 * H);
            steam_says(c, 101 * 60)?;
            assert_eq!(shown(c, id)?, 102 * H);
            steam_says(c, 102 * 60)?;
            assert_eq!(shown(c, id)?, 102 * H);
            Ok(())
        })?;
        // An hour while Steam was closed, then one it counted.
        first_read(|c, id| {
            play(c, id, 200_000, H)?;
            steam_says(c, 100 * 60)?;
            play(c, id, 300_000, H)?;
            steam_says(c, 101 * 60)?;
            assert_eq!(shown(c, id)?, 102 * H);
            Ok(())
        })?;
        // Steam writes while a session runs; a removed copy's hours are ours too.
        first_read(|c, id| {
            play(c, id, 200_000, H)?;
            steam_says(c, 101 * 60)?;
            let running = start_session(c, id, 300_000, SessionSource::App)?;
            touch_sessions(c, &[beat(running, 301_800, 1_800)])?;
            steam_says(c, 101 * 60 + 30)?;
            finish_session(c, running, 303_600, 3_600)?;
            assert_eq!(shown(c, id)?, 102 * H);
            remove_game(c, id, Hours::Keep, 400_000)?;
            let (_, again) = insert_store_games(c, &[steam_hades()], 500_000)?;
            assert_eq!(shown(c, &again[0])?, 102 * H);
            Ok(())
        })?;
        // 60 minutes for our 3 700 s.
        first_read(|c, id| {
            play(c, id, 200_000, 3_700)?;
            steam_says(c, 101 * 60)?;
            assert_eq!(shown(c, id)?, 101 * H);
            Ok(())
        })
    }

    #[test]
    fn editing_to_another_games_exe_is_a_conflict() -> AppResult<()> {
        let db = Db::open_in_memory()?;
        db.run_blocking(|c| {
            let (_, ids) = insert_games(c, &[new_game("A", "C:\\A.exe"), new_game("B", "C:\\B.exe")], 0)?;
            let details = GameDetails {
                title: "B".into(),
                exe_path: "c:\\a.exe".into(),
                install_dir: "C:\\".into(),
                launch_args: String::new(),
                launch_via_steam: false,
            };
            let result = update_details(c, &ids[1], &details, 1);
            assert!(matches!(result, Err(AppError::Conflict(_))));
            Ok(())
        })
    }

    #[test]
    fn a_moved_game_changes_both_paths_or_nothing() -> AppResult<()> {
        let db = Db::open_in_memory()?;
        db.run_blocking(|c| {
            let (_, ids) = insert_games(c, &[new_game("A", "C:\\Games\\A.exe"), new_game("B", "D:\\B\\b.exe")], 0)?;
            set_extras(c, &ids[0], Some("-dx11"), Some("not"), 1)?;
            let before = get_game(c, &ids[0])?;
            let moved = relocate_game(c, &before, "D:\\Games", "D:\\Games\\A.exe", false, 9)?;
            assert_eq!((moved.install_dir.as_str(), moved.exe_path.as_str(), moved.updated_at), ("D:\\Games", "D:\\Games\\A.exe", 9));
            assert_eq!((moved.launch_args.as_str(), moved.notes.as_str()), ("-dx11", "not"), "the rest stays");

            // `before` is out of date now: the record was changed meanwhile.
            let stale = relocate_game(c, &before, "E:\\X", "E:\\X\\A.exe", false, 10);
            assert!(matches!(stale, Err(AppError::InvalidCoded { ref code, .. }) if code.code == "move.recordChanged"), "{stale:?}");
            let taken = relocate_game(c, &moved, "D:\\B", "d:\\b\\B.EXE", false, 11);
            assert!(matches!(taken, Err(AppError::Conflict(_))));
            assert_eq!(get_game(c, &ids[0])?, moved, "nothing changed");
            Ok(())
        })
    }

    #[test]
    fn a_move_turns_off_store_launch_only_when_asked() -> AppResult<()> {
        let db = Db::open_in_memory()?;
        db.run_blocking(|c| {
            let (_, ids) = insert_games(c, &[new_game("A", "C:\\Games\\A.exe"), new_game("B", "C:\\B\\b.exe")], 0)?;
            for id in &ids {
                set_launch_via_store(c, id, false, true, 1)?;
            }
            let kept = relocate_game(c, &get_game(c, &ids[0])?, "D:\\Games", "D:\\Games\\A.exe", false, 2)?;
            assert!(kept.launch_via_store, "a store that follows the folder keeps starting it");
            let before = get_game(c, &ids[1])?;
            let off = relocate_game(c, &before, "D:\\B", "D:\\B\\b.exe", true, 3)?;
            assert!(!off.launch_via_store, "turned off with the new folder");
            assert_eq!((off.install_dir.as_str(), off.updated_at), ("D:\\B", 3));

            // A refused update (`before` names the old folder) changes neither.
            set_launch_via_store(c, &ids[1], false, true, 4)?;
            let stale = relocate_game(c, &before, "E:\\B", "E:\\B\\b.exe", true, 5);
            assert!(stale.is_err(), "{stale:?}");
            assert!(get_game(c, &ids[1])?.launch_via_store);
            Ok(())
        })
    }

    #[test]
    fn run_as_admin_settings_and_session_sources_are_stored() -> AppResult<()> {
        let db = Db::open_in_memory()?;
        db.run_blocking(|c| {
            let (_, ids) = insert_games(c, &[new_game("Repack", "C:\\R\\r.exe")], 0)?;
            assert!(!get_game(c, &ids[0])?.run_as_admin, "off by default");
            assert!(set_run_as_admin(c, &ids[0], true, 5)?.run_as_admin);
            assert!(matches!(set_run_as_admin(c, "missing", true, 5), Err(AppError::NotFound(_))));

            assert_eq!(library_settings(c)?, LibrarySettings { capture_external: true });
            set_library_settings(c, &LibrarySettings { capture_external: false })?;
            assert_eq!(library_settings(c)?, LibrarySettings { capture_external: false });

            let external = start_session(c, &ids[0], 100, SessionSource::External)?;
            let source: String = c.query_row("SELECT source FROM play_sessions WHERE id = ?1", [external], |r| r.get(0))?;
            assert_eq!(source, "external");
            Ok(())
        })
    }

    #[test]
    fn extras_are_stored_without_touching_the_rest() -> AppResult<()> {
        let db = Db::open_in_memory()?;
        db.run_blocking(|c| {
            let (_, ids) = insert_games(c, &[new_game("Hades", "C:\\H.exe")], 0)?;
            let game = set_extras(c, &ids[0], Some("-dx11"), Some("Yama: 1.2\nModlar kurulu"), 5)?;
            assert_eq!((game.launch_args.as_str(), game.notes.as_str()), ("-dx11", "Yama: 1.2\nModlar kurulu"));
            assert_eq!((game.title.as_str(), game.updated_at), ("Hades", 5));
            let game = set_extras(c, &ids[0], None, Some(""), 6)?;
            assert_eq!((game.launch_args.as_str(), game.notes.as_str()), ("-dx11", ""), "a note saved by itself leaves the arguments");
            assert!(matches!(set_extras(c, "missing", None, Some(""), 5), Err(AppError::NotFound(_))));
            Ok(())
        })
    }

    #[test]
    fn scan_roots_are_unique_ignoring_case() -> AppResult<()> {
        let db = Db::open_in_memory()?;
        db.run_blocking(|c| {
            add_scan_root(c, "D:\\Games", 1)?;
            add_scan_root(c, "d:\\games", 2)?;
            let roots = list_scan_roots(c)?;
            assert_eq!(roots.len(), 1);
            assert!(remove_scan_root(c, roots[0].id)?.is_empty());
            assert!(list_scan_roots(c)?.is_empty());
            Ok(())
        })
    }

    /// The folder and everything in it survives; only the record goes, for
    /// good (the file is opened again), and the answer is the list that is left.
    #[test]
    fn removing_a_scan_root_deletes_the_record_and_no_file() -> AppResult<()> {
        let dir = std::env::temp_dir().join(format!("vanta-root-{}", uuid::Uuid::new_v4()));
        let games = dir.join("Games");
        std::fs::create_dir_all(games.join("Hades"))?;
        std::fs::write(games.join("Hades").join("Hades.exe"), b"game")?;
        let file = dir.join("library.db");
        {
            let db = Db::open(&file)?;
            db.run_blocking(|c| {
                add_scan_root(c, &games.to_string_lossy(), 1)?;
                add_scan_root(c, "E:\\Other", 2)?;
                let id = list_scan_roots(c)?.into_iter().find(|r| r.path != "E:\\Other").map(|r| r.id).unwrap_or_default();
                let left = remove_scan_root(c, id)?;
                assert_eq!(left.iter().map(|r| r.path.as_str()).collect::<Vec<_>>(), ["E:\\Other"]);
                assert_eq!(remove_scan_root(c, id)?, left, "a second click changes nothing");
                Ok(())
            })?;
        }
        let left = Db::open(&file)?.run_blocking(|c| list_scan_roots(c))?;
        assert_eq!(left.len(), 1, "still gone after a restart");
        assert_eq!(std::fs::read(games.join("Hades").join("Hades.exe"))?, b"game");
        let _ = std::fs::remove_dir_all(&dir);
        Ok(())
    }

    #[test]
    fn ignored_paths_are_kept_once_and_can_be_taken_back() -> AppResult<()> {
        let db = Db::open_in_memory()?;
        db.run_blocking(|c| {
            add_ignored_path(c, "D:\\Games\\OBS Studio", 1)?;
            add_ignored_path(c, "d:\\games\\obs studio", 2)?;
            add_ignored_path(c, "D:\\Games\\Vortex 2", 3)?;
            let all = list_ignored_paths(c)?;
            assert_eq!(all.iter().map(|p| p.path.as_str()).collect::<Vec<_>>(), ["D:\\Games\\Vortex 2", "D:\\Games\\OBS Studio"]);
            let left = remove_ignored_path(c, all[1].id)?;
            assert_eq!(left.len(), 1);
            assert_eq!(left[0].path, "D:\\Games\\Vortex 2");
            Ok(())
        })
    }

    #[test]
    fn a_shortcuts_place_is_kept_and_goes_with_its_game() -> AppResult<()> {
        let db = Db::open_in_memory()?;
        db.run_blocking(|c| {
            let game = NewGame { title: "Hades".into(), exe_path: r"D:\Hades\h.exe".into(), install_dir: r"D:\Hades".into() };
            let (_, ids) = insert_games(c, &[game], 1)?;
            let id = &ids[0];
            assert_eq!(shortcut_path(c, id)?, None);
            set_shortcut_path(c, id, Some(r"C:\D\Hades.lnk"))?;
            set_shortcut_path(c, id, Some(r"C:\D\Hades (2).lnk"))?;
            assert_eq!(shortcut_path(c, id)?.as_deref(), Some(r"C:\D\Hades (2).lnk"));
            set_shortcut_path(c, id, None)?;
            assert_eq!(shortcut_path(c, id)?, None);
            set_shortcut_path(c, id, Some(r"C:\D\Hades.lnk"))?;
            remove_game(c, id, Hours::Forget, 2)?;
            assert_eq!(shortcut_path(c, id)?, None);
            Ok(())
        })
    }
}
