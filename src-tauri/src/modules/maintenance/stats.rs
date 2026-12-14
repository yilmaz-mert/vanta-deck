//! The maintenance center's lifetime counter: how much space cache cleans
//! have freed in total. One row in `maintenance_stats`; only [`record_clean`]
//! writes it, and only with what a clean really removed.

use rusqlite::{Connection, params};
use serde::Serialize;

use crate::core::error::AppResult;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MaintenanceStats {
    /// Bytes freed by every clean since the app started counting.
    pub total_freed_bytes: u64,
    /// Cleans that freed something.
    pub clean_runs: u32,
    pub last_cleaned_at: Option<i64>,
}

pub fn read(c: &Connection) -> AppResult<MaintenanceStats> {
    let (bytes, runs, at): (i64, i64, Option<i64>) =
        c.query_row("SELECT freed_bytes_total, clean_runs, last_cleaned_at FROM maintenance_stats WHERE id = 1", [], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?))
        })?;
    Ok(MaintenanceStats {
        total_freed_bytes: u64::try_from(bytes).unwrap_or(0),
        clean_runs: u32::try_from(runs).unwrap_or(0),
        last_cleaned_at: at,
    })
}

/// Adds one finished clean to the counter. A clean that freed nothing is not
/// counted. The total saturates instead of overflowing.
pub fn record_clean(c: &Connection, freed_bytes: u64, now: i64) -> AppResult<MaintenanceStats> {
    let current = read(c)?;
    if freed_bytes == 0 {
        return Ok(current);
    }
    // The connection is shared and serialised, so read-then-write cannot interleave.
    let total = i64::try_from(current.total_freed_bytes.saturating_add(freed_bytes)).unwrap_or(i64::MAX);
    let runs = i64::from(current.clean_runs.saturating_add(1));
    c.execute(
        "UPDATE maintenance_stats SET freed_bytes_total = ?1, clean_runs = ?2, last_cleaned_at = ?3 WHERE id = 1",
        params![total, runs, now],
    )?;
    read(c)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::db::Db;

    #[test]
    fn the_counter_starts_empty_and_adds_up_every_clean() -> AppResult<()> {
        let db = Db::open_in_memory()?;
        db.run_blocking(|c| {
            assert_eq!(read(c)?, MaintenanceStats::default());
            let first = record_clean(c, 1_500, 100)?;
            assert_eq!((first.total_freed_bytes, first.clean_runs, first.last_cleaned_at), (1_500, 1, Some(100)));
            let second = record_clean(c, 2_500, 200)?;
            assert_eq!((second.total_freed_bytes, second.clean_runs, second.last_cleaned_at), (4_000, 2, Some(200)));
            assert_eq!(read(c)?, second, "what was added is what is read back");
            Ok(())
        })
    }

    #[test]
    fn a_clean_that_freed_nothing_is_not_counted_and_huge_totals_do_not_overflow() -> AppResult<()> {
        let db = Db::open_in_memory()?;
        db.run_blocking(|c| {
            record_clean(c, 10, 1)?;
            let same = record_clean(c, 0, 2)?;
            assert_eq!((same.total_freed_bytes, same.clean_runs, same.last_cleaned_at), (10, 1, Some(1)));
            let huge = record_clean(c, u64::MAX, 3)?;
            assert_eq!(huge.total_freed_bytes, u64::try_from(i64::MAX).unwrap_or(0), "saturates at the column's range");
            Ok(())
        })
    }
}
