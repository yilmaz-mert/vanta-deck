//! The app's single SQLite database (`vanta-deck.db` in the app data dir).
//!
//! # Interface
//! - [`Db::open`] opens (or creates) the file, applies connection PRAGMAs
//!   (WAL, foreign keys, busy timeout) and brings the schema up to date.
//! - [`Db::run`] executes a closure against the connection on Tokio's blocking
//!   pool — command handlers never touch SQLite on an async worker.
//! - [`Db::run_blocking`] is the same for code already off the async runtime.
//! - `Db` is a cheap `Clone` handle; all clones share one connection, so
//!   callers are serialised. Each closure should be short (one query or one
//!   transaction); never hold it across network I/O.
//!
//! Migrations are append-only SQL batches tracked in `PRAGMA user_version`.
//! Never edit a shipped migration — add a new one.

use std::path::Path;
use std::sync::{Arc, Mutex, PoisonError};

use rusqlite::Connection;

use crate::core::error::AppResult;

/// File name inside the app data dir.
pub const DB_FILE: &str = "vanta-deck.db";

/// Ordered schema migrations; index + 1 is the resulting `user_version`.
const MIGRATIONS: &[&str] = &[
    // 1 — Step 2: local library, play sessions, scan roots.
    "CREATE TABLE games (
        id                  TEXT PRIMARY KEY NOT NULL,
        title               TEXT NOT NULL,
        exe_path            TEXT NOT NULL UNIQUE COLLATE NOCASE,
        install_dir         TEXT NOT NULL,
        launch_args         TEXT NOT NULL DEFAULT '',
        cover_path          TEXT,
        hero_path           TEXT,
        logo_path           TEXT,
        accent_color        TEXT,
        steamgriddb_id      INTEGER,
        total_playtime_secs INTEGER NOT NULL DEFAULT 0,
        last_played_at      INTEGER,
        is_favorite         INTEGER NOT NULL DEFAULT 0,
        added_at            INTEGER NOT NULL,
        updated_at          INTEGER NOT NULL
    );
    CREATE TABLE play_sessions (
        id            INTEGER PRIMARY KEY AUTOINCREMENT,
        game_id       TEXT NOT NULL REFERENCES games(id) ON DELETE CASCADE,
        started_at    INTEGER NOT NULL,
        ended_at      INTEGER,
        duration_secs INTEGER,
        -- heartbeat while running: lets a session cut short by a crash or
        -- quit still count up to the last time the game was seen alive
        last_seen_at  INTEGER
    );
    CREATE INDEX idx_play_sessions_game ON play_sessions(game_id);
    CREATE TABLE scan_roots (
        id       INTEGER PRIMARY KEY AUTOINCREMENT,
        path     TEXT NOT NULL UNIQUE COLLATE NOCASE,
        added_at INTEGER NOT NULL
    );",
];

#[derive(Clone)]
pub struct Db {
    conn: Arc<Mutex<Connection>>,
}

impl Db {
    /// Opens the database file at `path`, configures it and migrates it.
    pub fn open(path: &Path) -> AppResult<Self> {
        let conn = Connection::open(path)?;
        conn.pragma_update(None, "journal_mode", "WAL")?;
        conn.pragma_update(None, "synchronous", "NORMAL")?;
        Self::configure(conn)
    }

    /// A private in-memory database with the full schema, for tests.
    #[cfg(test)]
    pub fn open_in_memory() -> AppResult<Self> {
        Self::configure(Connection::open_in_memory()?)
    }

    fn configure(mut conn: Connection) -> AppResult<Self> {
        conn.pragma_update(None, "foreign_keys", "ON")?;
        conn.busy_timeout(std::time::Duration::from_secs(5))?;
        migrate(&mut conn)?;
        Ok(Self { conn: Arc::new(Mutex::new(conn)) })
    }

    /// Runs `f` on the blocking pool with exclusive access to the connection.
    pub async fn run<T, F>(&self, f: F) -> AppResult<T>
    where
        T: Send + 'static,
        F: FnOnce(&mut Connection) -> AppResult<T> + Send + 'static,
    {
        let db = self.clone();
        tauri::async_runtime::spawn_blocking(move || db.run_blocking(f)).await?
    }

    /// Runs `f` on the calling thread. Only for code that is already off the
    /// async runtime (blocking tasks, tests).
    pub fn run_blocking<T>(&self, f: impl FnOnce(&mut Connection) -> AppResult<T>) -> AppResult<T> {
        // A panic inside a previous closure cannot leave SQLite half-written
        // (statements are atomic, transactions roll back on drop), so a
        // poisoned lock is safe to reuse.
        let mut conn = self.conn.lock().unwrap_or_else(PoisonError::into_inner);
        f(&mut conn)
    }
}

/// Applies every migration newer than the stored `user_version`, each in its
/// own transaction together with the version bump.
fn migrate(conn: &mut Connection) -> AppResult<()> {
    let current: i64 = conn.pragma_query_value(None, "user_version", |row| row.get(0))?;
    let applied = usize::try_from(current).unwrap_or(0);
    for (index, sql) in MIGRATIONS.iter().enumerate().skip(applied) {
        let version = i64::try_from(index + 1).unwrap_or(i64::MAX);
        let tx = conn.transaction()?;
        tx.execute_batch(sql)?;
        tx.pragma_update(None, "user_version", version)?;
        tx.commit()?;
        tracing::info!(version, "database migrated");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use rusqlite::params;

    fn user_version(db: &Db) -> AppResult<i64> {
        db.run_blocking(|c| Ok(c.pragma_query_value(None, "user_version", |r| r.get(0))?))
    }

    fn latest() -> i64 {
        i64::try_from(MIGRATIONS.len()).unwrap_or(0)
    }

    fn insert_game(c: &Connection, id: &str, exe: &str) -> rusqlite::Result<usize> {
        c.execute(
            "INSERT INTO games (id, title, exe_path, install_dir, added_at, updated_at)
             VALUES (?1, 'T', ?2, 'C:\\G', 0, 0)",
            params![id, exe],
        )
    }

    #[test]
    fn fresh_database_reaches_latest_version() -> AppResult<()> {
        let db = Db::open_in_memory()?;
        assert_eq!(user_version(&db)?, latest());
        Ok(())
    }

    #[test]
    fn migrating_twice_is_a_no_op() -> AppResult<()> {
        let db = Db::open_in_memory()?;
        db.run_blocking(|c| {
            insert_game(c, "a", "C:\\G\\a.exe")?;
            migrate(c)
        })?;
        assert_eq!(user_version(&db)?, latest());
        let count: i64 = db.run_blocking(|c| Ok(c.query_row("SELECT COUNT(*) FROM games", [], |r| r.get(0))?))?;
        assert_eq!(count, 1);
        Ok(())
    }

    #[test]
    fn file_database_uses_wal_and_survives_reopen() -> AppResult<()> {
        let dir = std::env::temp_dir().join(format!("vanta-db-test-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir)?;
        let path = dir.join(DB_FILE);
        {
            let db = Db::open(&path)?;
            let mode: String = db.run_blocking(|c| Ok(c.pragma_query_value(None, "journal_mode", |r| r.get(0))?))?;
            assert_eq!(mode.to_lowercase(), "wal");
            db.run_blocking(|c| Ok(insert_game(c, "a", "C:\\G\\a.exe")?))?;
        }
        let db = Db::open(&path)?;
        assert_eq!(user_version(&db)?, latest());
        let count: i64 = db.run_blocking(|c| Ok(c.query_row("SELECT COUNT(*) FROM games", [], |r| r.get(0))?))?;
        assert_eq!(count, 1);
        drop(db);
        std::fs::remove_dir_all(&dir)?;
        Ok(())
    }

    #[test]
    fn exe_path_is_unique_ignoring_case() -> AppResult<()> {
        let db = Db::open_in_memory()?;
        db.run_blocking(|c| {
            insert_game(c, "a", "C:\\Games\\Hades\\Hades.exe")?;
            assert!(insert_game(c, "b", "c:\\games\\hades\\HADES.EXE").is_err());
            Ok(())
        })
    }

    #[test]
    fn deleting_a_game_cascades_to_its_sessions() -> AppResult<()> {
        let db = Db::open_in_memory()?;
        db.run_blocking(|c| {
            insert_game(c, "a", "C:\\G\\a.exe")?;
            c.execute("INSERT INTO play_sessions (game_id, started_at) VALUES ('a', 1)", [])?;
            c.execute("DELETE FROM games WHERE id = 'a'", [])?;
            let left: i64 = c.query_row("SELECT COUNT(*) FROM play_sessions", [], |r| r.get(0))?;
            assert_eq!(left, 0);
            Ok(())
        })
    }

    #[test]
    fn sessions_require_an_existing_game() -> AppResult<()> {
        let db = Db::open_in_memory()?;
        db.run_blocking(|c| {
            let orphan = c.execute("INSERT INTO play_sessions (game_id, started_at) VALUES ('nope', 1)", []);
            assert!(orphan.is_err());
            Ok(())
        })
    }

    #[tokio::test]
    async fn run_executes_on_the_blocking_pool() -> AppResult<()> {
        let db = Db::open_in_memory()?;
        let n: i64 = db.run(|c| Ok(c.query_row("SELECT 41 + 1", [], |r| r.get(0))?)).await?;
        assert_eq!(n, 42);
        Ok(())
    }
}
