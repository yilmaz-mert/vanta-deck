//! SQL for cloud save: `game_save_configs`, `cloud_snapshots`,
//! `cloud_owed_backups`, `cloud_settings`, `cloud_playtime` — and read-only
//! access to the library's `games` and `play_sessions` tables (a documented
//! schema dependency, not a module import). Every function takes a `&Connection` and runs inside `Db::run`.
//!
//! Who writes a config: the user's choices (locations, automatic backup)
//! only through [`update_config`], which reads and writes in one turn; a
//! backup or restore only its own results ([`BackupMark`]). So a backup that
//! took minutes never puts back the settings it started with.

use std::collections::{HashMap, HashSet};

use rusqlite::{Connection, OptionalExtension, Row, params};

use super::discovery::{self, is_standalone};
use super::model::{CloudSettings, GameRef, SaveConfig, SaveError, SavePath, Snapshot};
use crate::core::error::{AppError, AppResult};
use crate::core::event_bus::PlaySpan;
use crate::core::store_roots::steam_mark;

// ── Settings ──────────────────────────────────────────────────────────────

pub const KEY_AUTO_BACKUP: &str = "auto_backup";
pub const KEY_KEEP_COUNT: &str = "keep_count";
pub const KEY_DELAY: &str = "backup_delay_secs";
pub const KEY_ROOT_FOLDER: &str = "root_folder_id";
pub const KEY_ACCOUNT_EMAIL: &str = "account_email";
pub const KEY_CONNECTED_AT: &str = "connected_at";
pub const KEY_LAST_SYNC: &str = "last_sync_at";
/// Google ended the connection, the user did not ([`lose_connection`]).
pub const KEY_CONNECTION_LOST: &str = "connection_lost";
/// Drive was scanned since this account was connected (`CloudSave::ensure_scanned`).
pub const KEY_SCANNED_AT: &str = "remote_scanned_at";
/// `ETag` of the Ludusavi manifest the local index was built from.
pub const KEY_MANIFEST_ETAG: &str = "manifest_etag";
/// When the manifest was last downloaded or confirmed unchanged (unix secs).
pub const KEY_MANIFEST_CHECKED: &str = "manifest_checked_at";

pub fn setting(c: &Connection, key: &str) -> AppResult<Option<String>> {
    Ok(c.query_row("SELECT value FROM cloud_settings WHERE key = ?1", [key], |r| r.get(0)).optional()?)
}

pub fn set_setting(c: &Connection, key: &str, value: &str) -> AppResult<()> {
    c.execute(
        "INSERT INTO cloud_settings (key, value) VALUES (?1, ?2) ON CONFLICT(key) DO UPDATE SET value = excluded.value",
        params![key, value],
    )?;
    Ok(())
}

pub fn delete_setting(c: &Connection, key: &str) -> AppResult<()> {
    c.execute("DELETE FROM cloud_settings WHERE key = ?1", [key])?;
    Ok(())
}

pub fn settings(c: &Connection) -> AppResult<CloudSettings> {
    let defaults = CloudSettings::default();
    let number = |key: &str, default: u32, max: u32| -> AppResult<u32> {
        Ok(setting(c, key)?.and_then(|v| v.parse().ok()).map_or(default, |v: u32| v.min(max)))
    };
    Ok(CloudSettings {
        auto_backup: setting(c, KEY_AUTO_BACKUP)?.is_none_or(|v| v != "0"),
        keep_count: number(KEY_KEEP_COUNT, defaults.keep_count, 20)?.max(1),
        backup_delay_secs: number(KEY_DELAY, defaults.backup_delay_secs, 600)?,
    })
}

pub fn save_settings(c: &mut Connection, s: &CloudSettings) -> AppResult<()> {
    let tx = c.transaction()?;
    set_setting(&tx, KEY_AUTO_BACKUP, if s.auto_backup { "1" } else { "0" })?;
    set_setting(&tx, KEY_KEEP_COUNT, &s.keep_count.clamp(1, 20).to_string())?;
    set_setting(&tx, KEY_DELAY, &s.backup_delay_secs.min(600).to_string())?;
    tx.commit()?;
    Ok(())
}

// ── Games (read-only) ─────────────────────────────────────────────────────

fn game_from_row(r: &Row<'_>) -> rusqlite::Result<GameRef> {
    Ok(GameRef { id: r.get(0)?, title: r.get(1)?, install_dir: r.get(2)? })
}

/// The subject of a backup: a library game, or the saves of a game that is
/// not installed (`sa-…` id, no install dir).
pub fn game(c: &Connection, id: &str) -> AppResult<GameRef> {
    if is_standalone(id) {
        return c
            .query_row("SELECT id, title, '' FROM standalone_saves WHERE id = ?1", [id], game_from_row)
            .optional()?
            .ok_or_else(|| AppError::NotFound("Kayıt arşivi".into()));
    }
    library_game(c, id)
}

/// A game of the library only.
pub fn library_game(c: &Connection, id: &str) -> AppResult<GameRef> {
    c.query_row("SELECT id, title, install_dir FROM games WHERE id = ?1", [id], game_from_row)
        .optional()?
        .ok_or_else(|| AppError::NotFound("Oyun".into()))
}

pub fn games(c: &Connection) -> AppResult<Vec<GameRef>> {
    let mut stmt = c.prepare("SELECT id, title, install_dir FROM games WHERE gone_at IS NULL ORDER BY title COLLATE NOCASE")?;
    let rows = stmt.query_map([], game_from_row)?.collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(rows)
}

// ── Configs ───────────────────────────────────────────────────────────────

fn config_from_row(r: &Row<'_>) -> rusqlite::Result<(SaveConfig, String)> {
    Ok((
        SaveConfig {
            game_id: r.get(0)?,
            manifest_name: r.get(1)?,
            paths: Vec::new(),
            auto_backup: r.get::<_, i64>(3)? != 0,
            drive_folder_id: r.get(4)?,
            last_local_hash: r.get(5)?,
            last_fingerprint: r.get(6)?,
            last_backup_at: r.get(7)?,
            last_error: r.get::<_, Option<String>>(8)?.map(SaveError::from_column),
            ignored: r.get::<_, i64>(9)? != 0,
        },
        r.get(2)?,
    ))
}

fn with_paths((mut config, json): (SaveConfig, String)) -> SaveConfig {
    config.paths = serde_json::from_str::<Vec<SavePath>>(&json).unwrap_or_default();
    config
}

const CONFIG_COLUMNS: &str = "game_id, manifest_name, paths_json, auto_backup, drive_folder_id, last_local_hash, last_fingerprint, last_backup_at, last_error, ignored";
/// The same columns read from `standalone_saves`: no manifest choice, no
/// automatic backup (no game ever exits), never ignored.
const STANDALONE_COLUMNS: &str = "id, NULL, paths_json, 0, drive_folder_id, last_local_hash, last_fingerprint, last_backup_at, last_error, 0";

pub fn config(c: &Connection, game_id: &str) -> AppResult<Option<SaveConfig>> {
    let sql = if is_standalone(game_id) {
        format!("SELECT {STANDALONE_COLUMNS} FROM standalone_saves WHERE id = ?1")
    } else {
        format!("SELECT {CONFIG_COLUMNS} FROM game_save_configs WHERE game_id = ?1")
    };
    Ok(c.query_row(&sql, [game_id], config_from_row).optional()?.map(with_paths))
}

pub fn configs(c: &Connection) -> AppResult<HashMap<String, SaveConfig>> {
    let sql = format!("SELECT {CONFIG_COLUMNS} FROM game_save_configs");
    let mut stmt = c.prepare(&sql)?;
    let rows = stmt.query_map([], config_from_row)?.collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(rows.into_iter().map(with_paths).map(|cfg| (cfg.game_id.clone(), cfg)).collect())
}

/// Reads, changes and writes one config without anything in between, so
/// whatever else changed it meanwhile is neither lost nor undone.
pub fn update_config(c: &Connection, game_id: &str, now: i64, change: impl FnOnce(&mut SaveConfig)) -> AppResult<SaveConfig> {
    let mut cfg = config(c, game_id)?.unwrap_or_else(|| SaveConfig::new(game_id));
    change(&mut cfg);
    save_config(c, &cfg, now)?;
    Ok(cfg)
}

/// The whole row. Only for a config read in the same turn ([`update_config`]).
pub(super) fn save_config(c: &Connection, cfg: &SaveConfig, now: i64) -> AppResult<()> {
    let paths = serde_json::to_string(&cfg.paths).map_err(|e| AppError::InvalidInput(e.to_string()))?;
    let last_error = cfg.last_error.as_ref().map(SaveError::to_column).transpose()?;
    if is_standalone(&cfg.game_id) {
        // The row (with its title) is created by `upsert_standalone`.
        c.execute(
            "UPDATE standalone_saves SET paths_json = ?2, drive_folder_id = ?3, last_local_hash = ?4,
                last_fingerprint = ?5, last_backup_at = ?6, last_error = ?7, updated_at = ?8 WHERE id = ?1",
            params![
                cfg.game_id,
                paths,
                cfg.drive_folder_id,
                cfg.last_local_hash,
                cfg.last_fingerprint,
                cfg.last_backup_at,
                last_error,
                now
            ],
        )?;
        return Ok(());
    }
    c.execute(
        "INSERT INTO game_save_configs (game_id, manifest_name, paths_json, auto_backup, drive_folder_id,
            last_local_hash, last_fingerprint, last_backup_at, last_error, updated_at, ignored)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)
         ON CONFLICT(game_id) DO UPDATE SET manifest_name = excluded.manifest_name, paths_json = excluded.paths_json,
            auto_backup = excluded.auto_backup, drive_folder_id = excluded.drive_folder_id,
            last_local_hash = excluded.last_local_hash, last_fingerprint = excluded.last_fingerprint,
            last_backup_at = excluded.last_backup_at, last_error = excluded.last_error, updated_at = excluded.updated_at",
        params![
            cfg.game_id,
            cfg.manifest_name,
            paths,
            i64::from(cfg.auto_backup),
            cfg.drive_folder_id,
            cfg.last_local_hash,
            cfg.last_fingerprint,
            cfg.last_backup_at,
            last_error,
            now,
            i64::from(cfg.ignored)
        ],
    )?;
    Ok(())
}

/// The user's choice. With [`auto_ignore`], the only writers of `ignored` on
/// an existing row.
pub fn set_ignored(c: &Connection, game_id: &str, ignored: bool, now: i64) -> AppResult<()> {
    c.execute(
        "INSERT INTO game_save_configs (game_id, ignored, ignore_decided, updated_at) VALUES (?1, ?2, 1, ?3)
         ON CONFLICT(game_id) DO UPDATE SET ignored = excluded.ignored, ignore_decided = 1, updated_at = excluded.updated_at",
        params![game_id, i64::from(ignored), now],
    )?;
    Ok(())
}

/// Excludes an online game, unless that was already decided or the game has
/// save paths. `true` when it was excluded now.
pub fn auto_ignore(c: &Connection, game_id: &str, now: i64) -> AppResult<bool> {
    let changed = c.execute(
        "INSERT INTO game_save_configs (game_id, ignored, ignore_decided, updated_at) VALUES (?1, 1, 1, ?2)
         ON CONFLICT(game_id) DO UPDATE SET ignored = 1, ignore_decided = 1, updated_at = excluded.updated_at
         WHERE ignore_decided = 0 AND paths_json = '[]'",
        params![game_id, now],
    )?;
    Ok(changed > 0)
}

/// The user configured this game by hand: the online check leaves it alone.
pub fn mark_ignore_decided(c: &Connection, game_id: &str) -> AppResult<()> {
    c.execute("UPDATE game_save_configs SET ignore_decided = 1 WHERE game_id = ?1", [game_id])?;
    Ok(())
}

/// The Steam app id the library read from the local manifest.
pub fn steam_app_id(c: &Connection, game_id: &str) -> AppResult<Option<u32>> {
    let id = c.query_row("SELECT steam_app_id FROM games WHERE id = ?1", [game_id], |r| r.get(0)).optional()?;
    Ok(id.flatten())
}

/// Why a backup failed. A restore that was cut off stays the thing to say: the
/// saves are still mixed, whatever became of a backup of them.
pub fn set_backup_error(c: &Connection, game_id: &str, error: &str, now: i64) -> AppResult<()> {
    let Some(cfg) = config(c, game_id)? else { return Ok(()) };
    if matches!(cfg.last_error, Some(SaveError::RestoreCut { .. })) {
        return Ok(());
    }
    let (table, key) = config_table(game_id);
    c.execute(&format!("UPDATE {table} SET last_error = ?2, updated_at = ?3 WHERE {key} = ?1"), params![game_id, error, now])?;
    Ok(())
}

// ── What a backup or restore found out ────────────────────────────────────

/// What this PC's saves are now known to be. Writes no choice of the user's:
/// locations and automatic backup may have changed while the job ran.
#[derive(Debug, Clone, Copy)]
pub struct BackupMark<'a> {
    pub game_id: &'a str,
    pub folder_id: &'a str,
    pub local_hash: &'a str,
    pub fingerprint: &'a str,
    /// When the newest snapshot with these contents was made.
    pub at: i64,
}

fn mark_backed_up(c: &Connection, mark: &BackupMark<'_>, now: i64) -> AppResult<()> {
    let (table, key) = config_table(mark.game_id);
    c.execute(
        &format!(
            "UPDATE {table} SET drive_folder_id = ?2, last_local_hash = ?3, last_fingerprint = ?4,
                last_backup_at = max(coalesce(last_backup_at, 0), ?5), last_error = NULL, updated_at = ?6 WHERE {key} = ?1"
        ),
        params![mark.game_id, mark.folder_id, mark.local_hash, mark.fingerprint, mark.at, now],
    )?;
    Ok(())
}

/// The saves are what was backed up last: only their cheap digest may have moved.
pub fn record_unchanged(c: &Connection, game_id: &str, fingerprint: &str, now: i64) -> AppResult<()> {
    let (table, key) = config_table(game_id);
    c.execute(
        &format!("UPDATE {table} SET last_fingerprint = ?2, last_error = NULL, updated_at = ?3 WHERE {key} = ?1"),
        params![game_id, fingerprint, now],
    )?;
    Ok(())
}

/// The table (and its id column) a game's config is in.
fn config_table(game_id: &str) -> (&'static str, &'static str) {
    if is_standalone(game_id) { ("standalone_saves", "id") } else { ("game_save_configs", "game_id") }
}

// ── Backups a closed game is owed ─────────────────────────────────────────

/// `game_id` closed (or a rule asked): its saves are owed a backup from now on.
pub fn owe_backup(c: &Connection, game_id: &str, requested: bool, now: i64) -> AppResult<()> {
    c.execute(
        "INSERT INTO cloud_owed_backups (game_id, requested, owed_at) VALUES (?1, ?2, ?3)
         ON CONFLICT(game_id) DO UPDATE SET requested = max(requested, excluded.requested), owed_at = excluded.owed_at",
        params![game_id, i64::from(requested), now],
    )?;
    Ok(())
}

/// Games owed a backup and whether a rule asked for it, oldest first.
pub fn owed_backups(c: &Connection) -> AppResult<Vec<(String, bool)>> {
    let mut stmt = c.prepare("SELECT game_id, requested FROM cloud_owed_backups ORDER BY owed_at, game_id")?;
    let rows = stmt.query_map([], |r| Ok((r.get(0)?, r.get::<_, i64>(1)? != 0)))?.collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(rows)
}

/// A backup that began at `since` settled what was owed until then; a game
/// that closed again while it ran is owed another one.
pub fn settle_backup(c: &Connection, game_id: &str, since: i64) -> AppResult<()> {
    c.execute("DELETE FROM cloud_owed_backups WHERE game_id = ?1 AND owed_at <= ?2", params![game_id, since])?;
    Ok(())
}

/// The game is not to be backed up any more (switched off, ignored).
pub fn forget_owed_backup(c: &Connection, game_id: &str) -> AppResult<()> {
    c.execute("DELETE FROM cloud_owed_backups WHERE game_id = ?1", [game_id])?;
    Ok(())
}

// ── Saves of games that are not installed ─────────────────────────────────

/// Every standalone entry, by title.
pub fn standalones(c: &Connection) -> AppResult<Vec<GameRef>> {
    let mut stmt = c.prepare("SELECT id, title, '' FROM standalone_saves ORDER BY title COLLATE NOCASE")?;
    let rows = stmt.query_map([], game_from_row)?.collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(rows)
}

/// Adds a standalone entry, or refreshes its title and locations. An entry
/// with no `paths` keeps the ones it has.
pub fn upsert_standalone(c: &Connection, id: &str, title: &str, paths: &[SavePath], now: i64) -> AppResult<()> {
    if !discovery::is_standalone(id) {
        return Err(AppError::InvalidInput("Geçersiz arşiv kimliği".into()));
    }
    let json = serde_json::to_string(paths).map_err(|e| AppError::InvalidInput(e.to_string()))?;
    c.execute(
        "INSERT INTO standalone_saves (id, title, paths_json, updated_at) VALUES (?1, ?2, ?3, ?4)
         ON CONFLICT(id) DO UPDATE SET title = excluded.title, updated_at = excluded.updated_at,
            paths_json = CASE WHEN excluded.paths_json = '[]' THEN paths_json ELSE excluded.paths_json END",
        params![id, title, json, now],
    )?;
    Ok(())
}

pub fn delete_standalone(c: &Connection, id: &str) -> AppResult<()> {
    c.execute("DELETE FROM standalone_saves WHERE id = ?1", [id])?;
    Ok(())
}

/// Drops entries a new scan no longer finds, unless they have a backup.
pub fn prune_standalones(c: &Connection, found: &[String]) -> AppResult<()> {
    for entry in standalones(c)? {
        if !found.contains(&entry.id) {
            c.execute(
                "DELETE FROM standalone_saves WHERE id = ?1 AND last_backup_at IS NULL AND drive_folder_id IS NULL
                    AND NOT EXISTS (SELECT 1 FROM cloud_snapshots WHERE game_id = ?1)",
                [&entry.id],
            )?;
        }
    }
    Ok(())
}

// ── Snapshots ─────────────────────────────────────────────────────────────

fn snapshot_from_row(r: &Row<'_>) -> rusqlite::Result<Snapshot> {
    Ok(Snapshot {
        id: r.get(0)?,
        game_id: r.get(1)?,
        game_title: r.get(2)?,
        file_name: r.get(3)?,
        created_at: r.get(4)?,
        size_bytes: u64::try_from(r.get::<_, i64>(5)?).unwrap_or(0),
        file_count: u32::try_from(r.get::<_, i64>(6)?).unwrap_or(0),
        sha256: r.get(7)?,
        content_hash: r.get(8)?,
    })
}

const SNAPSHOT_COLUMNS: &str = "id, game_id, game_title, file_name, created_at, size_bytes, file_count, sha256, content_hash";

/// A snapshot to cache, with the Drive folder it lives in.
pub struct SnapshotRow<'a> {
    pub snapshot: &'a Snapshot,
    pub folder_id: &'a str,
}

fn insert_snapshot(c: &Connection, row: &SnapshotRow<'_>) -> AppResult<()> {
    let s = row.snapshot;
    c.execute(
        "INSERT OR REPLACE INTO cloud_snapshots (id, game_id, game_title, folder_id, file_name, created_at,
            size_bytes, sha256, content_hash, file_count)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
        params![
            s.id,
            s.game_id,
            s.game_title,
            row.folder_id,
            s.file_name,
            s.created_at,
            i64::try_from(s.size_bytes).unwrap_or(i64::MAX),
            s.sha256,
            s.content_hash,
            i64::from(s.file_count)
        ],
    )?;
    Ok(())
}

pub fn snapshots(c: &Connection, game_id: &str) -> AppResult<Vec<Snapshot>> {
    let sql = format!("SELECT {SNAPSHOT_COLUMNS} FROM cloud_snapshots WHERE game_id = ?1 ORDER BY created_at DESC, id");
    let mut stmt = c.prepare(&sql)?;
    let rows = stmt.query_map([game_id], snapshot_from_row)?.collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(rows)
}

pub fn snapshot(c: &Connection, id: &str) -> AppResult<Option<Snapshot>> {
    let sql = format!("SELECT {SNAPSHOT_COLUMNS} FROM cloud_snapshots WHERE id = ?1");
    Ok(c.query_row(&sql, [id], snapshot_from_row).optional()?)
}

pub fn snapshot_counts(c: &Connection) -> AppResult<HashMap<String, u32>> {
    let mut stmt = c.prepare("SELECT game_id, COUNT(*) FROM cloud_snapshots GROUP BY game_id")?;
    let rows = stmt
        .query_map([], |r| Ok((r.get::<_, String>(0)?, u32::try_from(r.get::<_, i64>(1)?).unwrap_or(0))))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(rows.into_iter().collect())
}

/// Snapshots whose game is not in the library, newest first.
pub fn orphan_snapshots(c: &Connection) -> AppResult<Vec<Snapshot>> {
    let sql = format!(
        "SELECT {SNAPSHOT_COLUMNS} FROM cloud_snapshots WHERE game_id NOT IN (SELECT id FROM games WHERE gone_at IS NULL) ORDER BY created_at DESC, id"
    );
    let mut stmt = c.prepare(&sql)?;
    let rows = stmt.query_map([], snapshot_from_row)?.collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(rows)
}

/// Whether a cached version of `game_id` itself holds these saves.
pub fn has_version(c: &Connection, game_id: &str, content_hash: &str) -> AppResult<bool> {
    let sql = "SELECT 1 FROM cloud_snapshots WHERE game_id = ?1 AND content_hash = ?2 LIMIT 1";
    Ok(c.query_row(sql, [game_id, content_hash], |_| Ok(())).optional()?.is_some())
}

/// The backups of `game_id` in `folder` are not there any more.
pub fn forget_folder(c: &Connection, game_id: &str, folder: &str) -> AppResult<()> {
    c.execute("DELETE FROM cloud_snapshots WHERE game_id = ?1 AND folder_id = ?2", [game_id, folder])?;
    Ok(())
}

/// Drive labels `folder` for `owner` now (another PC took it over): the
/// versions cached there as `game_id`'s are `owner`'s.
pub fn hand_over_folder(c: &Connection, game_id: &str, folder: &str, owner: &str) -> AppResult<()> {
    c.execute("UPDATE cloud_snapshots SET game_id = ?3 WHERE game_id = ?1 AND folder_id = ?2", [game_id, folder, owner])?;
    Ok(())
}

/// Every Drive folder the cached snapshots of `game_id` lie in.
pub fn snapshot_folders(c: &Connection, game_id: &str) -> AppResult<Vec<String>> {
    let mut stmt = c.prepare("SELECT DISTINCT folder_id FROM cloud_snapshots WHERE game_id = ?1 ORDER BY folder_id")?;
    let rows = stmt.query_map([game_id], |r| r.get(0))?.collect::<rusqlite::Result<Vec<String>>>()?;
    Ok(rows)
}

/// Whether `game_id` is a game of the library (one set aside is not).
pub fn in_library(c: &Connection, game_id: &str) -> AppResult<bool> {
    Ok(c.query_row("SELECT 1 FROM games WHERE id = ?1 AND gone_at IS NULL", [game_id], |_| Ok(())).optional()?.is_some())
}

/// The Drive folders library games keep their backups in: the one their
/// config knows and every one their cached snapshots lie in.
pub fn library_folders(c: &Connection) -> AppResult<HashSet<String>> {
    let mut stmt = c.prepare(
        "SELECT drive_folder_id FROM game_save_configs
            WHERE drive_folder_id IS NOT NULL AND game_id IN (SELECT id FROM games WHERE gone_at IS NULL)
         UNION SELECT folder_id FROM cloud_snapshots WHERE game_id IN (SELECT id FROM games WHERE gone_at IS NULL)",
    )?;
    let rows = stmt.query_map([], |r| r.get(0))?.collect::<rusqlite::Result<HashSet<String>>>()?;
    Ok(rows)
}

/// `game_id`'s backups went to the Drive trash (`folders`): its cached
/// versions and their playtime go, and its config forgets Drive, so its next
/// backup uploads again.
pub fn forget_backups(c: &mut Connection, game_id: &str, folders: &[String], now: i64) -> AppResult<()> {
    let tx = c.transaction()?;
    tx.execute("DELETE FROM cloud_snapshots WHERE game_id = ?1", [game_id])?;
    for folder in folders {
        tx.execute("DELETE FROM cloud_playtime WHERE folder_id = ?1", [folder])?;
    }
    let (table, key) = config_table(game_id);
    tx.execute(
        &format!(
            "UPDATE {table} SET drive_folder_id = NULL, last_local_hash = NULL, last_backup_at = NULL, updated_at = ?2 WHERE {key} = ?1"
        ),
        params![game_id, now],
    )?;
    tx.commit()?;
    Ok(())
}

/// The cached snapshots of `from` are `to`'s now (its folder was adopted, or
/// they were moved into `folder`); an uninstalled-save entry `from` goes, and
/// a game set aside backs up anew should it come back.
pub fn move_snapshots(c: &mut Connection, from: &str, to: &str, title: &str, folder: Option<&str>) -> AppResult<()> {
    let tx = c.transaction()?;
    tx.execute(
        "UPDATE cloud_snapshots SET game_id = ?2, game_title = ?3, folder_id = COALESCE(?4, folder_id) WHERE game_id = ?1",
        params![from, to, title, folder],
    )?;
    delete_standalone(&tx, from)?;
    tx.execute(
        "UPDATE game_save_configs SET drive_folder_id = NULL, last_local_hash = NULL, last_backup_at = NULL WHERE game_id = ?1",
        [from],
    )?;
    tx.commit()?;
    Ok(())
}

/// The Drive folder of one cached snapshot.
pub fn folder_of_snapshot(c: &Connection, snapshot_id: &str) -> AppResult<Option<String>> {
    Ok(c.query_row("SELECT folder_id FROM cloud_snapshots WHERE id = ?1", [snapshot_id], |r| r.get(0)).optional()?)
}

// ── Playtime ──────────────────────────────────────────────────────────────

/// The library's finished sessions of `game_id`, oldest first (read only:
/// the library writes them, also the ones cloud save finds on Drive). Each says
/// which Steam app counted it: its own word, else what its copy is now; one
/// from Drive knows only what it was told there.
pub fn local_sessions(c: &Connection, game_id: &str) -> AppResult<Vec<PlaySpan>> {
    let mut stmt = c.prepare(
        "SELECT s.started_at, s.ended_at, s.duration_secs, s.steam_app, s.source, g.store, g.steam_app_id, g.install_dir
         FROM play_sessions s JOIN games g ON g.id = s.game_id
         WHERE s.game_id = ?1 AND s.ended_at IS NOT NULL AND s.duration_secs IS NOT NULL ORDER BY s.started_at",
    )?;
    let rows = stmt
        .query_map([game_id], |r| {
            let own: Option<u32> = r.get(3)?;
            let steam_app = if own.is_some() || r.get::<_, String>(4)? == "cloud" {
                own
            } else {
                steam_mark(r.get::<_, Option<String>>(5)?.as_deref(), r.get(6)?, &r.get::<_, String>(7)?)
            };
            Ok(PlaySpan { started_at: r.get(0)?, ended_at: r.get(1)?, duration_secs: r.get(2)?, steam_app })
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(rows)
}

pub fn set_folder_playtime(c: &Connection, folder_id: &str, total_secs: u64, sessions: usize) -> AppResult<()> {
    c.execute(
        "INSERT INTO cloud_playtime (folder_id, total_secs, sessions) VALUES (?1, ?2, ?3)
         ON CONFLICT(folder_id) DO UPDATE SET total_secs = excluded.total_secs, sessions = excluded.sessions",
        params![folder_id, i64::try_from(total_secs).unwrap_or(i64::MAX), i64::try_from(sessions).unwrap_or(i64::MAX)],
    )?;
    Ok(())
}

/// Replaces the playtime cache with what a Drive scan found: (folder, total, sessions).
pub fn replace_playtime(c: &mut Connection, rows: &[(String, u64, usize)]) -> AppResult<()> {
    let tx = c.transaction()?;
    tx.execute("DELETE FROM cloud_playtime", [])?;
    for (folder, total, sessions) in rows {
        set_folder_playtime(&tx, folder, *total, *sessions)?;
    }
    tx.commit()?;
    Ok(())
}

/// Folders with playtime and the title `title` that belong to no game this PC
/// ever had, but `own` (another PC's, or an earlier install's).
pub fn playtime_folders_elsewhere(c: &Connection, title: &str, own: &str) -> AppResult<Vec<String>> {
    let mut stmt = c.prepare(
        "SELECT DISTINCT s.folder_id FROM cloud_snapshots s JOIN cloud_playtime p ON p.folder_id = s.folder_id
         WHERE s.game_title = ?1 AND s.folder_id <> ?2 AND s.game_id NOT IN (SELECT id FROM games) ORDER BY s.folder_id",
    )?;
    let rows = stmt.query_map([title, own], |r| r.get(0))?.collect::<rusqlite::Result<Vec<String>>>()?;
    Ok(rows)
}

/// Played time on Drive of each game with cached snapshots (by their folder).
pub fn playtime_by_game(c: &Connection) -> AppResult<HashMap<String, u64>> {
    let mut stmt = c.prepare(
        "SELECT s.game_id, MAX(p.total_secs) FROM cloud_snapshots s JOIN cloud_playtime p ON p.folder_id = s.folder_id GROUP BY s.game_id",
    )?;
    let rows = stmt
        .query_map([], |r| Ok((r.get::<_, String>(0)?, u64::try_from(r.get::<_, i64>(1)?).unwrap_or(0))))?
        .collect::<rusqlite::Result<HashMap<_, _>>>()?;
    Ok(rows)
}

/// Records a verified upload in one transaction: the new hashes and folder,
/// the snapshot row, and the rows of pruned snapshots. Versions cached from
/// another folder go: that one is not the game's any more.
pub fn record_backup(c: &mut Connection, mark: &BackupMark<'_>, uploaded: &Snapshot, pruned: &[String], now: i64) -> AppResult<()> {
    let tx = c.transaction()?;
    mark_backed_up(&tx, mark, now)?;
    tx.execute("DELETE FROM cloud_snapshots WHERE game_id = ?1 AND folder_id <> ?2", [mark.game_id, mark.folder_id])?;
    insert_snapshot(&tx, &SnapshotRow { snapshot: uploaded, folder_id: mark.folder_id })?;
    for id in pruned {
        tx.execute("DELETE FROM cloud_snapshots WHERE id = ?1", [id])?;
    }
    set_setting(&tx, KEY_LAST_SYNC, &now.to_string())?;
    tx.commit()?;
    Ok(())
}

/// Drive already has exactly these saves as its newest snapshot (the account
/// was connected again): nothing was uploaded, the game is up to date, and
/// its versions (`stored`, all of them) are known again.
pub fn record_current(c: &mut Connection, mark: &BackupMark<'_>, stored: &[Snapshot], now: i64) -> AppResult<()> {
    let tx = c.transaction()?;
    mark_backed_up(&tx, mark, now)?;
    tx.execute("DELETE FROM cloud_snapshots WHERE game_id = ?1", [mark.game_id])?;
    for snapshot in stored {
        insert_snapshot(&tx, &SnapshotRow { snapshot, folder_id: mark.folder_id })?;
    }
    tx.commit()?;
    Ok(())
}

/// Replaces the whole snapshot cache with what a Drive scan found. A game
/// whose last backup is not among it (deleted on Drive) is not backed up any
/// more: its next backup uploads again.
pub fn replace_snapshots(c: &mut Connection, rows: &[SnapshotRow<'_>], folders: &[(String, String)], now: i64) -> AppResult<()> {
    let tx = c.transaction()?;
    tx.execute("DELETE FROM cloud_snapshots", [])?;
    for row in rows {
        insert_snapshot(&tx, row)?;
    }
    // Remember each library game's folder (game_id, folder_id).
    for (game_id, folder_id) in folders {
        let sql = if is_standalone(game_id) {
            "UPDATE standalone_saves SET drive_folder_id = ?2, updated_at = ?3 WHERE id = ?1"
        } else {
            "UPDATE game_save_configs SET drive_folder_id = ?2, updated_at = ?3 WHERE game_id = ?1"
        };
        tx.execute(sql, params![game_id, folder_id, now])?;
    }
    for (table, key) in [("game_save_configs", "game_id"), ("standalone_saves", "id")] {
        let versions = format!("SELECT 1 FROM cloud_snapshots s WHERE s.game_id = {table}.{key}");
        tx.execute(
            &format!("UPDATE {table} SET last_local_hash = NULL WHERE NOT EXISTS ({versions} AND s.content_hash = {table}.last_local_hash)"),
            [],
        )?;
        tx.execute(&format!("UPDATE {table} SET last_backup_at = NULL WHERE NOT EXISTS ({versions})"), [])?;
    }
    tx.commit()?;
    Ok(())
}

/// `account` is connected now. Another account's folder ids and snapshots
/// mean nothing to it.
pub fn connect_account(c: &mut Connection, account: &str, now: i64) -> AppResult<()> {
    let tx = c.transaction()?;
    if setting(&tx, KEY_ACCOUNT_EMAIL)?.is_some_and(|prev| prev != account) {
        forget_account(&tx)?;
    }
    set_setting(&tx, KEY_ACCOUNT_EMAIL, account)?;
    set_setting(&tx, KEY_CONNECTED_AT, &now.to_string())?;
    delete_setting(&tx, KEY_CONNECTION_LOST)?;
    tx.commit()?;
    Ok(())
}

/// Google ended the connection (revoked or expired grant): the same as a
/// disconnect, but games that close from now on are still owed a backup.
/// Nothing when no account is connected: a job that fails after the user
/// disconnected did not lose anything.
pub fn lose_connection(c: &mut Connection) -> AppResult<()> {
    let tx = c.transaction()?;
    if setting(&tx, KEY_ACCOUNT_EMAIL)?.is_none() {
        return Ok(());
    }
    forget_account(&tx)?;
    set_setting(&tx, KEY_CONNECTION_LOST, "1")?;
    tx.commit()?;
    Ok(())
}

/// Whether a backup has somewhere to go, now or once the user connects
/// again: an account is connected, or its connection was lost.
pub fn wants_backups(c: &Connection) -> AppResult<bool> {
    Ok(setting(c, KEY_ACCOUNT_EMAIL)?.is_some() || setting(c, KEY_CONNECTION_LOST)?.is_some())
}

/// Forgets everything tied to the Drive account (the user disconnected).
pub fn clear_remote_state(c: &mut Connection) -> AppResult<()> {
    let tx = c.transaction()?;
    forget_account(&tx)?;
    tx.commit()?;
    Ok(())
}

fn forget_account(tx: &Connection) -> AppResult<()> {
    tx.execute("DELETE FROM cloud_snapshots", [])?;
    tx.execute("DELETE FROM cloud_playtime", [])?;
    tx.execute("UPDATE game_save_configs SET drive_folder_id = NULL, last_local_hash = NULL", [])?;
    tx.execute("UPDATE standalone_saves SET drive_folder_id = NULL, last_local_hash = NULL", [])?;
    for key in [KEY_ROOT_FOLDER, KEY_ACCOUNT_EMAIL, KEY_CONNECTED_AT, KEY_LAST_SYNC, KEY_SCANNED_AT, KEY_CONNECTION_LOST] {
        delete_setting(tx, key)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::db::Db;
    use crate::modules::cloud_save::model::PathSource;

    fn db_with_game() -> AppResult<Db> {
        let db = Db::open_in_memory()?;
        db.run_blocking(|c| {
            c.execute(
                "INSERT INTO games (id, title, exe_path, install_dir, added_at, updated_at) VALUES ('g1', 'Hades', 'C:\\G\\h.exe', 'C:\\G', 0, 0)",
                [],
            )?;
            Ok(())
        })?;
        Ok(db)
    }

    fn snap(id: &str, game: &str, at: i64) -> Snapshot {
        Snapshot {
            id: id.into(),
            game_id: game.into(),
            game_title: "T".into(),
            file_name: format!("{id}.tar.zst"),
            created_at: at,
            size_bytes: 10,
            file_count: 1,
            sha256: "s".into(),
            content_hash: "c".into(),
        }
    }

    #[test]
    fn settings_default_then_clamp() -> AppResult<()> {
        let db = Db::open_in_memory()?;
        db.run_blocking(|c| {
            assert_eq!(settings(c)?, CloudSettings::default());
            save_settings(c, &CloudSettings { auto_backup: false, keep_count: 99, backup_delay_secs: 9_999 })?;
            assert_eq!(settings(c)?, CloudSettings { auto_backup: false, keep_count: 20, backup_delay_secs: 600 });
            save_settings(c, &CloudSettings { auto_backup: true, keep_count: 0, backup_delay_secs: 0 })?;
            assert_eq!(settings(c)?.keep_count, 1);
            Ok(())
        })
    }

    #[test]
    fn configs_round_trip_their_paths() -> AppResult<()> {
        let db = db_with_game()?;
        db.run_blocking(|c| {
            assert_eq!(config(c, "g1")?, None);
            let mut cfg = SaveConfig::new("g1");
            cfg.paths = vec![SavePath { template: "%APPDATA%/Hades".into(), source: PathSource::Manifest }];
            cfg.manifest_name = Some("Hades".into());
            save_config(c, &cfg, 1)?;
            assert_eq!(config(c, "g1")?, Some(cfg.clone()));
            cfg.auto_backup = false;
            save_config(c, &cfg, 2)?;
            assert_eq!(configs(c)?.get("g1").map(|x| x.auto_backup), Some(false));
            Ok(())
        })
    }

    #[test]
    fn a_backup_records_the_snapshot_and_drops_pruned_rows() -> AppResult<()> {
        let db = db_with_game()?;
        db.run_blocking(|c| {
            update_config(c, "g1", 1, |_| {})?;
            let mark = BackupMark { game_id: "g1", folder_id: "f", local_hash: "h", fingerprint: "p", at: 1 };
            record_backup(c, &mark, &snap("old", "g1", 1), &[], 1)?;
            record_backup(c, &BackupMark { at: 2, ..mark }, &snap("new", "g1", 2), &["old".into()], 2)?;
            let ids: Vec<String> = snapshots(c, "g1")?.into_iter().map(|s| s.id).collect();
            assert_eq!(ids, vec!["new".to_owned()]);
            assert_eq!(setting(c, KEY_LAST_SYNC)?.as_deref(), Some("2"));
            let cfg = config(c, "g1")?.ok_or_else(|| AppError::NotFound("cfg".into()))?;
            assert_eq!((cfg.last_local_hash.as_deref(), cfg.drive_folder_id.as_deref(), cfg.last_backup_at), (Some("h"), Some("f"), Some(2)));
            Ok(())
        })
    }

    /// A backup used to write back the whole config it had loaded minutes
    /// before: a folder added or a switch changed meanwhile was undone.
    #[test]
    fn a_finishing_backup_keeps_what_the_user_changed_meanwhile() -> AppResult<()> {
        let db = db_with_game()?;
        let path = |t: &str| SavePath { template: t.into(), source: PathSource::Manual };
        db.run_blocking(|c| {
            update_config(c, "g1", 1, |cfg| cfg.paths = vec![path("%APPDATA%/Old")])?;
            set_backup_error(c, "g1", "earlier", 1)?;

            // While it uploads: another location, automatic backup off.
            update_config(c, "g1", 2, |cfg| {
                cfg.paths.push(path("D:/New"));
                cfg.auto_backup = false;
                cfg.manifest_name = Some("Hades".into());
            })?;
            let mark = BackupMark { game_id: "g1", folder_id: "f", local_hash: "h", fingerprint: "p", at: 3 };
            record_backup(c, &mark, &snap("s", "g1", 3), &[], 3)?;
            record_unchanged(c, "g1", "p2", 4)?;
            record_current(c, &BackupMark { local_hash: "h2", ..mark }, &[snap("s", "g1", 3)], 5)?;

            let cfg = config(c, "g1")?.ok_or_else(|| AppError::NotFound("cfg".into()))?;
            assert_eq!(cfg.paths, [path("%APPDATA%/Old"), path("D:/New")]);
            assert_eq!((cfg.auto_backup, cfg.manifest_name.as_deref()), (false, Some("Hades")));
            assert_eq!((cfg.last_local_hash.as_deref(), cfg.last_error), (Some("h2"), None), "its own results are in");
            Ok(())
        })
    }

    #[test]
    fn an_owed_backup_survives_until_one_that_started_later_is_done() -> AppResult<()> {
        let db = db_with_game()?;
        db.run_blocking(|c| {
            owe_backup(c, "g1", true, 10)?;
            owe_backup(c, "g1", false, 20)?;
            assert_eq!(owed_backups(c)?, [("g1".to_owned(), true)], "one per game; a rule's request is not forgotten");
            // The backup of the first exit ends after the game closed again.
            settle_backup(c, "g1", 15)?;
            assert_eq!(owed_backups(c)?.len(), 1);
            settle_backup(c, "g1", 20)?;
            assert!(owed_backups(c)?.is_empty());
            owe_backup(c, "g1", false, 30)?;
            forget_owed_backup(c, "g1")?;
            assert!(owed_backups(c)?.is_empty());
            Ok(())
        })
    }

    #[test]
    fn snapshots_of_unknown_games_are_orphans() -> AppResult<()> {
        let db = db_with_game()?;
        db.run_blocking(|c| {
            let mine = snap("a", "g1", 1);
            let theirs = snap("b", "gone", 2);
            replace_snapshots(
                c,
                &[SnapshotRow { snapshot: &mine, folder_id: "f1" }, SnapshotRow { snapshot: &theirs, folder_id: "f2" }],
                &[],
                3,
            )?;
            let orphans: Vec<String> = orphan_snapshots(c)?.into_iter().map(|s| s.id).collect();
            assert_eq!(orphans, vec!["b".to_owned()]);
            assert_eq!(snapshot_counts(c)?.get("g1"), Some(&1));
            c.execute("UPDATE games SET gone_at = 5", [])?;
            assert!(games(c)?.is_empty());
            assert_eq!(orphan_snapshots(c)?.len(), 2, "a game that is gone has no row of its own for its backups");
            clear_remote_state(c)?;
            assert!(snapshot_counts(c)?.is_empty());
            Ok(())
        })
    }

    #[test]
    fn moved_snapshots_belong_to_the_game_and_its_folder() -> AppResult<()> {
        let db = db_with_game()?;
        db.run_blocking(|c| {
            let old = discovery::standalone_id("Hades");
            upsert_standalone(c, &old, "Hades", &[], 1)?;
            let (a, b) = (snap("a", &old, 1), snap("b", &old, 2));
            replace_snapshots(c, &[SnapshotRow { snapshot: &a, folder_id: "f-old" }, SnapshotRow { snapshot: &b, folder_id: "f-old" }], &[], 3)?;
            assert_eq!(snapshot_folders(c, &old)?, ["f-old"]);
            move_snapshots(c, &old, "g1", "Hades", Some("f-new"))?;
            assert_eq!(snapshot_counts(c)?.get("g1"), Some(&2));
            assert_eq!(snapshot_folders(c, "g1")?, ["f-new"]);
            assert!(snapshot_folders(c, &old)?.is_empty());
            assert!(standalones(c)?.is_empty(), "the uninstalled-save entry went with its backups");
            // Adopted: the folder stays the same one.
            let d = snap("d", "old", 4);
            insert_snapshot(c, &SnapshotRow { snapshot: &d, folder_id: "f-d" })?;
            move_snapshots(c, "old", "g1", "Hades", None)?;
            assert_eq!(c.query_row("SELECT folder_id FROM cloud_snapshots WHERE id = 'd'", [], |r| r.get::<_, String>(0))?, "f-d");
            Ok(())
        })
    }

    #[test]
    fn playtime_is_read_from_the_library_and_cached_per_folder() -> AppResult<()> {
        let db = db_with_game()?;
        db.run_blocking(|c| {
            c.execute(
                "INSERT INTO play_sessions (game_id, started_at, ended_at, duration_secs) VALUES ('g1', 200, 260, 60), ('g1', 100, 130, 30)",
                [],
            )?;
            // Still running: not a finished session yet.
            c.execute("INSERT INTO play_sessions (game_id, started_at) VALUES ('g1', 300)", [])?;
            let local = local_sessions(c, "g1")?;
            assert_eq!(local.iter().map(|s| s.started_at).collect::<Vec<_>>(), vec![100, 200]);

            let (mine, gone) = (snap("a", "g1", 1), snap("b", "gone", 2));
            replace_snapshots(c, &[SnapshotRow { snapshot: &mine, folder_id: "f1" }, SnapshotRow { snapshot: &gone, folder_id: "f2" }], &[], 3)?;
            replace_playtime(c, &[("f2".into(), 7_200, 4), ("f9".into(), 5, 1)])?;
            let by_game = playtime_by_game(c)?;
            assert_eq!(by_game.get("gone"), Some(&7_200));
            assert_eq!(by_game.get("g1"), None);
            set_folder_playtime(c, "f1", 90, 2)?;
            assert_eq!(playtime_by_game(c)?.get("g1"), Some(&90));
            clear_remote_state(c)?;
            assert!(playtime_by_game(c)?.is_empty());
            Ok(())
        })
    }

    #[test]
    fn a_new_connection_is_scanned_again() -> AppResult<()> {
        let db = db_with_game()?;
        db.run_blocking(|c| {
            set_setting(c, KEY_SCANNED_AT, "5")?;
            clear_remote_state(c)?;
            assert_eq!(setting(c, KEY_SCANNED_AT)?, None);
            Ok(())
        })
    }

    #[test]
    fn a_backup_into_a_new_folder_forgets_the_versions_of_the_old_one() -> AppResult<()> {
        let db = db_with_game()?;
        db.run_blocking(|c| {
            update_config(c, "g1", 1, |_| {})?;
            let mark = BackupMark { game_id: "g1", folder_id: "f-old", local_hash: "h", fingerprint: "p", at: 1 };
            record_backup(c, &mark, &snap("a", "g1", 1), &[], 1)?;
            record_backup(c, &BackupMark { at: 2, ..mark }, &snap("b", "g1", 2), &[], 2)?;
            assert_eq!(snapshots(c, "g1")?.len(), 2, "the same folder keeps its history");
            insert_snapshot(c, &SnapshotRow { snapshot: &snap("x", "other", 1), folder_id: "f-old" })?;
            record_backup(c, &BackupMark { folder_id: "f-new", at: 3, ..mark }, &snap("c", "g1", 3), &[], 3)?;
            let ids: Vec<String> = snapshots(c, "g1")?.into_iter().map(|s| s.id).collect();
            assert_eq!(ids, ["c"], "the old folder is another PC's now");
            assert_eq!(snapshots(c, "other")?.len(), 1);
            Ok(())
        })
    }

    /// A game stayed "up to date" for good after its folder was deleted on
    /// drive.google.com, and "back up" uploaded nothing.
    #[test]
    fn a_scan_that_misses_the_backed_up_saves_makes_the_next_backup_upload() -> AppResult<()> {
        let db = db_with_game()?;
        let archive = discovery::standalone_id("Celeste");
        db.run_blocking(|c| {
            update_config(c, "g1", 1, |_| {})?;
            upsert_standalone(c, &archive, "Celeste", &[], 1)?;
            for id in ["g1", archive.as_str()] {
                let mark = BackupMark { game_id: id, folder_id: "f", local_hash: "c", fingerprint: "p", at: 1 };
                record_backup(c, &mark, &snap(&format!("s-{id}"), id, 1), &[], 1)?;
            }
            let known = |c: &Connection, id: &str| -> AppResult<(Option<String>, Option<i64>)> {
                let cfg = config(c, id)?.ok_or_else(|| AppError::NotFound("cfg".into()))?;
                Ok((cfg.last_local_hash, cfg.last_backup_at))
            };

            let (mine, theirs) = (snap("s-g1", "g1", 1), snap("s-sa", &archive, 1));
            let rows = [SnapshotRow { snapshot: &mine, folder_id: "f" }, SnapshotRow { snapshot: &theirs, folder_id: "f" }];
            replace_snapshots(c, &rows, &[], 2)?;
            assert_eq!(known(c, "g1")?, (Some("c".into()), Some(1)), "still on Drive: nothing changes");
            assert_eq!(known(c, &archive)?, (Some("c".into()), Some(1)));

            // Only an older version is left.
            let older = Snapshot { content_hash: "older".into(), ..snap("s0", "g1", 0) };
            replace_snapshots(c, &[SnapshotRow { snapshot: &older, folder_id: "f" }], &[], 3)?;
            assert_eq!(known(c, "g1")?, (None, Some(1)));
            assert_eq!(known(c, &archive)?, (None, None));

            replace_snapshots(c, &[], &[], 4)?;
            assert_eq!(known(c, "g1")?, (None, None), "never backed up, as far as Drive knows");
            Ok(())
        })
    }

    #[test]
    fn only_a_games_own_version_counts_as_its_backup() -> AppResult<()> {
        let db = db_with_game()?;
        db.run_blocking(|c| {
            insert_snapshot(c, &SnapshotRow { snapshot: &snap("a", "old", 1), folder_id: "f-old" })?;
            assert!(!has_version(c, "g1", "c")?, "the same saves in another game's folder");
            insert_snapshot(c, &SnapshotRow { snapshot: &snap("b", "g1", 1), folder_id: "f" })?;
            assert!(has_version(c, "g1", "c")? && !has_version(c, "g1", "other")?);
            Ok(())
        })
    }

    #[test]
    fn a_game_whose_backups_another_one_took_starts_over() -> AppResult<()> {
        let db = db_with_game()?;
        db.run_blocking(|c| {
            c.execute(
                "INSERT INTO games (id, title, exe_path, install_dir, added_at, updated_at, gone_at) VALUES ('old', 'Hades', 'C:\\O\\h.exe', 'C:\\O', 0, 0, 5)",
                [],
            )?;
            update_config(c, "old", 1, |_| {})?;
            let mark = BackupMark { game_id: "old", folder_id: "f", local_hash: "h", fingerprint: "p", at: 1 };
            record_backup(c, &mark, &snap("a", "old", 1), &[], 1)?;
            move_snapshots(c, "old", "g1", "Hades", None)?;
            let cfg = config(c, "old")?.ok_or_else(|| AppError::NotFound("cfg".into()))?;
            assert_eq!((cfg.drive_folder_id, cfg.last_local_hash, cfg.last_backup_at), (None, None, None), "back from Steam, it backs up anew");
            Ok(())
        })
    }
}
