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
    pub added_at: i64,
    pub cover_path: Option<String>,
}

pub fn games(c: &Connection) -> AppResult<Vec<GameRow>> {
    let mut stmt = c.prepare(
        "SELECT id, title, install_dir, last_played_at, added_at, cover_path FROM games WHERE gone_at IS NULL ORDER BY title COLLATE NOCASE",
    )?;
    let rows = stmt.query_map([], |r| {
        Ok(GameRow {
            id: r.get(0)?,
            title: r.get(1)?,
            install_dir: r.get(2)?,
            last_played_at: r.get(3)?,
            added_at: r.get(4)?,
            cover_path: r.get(5)?,
        })
    })?;
    Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
}

/// The torrent download folder the user chose (`None` = the default one), and
/// the one for films (`None` = the same).
pub fn download_dirs(c: &Connection) -> AppResult<(Option<String>, Option<String>)> {
    Ok(c.query_row("SELECT download_dir, media_dir FROM torrent_settings WHERE id = 1", [], |r| Ok((r.get(0)?, r.get(1)?)))?)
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
                "INSERT INTO games (id, title, exe_path, install_dir, added_at, updated_at, last_played_at)
                 VALUES ('g', 'Hades', 'C:\\H\\h.exe', 'C:\\H', 5, 5, 99)",
                [],
            )?;
            let games = games(c)?;
            assert_eq!((games[0].install_dir.as_str(), games[0].added_at, games[0].last_played_at), ("C:\\H", 5, Some(99)));
            assert_eq!(download_dirs(c)?, (None, None), "default folder");
            c.execute("UPDATE torrent_settings SET download_dir = 'D:\\T', media_dir = 'E:\\F'", [])?;
            assert_eq!(download_dirs(c)?, (Some("D:\\T".into()), Some("E:\\F".into())));
            Ok(())
        })
    }
}
