//! The module's switches (migrations 42 and 43). The card's settings and the names of
//! projects are not here: they stay in ClawdStage's own file.

use rusqlite::Connection;

use crate::core::error::AppResult;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Switches {
    /// Runs while Vanta Deck runs.
    pub enabled: bool,
    /// The user agreed, in our window, to hooks in Claude Code's settings.
    pub agreed: bool,
    /// ClawdStage has been told so (`--install-hooks`) and keeps it from then on.
    pub told: bool,
    pub pause_in_games: bool,
    /// Started and not seen to have ended properly: its hooks may still be there.
    pub unclean: bool,
}

pub fn read(conn: &mut Connection) -> AppResult<Switches> {
    Ok(conn.query_row("SELECT enabled, agreed, told, pause_in_games, unclean FROM clawdstage_settings WHERE id = 1", [], |row| {
        Ok(Switches { enabled: row.get(0)?, agreed: row.get(1)?, told: row.get(2)?, pause_in_games: row.get(3)?, unclean: row.get(4)? })
    })?)
}

pub fn write(conn: &mut Connection, s: Switches) -> AppResult<()> {
    conn.execute(
        "UPDATE clawdstage_settings SET enabled = ?1, agreed = ?2, told = ?3, pause_in_games = ?4, unclean = ?5 WHERE id = 1",
        (s.enabled, s.agreed, s.told, s.pause_in_games, s.unclean),
    )?;
    Ok(())
}

/// The newest version the user was told of.
pub fn update_told(conn: &mut Connection) -> AppResult<String> {
    Ok(conn.query_row("SELECT update_told FROM clawdstage_settings WHERE id = 1", [], |row| row.get(0))?)
}

/// `false`: the user was told already. One statement, so that two who ask at
/// the same time do not both tell.
pub fn tell_update(conn: &mut Connection, version: &str) -> AppResult<bool> {
    Ok(conn.execute("UPDATE clawdstage_settings SET update_told = ?1 WHERE id = 1 AND update_told <> ?1", [version])? == 1)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::db::Db;

    #[test]
    fn everything_is_off_at_first_but_pausing_in_games() -> AppResult<()> {
        Db::open_in_memory()?.run_blocking(|conn| {
            let first = Switches { enabled: false, agreed: false, told: false, pause_in_games: true, unclean: false };
            assert_eq!(read(conn)?, first);
            let other = Switches { enabled: true, agreed: true, told: true, pause_in_games: false, unclean: true };
            write(conn, other)?;
            assert_eq!(read(conn)?, other);
            assert_eq!(update_told(conn)?, "");
            assert!(tell_update(conn, "0.0.5")? && !tell_update(conn, "0.0.5")?);
            write(conn, first)?;
            assert_eq!(update_told(conn)?, "0.0.5");
            Ok(())
        })
    }
}
