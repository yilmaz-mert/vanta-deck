//! What the storage page reads from other modules' tables, read-only (like
//! `cloud_save` and `catalog` do): the library's games and the torrent
//! module's download folder. Nothing is written.

use rusqlite::Connection;

use crate::core::error::AppResult;

pub struct GameRow {
    pub id: String,
    pub title: String,
    pub install_dir: String,
    pub last_played_at: Option<i64>,
    pub total_playtime_secs: i64,
    pub added_at: i64,
    pub cover_path: Option<String>,
}

pub fn games(c: &Connection) -> AppResult<Vec<GameRow>> {
    let mut stmt = c.prepare(
        "SELECT id, title, install_dir, last_played_at, total_playtime_secs, added_at, cover_path FROM games WHERE gone_at IS NULL ORDER BY title COLLATE NOCASE",
    )?;
    let rows = stmt.query_map([], |r| {
        Ok(GameRow {
            id: r.get(0)?,
            title: r.get(1)?,
            install_dir: r.get(2)?,
            last_played_at: r.get(3)?,
            total_playtime_secs: r.get(4)?,
            added_at: r.get(5)?,
            cover_path: r.get(6)?,
        })
    })?;
    Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
}

/// The torrent download folder the user chose; `None` = the default one.
pub fn download_dir(c: &Connection) -> AppResult<Option<String>> {
    Ok(c.query_row("SELECT download_dir FROM torrent_settings WHERE id = 1", [], |r| r.get(0))?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::db::Db;

    #[test]
    fn games_and_the_download_folder_are_read() -> AppResult<()> {
        let db = Db::open_in_memory()?;
        db.run_blocking(|c| {
            c.execute(
                "INSERT INTO games (id, title, exe_path, install_dir, added_at, updated_at, total_playtime_secs, last_played_at)
                 VALUES ('g', 'Hades', 'C:\\H\\h.exe', 'C:\\H', 5, 5, 3600, 99)",
                [],
            )?;
            let games = games(c)?;
            assert_eq!((games[0].install_dir.as_str(), games[0].total_playtime_secs, games[0].last_played_at), ("C:\\H", 3600, Some(99)));
            assert_eq!(download_dir(c)?, None, "default folder");
            c.execute("UPDATE torrent_settings SET download_dir = 'D:\\T'", [])?;
            assert_eq!(download_dir(c)?.as_deref(), Some("D:\\T"));
            Ok(())
        })
    }
}
