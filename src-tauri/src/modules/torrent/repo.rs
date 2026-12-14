//! SQL of the torrent module.

use rusqlite::{Connection, params};

use crate::core::error::AppResult;

/// `(download_dir, seed_on_complete)`; `None` = the default folder.
pub fn settings(c: &Connection) -> AppResult<(Option<String>, bool)> {
    Ok(c.query_row("SELECT download_dir, seed_on_complete FROM torrent_settings WHERE id = 1", [], |r| Ok((r.get(0)?, r.get(1)?)))?)
}

/// `(download_kbps, upload_kbps)`; `None` = unlimited.
pub fn limits(c: &Connection) -> AppResult<(Option<u32>, Option<u32>)> {
    Ok(c.query_row("SELECT download_limit_kbps, upload_limit_kbps FROM torrent_settings WHERE id = 1", [], |r| Ok((r.get(0)?, r.get(1)?)))?)
}

pub fn set_limits(c: &Connection, download_kbps: Option<u32>, upload_kbps: Option<u32>) -> AppResult<()> {
    c.execute(
        "UPDATE torrent_settings SET download_limit_kbps = ?1, upload_limit_kbps = ?2 WHERE id = 1",
        params![download_kbps, upload_kbps],
    )?;
    Ok(())
}

pub fn set_settings(c: &Connection, download_dir: Option<&str>, seed_on_complete: bool) -> AppResult<()> {
    c.execute(
        "UPDATE torrent_settings SET download_dir = ?1, seed_on_complete = ?2 WHERE id = 1",
        params![download_dir, seed_on_complete],
    )?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::db::Db;

    #[test]
    fn settings_default_to_the_downloads_folder_without_seeding() -> AppResult<()> {
        let db = Db::open_in_memory()?;
        db.run_blocking(|c| {
            assert_eq!(settings(c)?, (None, false));
            set_settings(c, Some("D:\\Torrents"), true)?;
            assert_eq!(settings(c)?, (Some("D:\\Torrents".into()), true));
            set_settings(c, None, false)?;
            assert_eq!(settings(c)?, (None, false));
            assert_eq!(limits(c)?, (None, None));
            set_limits(c, Some(2048), None)?;
            assert_eq!(limits(c)?, (Some(2048), None));
            Ok(())
        })
    }
}
