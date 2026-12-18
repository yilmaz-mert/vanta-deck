//! The updater's one setting (migration 32).

use rusqlite::Connection;

use crate::core::error::AppResult;

pub fn auto_check(conn: &mut Connection) -> AppResult<bool> {
    let on: i64 = conn.query_row("SELECT auto_check FROM update_settings WHERE id = 1", [], |row| row.get(0))?;
    Ok(on != 0)
}

pub fn set_auto_check(conn: &mut Connection, on: bool) -> AppResult<()> {
    conn.execute("UPDATE update_settings SET auto_check = ?1 WHERE id = 1", [i64::from(on)])?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::db::Db;

    #[test]
    fn checking_is_on_until_turned_off() -> AppResult<()> {
        let db = Db::open_in_memory()?;
        db.run_blocking(|conn| {
            assert!(auto_check(conn)?, "on by default");
            set_auto_check(conn, false)?;
            assert!(!auto_check(conn)?);
            set_auto_check(conn, true)?;
            assert!(auto_check(conn)?);
            Ok(())
        })
    }
}
