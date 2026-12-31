//! SQL of the torrent module.

use std::path::Path;

use rusqlite::{Connection, OptionalExtension, Row, params};

use super::autopilot::{Plan, PlanState, RowState, parse_stop, stop_str};
use super::model::{AutoInstallStop, CompletedFile, CompletedRecord, Installed};
use super::paths::relocated;
use crate::core::error::{AppError, AppResult};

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

/// The folder films and series go into; `None` = the same as every download.
pub fn media_dir(c: &Connection) -> AppResult<Option<String>> {
    Ok(c.query_row("SELECT media_dir FROM torrent_settings WHERE id = 1", [], |r| r.get(0))?)
}

pub fn set_media_dir(c: &Connection, dir: Option<&str>) -> AppResult<()> {
    c.execute("UPDATE torrent_settings SET media_dir = ?1 WHERE id = 1", [dir])?;
    Ok(())
}

pub fn set_settings(c: &Connection, download_dir: Option<&str>, seed_on_complete: bool) -> AppResult<()> {
    c.execute(
        "UPDATE torrent_settings SET download_dir = ?1, seed_on_complete = ?2 WHERE id = 1",
        params![download_dir, seed_on_complete],
    )?;
    Ok(())
}

/// Records a finished download; recording the same torrent again replaces
/// the old record (a re-download; what was installed from it stays known,
/// that the engine could not unpack the old files does not).
/// Returns its id.
pub fn insert_completed(c: &Connection, record: &CompletedRecord) -> AppResult<i64> {
    let files = serde_json::to_string(&record.files).map_err(|e| AppError::Integrity(format!("Dosya listesi yazılamadı: {e}")))?;
    let total = i64::try_from(record.total_bytes).unwrap_or(i64::MAX);
    c.execute(
        "INSERT INTO completed_torrents (info_hash, name, total_bytes, output_folder, files_json, completed_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)
         ON CONFLICT(info_hash) DO UPDATE SET name = excluded.name, total_bytes = excluded.total_bytes,
             output_folder = excluded.output_folder, files_json = excluded.files_json, completed_at = excluded.completed_at,
             engine_failed = NULL, setup_wiped_at = NULL",
        params![record.info_hash, record.name, total, record.output_folder, files, record.completed_at],
    )?;
    Ok(c.query_row("SELECT id FROM completed_torrents WHERE info_hash = ?1", [&record.info_hash], |r| r.get(0))?)
}

fn record_from(row: &Row<'_>) -> rusqlite::Result<(i64, CompletedRecord)> {
    let files: String = row.get(5)?;
    let total: i64 = row.get(3)?;
    Ok((
        row.get(0)?,
        CompletedRecord {
            info_hash: row.get(1)?,
            name: row.get(2)?,
            total_bytes: u64::try_from(total).unwrap_or(0),
            output_folder: row.get(4)?,
            // A list that no longer parses only loses "delete files".
            files: serde_json::from_str::<Vec<CompletedFile>>(&files).unwrap_or_default(),
            completed_at: row.get(6)?,
            installed: row.get::<_, Option<i64>>(7)?.zip(row.get::<_, Option<String>>(8)?).map(|(at, folder)| Installed { at, folder }),
            engine_failed: row.get(9)?,
            setup_wiped: row.get::<_, Option<i64>>(10)?.is_some(),
        },
    ))
}

const COMPLETED_COLUMNS: &str = "id, info_hash, name, total_bytes, output_folder, files_json, completed_at, installed_at, install_dir, engine_failed, setup_wiped_at";

/// Newest first.
pub fn list_completed(c: &Connection) -> AppResult<Vec<(i64, CompletedRecord)>> {
    let mut stmt = c.prepare_cached(&format!("SELECT {COMPLETED_COLUMNS} FROM completed_torrents ORDER BY completed_at DESC, id DESC"))?;
    let rows = stmt.query_map([], record_from)?.collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(rows)
}

pub fn get_completed(c: &Connection, id: i64) -> AppResult<CompletedRecord> {
    let mut stmt = c.prepare_cached(&format!("SELECT {COMPLETED_COLUMNS} FROM completed_torrents WHERE id = ?1"))?;
    stmt.query_row([id], record_from).optional()?.map(|(_, r)| r).ok_or_else(|| AppError::NotFound("Tamamlanan indirme".into()))
}

/// The finished download of this info hash: there is one at most.
pub fn completed_of(c: &Connection, info_hash: &str) -> AppResult<(i64, CompletedRecord)> {
    let mut stmt = c.prepare_cached(&format!("SELECT {COMPLETED_COLUMNS} FROM completed_torrents WHERE info_hash = ?1"))?;
    stmt.query_row([info_hash], record_from).optional()?.ok_or_else(|| AppError::NotFound("Tamamlanan indirme".into()))
}

/// Download `id` was installed into `folder`.
pub fn set_installed(c: &Connection, id: i64, folder: &str, at: i64) -> AppResult<()> {
    c.execute("UPDATE completed_torrents SET installed_at = ?2, install_dir = ?3 WHERE id = ?1", params![id, at, folder])?;
    Ok(())
}

/// The game installed from download `id` was removed.
pub fn clear_installed(c: &Connection, id: i64) -> AppResult<()> {
    c.execute("UPDATE completed_torrents SET installed_at = NULL, install_dir = NULL WHERE id = ?1", params![id])?;
    Ok(())
}

/// The folder `from` went to `to`: the finished downloads that lay in it, and
/// the games installed there, are in the new place. `true` = there was one.
pub fn relocate(c: &Connection, from: &Path, to: &Path) -> AppResult<bool> {
    let mut any = false;
    for (id, record) in list_completed(c)? {
        let output = relocated(&record.output_folder, from, to);
        let installed = record.installed.and_then(|game| relocated(&game.folder, from, to));
        if output.is_none() && installed.is_none() {
            continue;
        }
        c.execute(
            "UPDATE completed_torrents SET output_folder = COALESCE(?2, output_folder), install_dir = COALESCE(?3, install_dir) WHERE id = ?1",
            params![id, output, installed],
        )?;
        any = true;
    }
    Ok(any)
}

/// The game of download `id` is ready to play in `folder`: the download's
/// folder and the game's are one from now on. `false` = the record is gone.
pub fn set_in_place(c: &Connection, id: i64, folder: &str, at: i64) -> AppResult<bool> {
    let changed = c.execute(
        "UPDATE completed_torrents SET output_folder = ?3, installed_at = ?2, install_dir = ?3 WHERE id = ?1",
        params![id, at, folder],
    )?;
    Ok(changed > 0)
}

/// Engine `sha256` could not unpack download `id` (`None`: it could).
pub fn set_engine_failed(c: &Connection, id: i64, sha256: Option<&str>) -> AppResult<()> {
    c.execute("UPDATE completed_torrents SET engine_failed = ?2 WHERE id = ?1", params![id, sha256])?;
    Ok(())
}

pub fn delete_completed(c: &Connection, id: i64) -> AppResult<()> {
    c.execute("DELETE FROM completed_torrents WHERE id = ?1", [id])?;
    Ok(())
}

/// The downloaded files of `id` were deleted after a verified install; the
/// record (and what was installed from it) stays.
pub fn set_setup_wiped(c: &Connection, id: i64, at: i64) -> AppResult<()> {
    c.execute("UPDATE completed_torrents SET setup_wiped_at = ?2 WHERE id = ?1", params![id, at])?;
    Ok(())
}

/// Folders and programs of the library's games.
pub fn game_places(c: &Connection) -> AppResult<Vec<String>> {
    places(c, "SELECT install_dir, exe_path FROM games WHERE gone_at IS NULL")
}

/// Those and the ones of games set aside: while an install writes into its old
/// folder, such a game finds its program again and is back in the library.
pub fn all_game_places(c: &Connection) -> AppResult<Vec<String>> {
    places(c, "SELECT install_dir, exe_path FROM games")
}

/// Where a game of the library is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LibraryGame {
    pub id: String,
    pub title: String,
    pub folder: String,
    pub program: String,
    /// Set aside: not on this PC when the library last looked.
    pub aside: bool,
}

pub fn library_games(c: &Connection) -> AppResult<Vec<LibraryGame>> {
    let mut stmt = c.prepare_cached("SELECT id, title, install_dir, exe_path, gone_at IS NOT NULL FROM games")?;
    let games =
        stmt.query_map([], |r| Ok(LibraryGame { id: r.get(0)?, title: r.get(1)?, folder: r.get(2)?, program: r.get(3)?, aside: r.get(4)? }))?;
    Ok(games.collect::<rusqlite::Result<Vec<_>>>()?)
}

fn places(c: &Connection, sql: &str) -> AppResult<Vec<String>> {
    let mut stmt = c.prepare(sql)?;
    let rows = stmt.query_map([], |r| Ok([r.get::<_, String>(0)?, r.get(1)?]))?.collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(rows.into_iter().flatten().collect())
}

// ── Install plans ("Kur ve unut", Step 16.17) ─────────────────────────────

/// A row of `install_plans`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoredPlan {
    pub info_hash: String,
    pub plan: Plan,
    pub state: PlanState,
    pub stop: Option<AutoInstallStop>,
}

/// A new plan for a download (or a changed one): back to `pending`.
pub fn upsert_plan(c: &Connection, info_hash: &str, plan: &Plan) -> AppResult<()> {
    c.execute(
        "INSERT INTO install_plans (info_hash, install_root, wipe_setup, sleep_after, created_at, shortcut, state, stop)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, 'pending', NULL)
         ON CONFLICT(info_hash) DO UPDATE SET install_root = excluded.install_root, wipe_setup = excluded.wipe_setup,
             sleep_after = excluded.sleep_after, created_at = excluded.created_at, shortcut = excluded.shortcut, state = 'pending', stop = NULL",
        params![info_hash, plan.install_root, plan.wipe_setup, plan.sleep_after, plan.created_at, plan.shortcut],
    )?;
    Ok(())
}

/// Where the plan's chain stands; `None` = it is over (the row goes).
pub fn set_plan_row(c: &Connection, info_hash: &str, row: Option<RowState>) -> AppResult<()> {
    match row {
        Some((state, stop)) => {
            c.execute(
                "UPDATE install_plans SET state = ?2, stop = ?3 WHERE info_hash = ?1",
                params![info_hash, state.as_str(), stop.map(stop_str)],
            )?;
        }
        None => {
            c.execute("DELETE FROM install_plans WHERE info_hash = ?1", [info_hash])?;
        }
    }
    Ok(())
}

/// Oldest first. A row whose state or stop no longer reads counts as
/// stopped (it never starts an install by itself).
pub fn list_plans(c: &Connection) -> AppResult<Vec<StoredPlan>> {
    let mut stmt = c.prepare_cached(
        "SELECT info_hash, install_root, wipe_setup, sleep_after, created_at, state, stop, shortcut FROM install_plans ORDER BY created_at, info_hash",
    )?;
    let rows = stmt
        .query_map([], |r| {
            let state: String = r.get(5)?;
            let stop: Option<String> = r.get(6)?;
            Ok(StoredPlan {
                info_hash: r.get(0)?,
                plan: Plan { install_root: r.get(1)?, wipe_setup: r.get(2)?, sleep_after: r.get(3)?, created_at: r.get(4)?, shortcut: r.get(7)? },
                state: PlanState::parse(&state).unwrap_or(PlanState::Stopped),
                stop: stop.as_deref().and_then(parse_stop),
            })
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(rows)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::db::Db;

    fn record(hash: &str, at: i64) -> CompletedRecord {
        CompletedRecord {
            info_hash: hash.into(),
            name: format!("Game {hash}"),
            total_bytes: 30,
            output_folder: format!("D:\\T\\{hash}"),
            files: vec![CompletedFile { path: "setup.exe".into(), bytes: 10 }, CompletedFile { path: "MD5/a.md5".into(), bytes: 20 }],
            completed_at: at,
            installed: None,
            engine_failed: None,
            setup_wiped: false,
        }
    }

    #[test]
    fn completed_downloads_are_recorded_once_listed_newest_first_and_forgotten() -> AppResult<()> {
        let db = Db::open_in_memory()?;
        db.run_blocking(|c| {
            let a = insert_completed(c, &record("aa", 1))?;
            let b = insert_completed(c, &record("bb", 2))?;
            assert_eq!(insert_completed(c, &record("aa", 3))?, a, "the same torrent again keeps its record");
            let listed = list_completed(c)?;
            assert_eq!(listed.iter().map(|(id, _)| *id).collect::<Vec<_>>(), [a, b]);
            assert_eq!(get_completed(c, b)?, record("bb", 2));
            delete_completed(c, a)?;
            assert!(matches!(get_completed(c, a), Err(AppError::NotFound(_))));
            assert_eq!(list_completed(c)?.len(), 1);
            Ok(())
        })
    }

    #[test]
    fn an_install_is_remembered_with_its_download_also_after_a_re_download() -> AppResult<()> {
        let db = Db::open_in_memory()?;
        db.run_blocking(|c| {
            let a = insert_completed(c, &record("aa", 1))?;
            let b = insert_completed(c, &record("bb", 2))?;
            set_installed(c, a, "D:\\Games\\A", 50)?;
            let installed = Some(Installed { at: 50, folder: "D:\\Games\\A".into() });
            set_engine_failed(c, a, Some("ab"))?;
            assert_eq!(get_completed(c, a)?.engine_failed.as_deref(), Some("ab"));
            assert_eq!(get_completed(c, a)?.installed, installed);
            assert_eq!(get_completed(c, b)?.installed, None);
            insert_completed(c, &record("aa", 3))?;
            assert_eq!(get_completed(c, a)?.installed, installed);
            assert_eq!(get_completed(c, a)?.engine_failed, None, "new files, another try");
            set_installed(c, a, "E:\\A", 60)?;
            assert_eq!(get_completed(c, a)?.installed, Some(Installed { at: 60, folder: "E:\\A".into() }), "the last one counts");
            clear_installed(c, a)?;
            assert_eq!(get_completed(c, a)?.installed, None, "the game was removed");
            assert_eq!(get_completed(c, a)?.name, record("aa", 3).name, "the download stays");
            Ok(())
        })
    }

    #[test]
    fn a_moved_folder_takes_the_downloads_and_games_in_it_along() -> AppResult<()> {
        let db = Db::open_in_memory()?;
        db.run_blocking(|c| {
            let ready = insert_completed(c, &record("aa", 1))?;
            set_in_place(c, ready, r"D:\A\Game", 5)?;
            let repack = insert_completed(c, &record("bb", 2))?;
            set_installed(c, repack, r"d:\a\GAME\", 6)?;
            // The library knows only the inner folder of this install.
            let around = insert_completed(c, &record("cc", 3))?;
            set_installed(c, around, r"D:\A", 7)?;
            let neighbour = insert_completed(c, &record("dd", 4))?;
            set_installed(c, neighbour, r"D:\A\Game 2", 8)?;

            assert!(relocate(c, Path::new(r"D:\A\Game"), Path::new(r"E:\B\Game"))?);
            let places = |id: i64| get_completed(c, id).map(|r| (r.output_folder, r.installed.map(|i| i.folder)));
            assert_eq!(places(ready)?, (r"E:\B\Game".into(), Some(r"E:\B\Game".into())), "a ready game is its own download");
            assert_eq!(places(repack)?, (r"D:\T\bb".into(), Some(r"E:\B\Game".into())), "the setup files stayed");
            assert_eq!(get_completed(c, repack)?.installed.map(|i| i.at), Some(6));
            assert_eq!(places(around)?.1.as_deref(), Some(r"D:\A"), "a part of it went, not the folder");
            assert_eq!(places(neighbour)?.1.as_deref(), Some(r"D:\A\Game 2"));

            assert!(relocate(c, Path::new(r"D:\T"), Path::new(r"F:\T"))?, "a folder around them");
            assert_eq!(places(repack)?, (r"F:\T\bb".into(), Some(r"E:\B\Game".into())));
            assert!(!relocate(c, Path::new(r"D:\T"), Path::new(r"F:\T"))?, "nothing there any more");
            Ok(())
        })
    }

    #[test]
    fn wiped_setup_files_are_remembered_until_the_torrent_comes_again() -> AppResult<()> {
        let db = Db::open_in_memory()?;
        db.run_blocking(|c| {
            let a = insert_completed(c, &record("aa", 1))?;
            set_installed(c, a, "D:\\Games\\A", 5)?;
            set_setup_wiped(c, a, 6)?;
            let wiped = get_completed(c, a)?;
            assert!(wiped.setup_wiped && wiped.installed.is_some(), "the record and its install stay");
            insert_completed(c, &record("aa", 7))?;
            assert!(!get_completed(c, a)?.setup_wiped, "downloaded again: the files are there");
            Ok(())
        })
    }

    #[test]
    fn the_places_of_the_librarys_games_leave_out_the_ones_that_are_gone() -> AppResult<()> {
        let db = Db::open_in_memory()?;
        db.run_blocking(|c| {
            c.execute(
                "INSERT INTO games (id, title, exe_path, install_dir, added_at, updated_at, gone_at) VALUES
                 ('a', 'Hades', 'D:\\Hades\\x64\\h.exe', 'D:\\Hades', 0, 0, NULL), ('b', 'Gone', 'D:\\B\\b.exe', 'D:\\B', 0, 0, 5)",
                [],
            )?;
            assert_eq!(game_places(c)?, [r"D:\Hades", r"D:\Hades\x64\h.exe"]);
            assert_eq!(all_game_places(c)?.len(), 4, "a game set aside may come back");
            let mut games: Vec<(String, String, bool)> = library_games(c)?.into_iter().map(|game| (game.program, game.title, game.aside)).collect();
            games.sort();
            assert_eq!(games, [(r"D:\B\b.exe".into(), "Gone".into(), true), (r"D:\Hades\x64\h.exe".into(), "Hades".into(), false)]);
            c.execute("ALTER TABLE games RENAME TO unreadable", [])?;
            assert!(library_games(c).is_err(), "never an empty library");
            Ok(())
        })
    }

    #[test]
    fn a_plan_is_kept_by_torrent_moves_through_its_states_and_goes_when_over() -> AppResult<()> {
        let db = Db::open_in_memory()?;
        db.run_blocking(|c| {
            let plan = |root: &str, at: i64| Plan { install_root: root.into(), wipe_setup: true, sleep_after: false, shortcut: at == 2, created_at: at };
            upsert_plan(c, "bb", &plan("E:\\Games", 2))?;
            upsert_plan(c, "aa", &plan("D:\\Games", 1))?;
            let listed = list_plans(c)?;
            assert_eq!(listed.iter().map(|p| p.info_hash.as_str()).collect::<Vec<_>>(), ["aa", "bb"], "oldest first");
            assert_eq!((listed[0].state, listed[0].stop), (PlanState::Pending, None));
            assert_eq!((listed[0].plan.shortcut, listed[1].plan.shortcut), (false, true));

            set_plan_row(c, "aa", Some((PlanState::Stopped, Some(AutoInstallStop::VerifyFailed))))?;
            let stopped = list_plans(c)?.into_iter().find(|p| p.info_hash == "aa");
            assert_eq!(stopped.map(|p| (p.state, p.stop)), Some((PlanState::Stopped, Some(AutoInstallStop::VerifyFailed))));
            set_plan_row(c, "aa", Some((PlanState::NeedsWizard, Some(AutoInstallStop::MissingFiles))))?;
            let waiting = list_plans(c)?.into_iter().find(|p| p.info_hash == "aa");
            assert_eq!(waiting.map(|p| (p.state, p.stop)), Some((PlanState::NeedsWizard, Some(AutoInstallStop::MissingFiles))), "why it waits is kept");
            upsert_plan(c, "aa", &plan("F:\\G", 3))?;
            let again = list_plans(c)?.into_iter().find(|p| p.info_hash == "aa");
            assert_eq!(again.map(|p| (p.state, p.stop, p.plan.install_root)), Some((PlanState::Pending, None, "F:\\G".into())), "chosen again");

            c.execute("UPDATE install_plans SET state = 'nonsense' WHERE info_hash = 'bb'", [])?;
            assert_eq!(list_plans(c)?.iter().find(|p| p.info_hash == "bb").map(|p| p.state), Some(PlanState::Stopped), "never starts by itself");
            set_plan_row(c, "aa", None)?;
            assert_eq!(list_plans(c)?.len(), 1);
            Ok(())
        })
    }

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
            assert_eq!(media_dir(c)?, None, "films go where the downloads go");
            set_media_dir(c, Some("E:\\Films"))?;
            set_settings(c, Some("D:\\T"), false)?;
            assert_eq!(media_dir(c)?.as_deref(), Some("E:\\Films"));
            Ok(())
        })
    }
}
