//! SQL of the automation module (migration 13). Reads game titles from the
//! `games` table read-only, like `cloud_save` and `catalog` do.

use rusqlite::{Connection, OptionalExtension, params};

use super::model::{Action, LogEntry, Outcome, Rule, RuleInput, Trigger};
use crate::core::error::{AppError, AppResult};

/// Log lines kept.
pub const KEEP_LOGS: i64 = 100;
/// `automation_state` key: the power plan to put back (set while a game holds another).
pub const POWER_RESTORE: &str = "power_restore";

pub fn rules(c: &Connection) -> AppResult<Vec<Rule>> {
    let mut stmt = c.prepare(
        "SELECT r.id, r.name, r.trigger_kind, r.game_id, g.title, r.action_json, r.enabled, r.created_at
         FROM automation_rules r LEFT JOIN games g ON g.id = r.game_id
         ORDER BY r.created_at, r.rowid",
    )?;
    let rows = stmt.query_map([], |r| {
        Ok((
            r.get::<_, String>(0)?,
            r.get::<_, String>(1)?,
            r.get::<_, String>(2)?,
            r.get::<_, Option<String>>(3)?,
            r.get::<_, Option<String>>(4)?,
            r.get::<_, String>(5)?,
            r.get::<_, bool>(6)?,
            r.get::<_, i64>(7)?,
        ))
    })?;
    let mut rules = Vec::new();
    for row in rows {
        let (id, name, trigger, game_id, game_title, action, enabled, created_at) = row?;
        // A row this version cannot read is left out, not fatal for the others.
        let (Some(trigger), Ok(action)) = (Trigger::parse(&trigger), serde_json::from_str::<Action>(&action)) else {
            tracing::warn!(rule = %id, "unreadable automation rule skipped");
            continue;
        };
        rules.push(Rule { id, name, trigger, game_id, game_title, action, enabled, created_at });
    }
    Ok(rules)
}

pub fn rule_count(c: &Connection) -> AppResult<usize> {
    let n: i64 = c.query_row("SELECT COUNT(*) FROM automation_rules", [], |r| r.get(0))?;
    Ok(usize::try_from(n).unwrap_or(usize::MAX))
}

pub fn insert_rule(c: &Connection, id: &str, input: &RuleInput, now: i64) -> AppResult<()> {
    let action = serde_json::to_string(&input.action).map_err(|e| AppError::InvalidInput(e.to_string()))?;
    c.execute(
        "INSERT INTO automation_rules (id, name, trigger_kind, game_id, action_json, enabled, created_at)
         VALUES (?1, ?2, ?3, ?4, ?5, 1, ?6)",
        params![id, input.name, input.trigger.as_str(), input.game_id, action, now],
    )?;
    Ok(())
}

pub fn set_enabled(c: &Connection, id: &str, enabled: bool) -> AppResult<()> {
    match c.execute("UPDATE automation_rules SET enabled = ?2 WHERE id = ?1", params![id, enabled])? {
        0 => Err(AppError::NotFound("Kural".into())),
        _ => Ok(()),
    }
}

pub fn delete_rule(c: &Connection, id: &str) -> AppResult<()> {
    c.execute("DELETE FROM automation_rules WHERE id = ?1", [id])?;
    Ok(())
}

pub fn game_exists(c: &Connection, id: &str) -> AppResult<bool> {
    Ok(c.query_row("SELECT 1 FROM games WHERE id = ?1", [id], |_| Ok(())).optional()?.is_some())
}

pub fn game_title(c: &Connection, id: &str) -> AppResult<Option<String>> {
    Ok(c.query_row("SELECT title FROM games WHERE id = ?1", [id], |r| r.get(0)).optional()?)
}

pub struct NewLog<'a> {
    pub rule_id: Option<&'a str>,
    pub rule_name: Option<&'a str>,
    pub event: &'a str,
    pub outcome: Outcome,
    pub message: &'a str,
}

/// Appends a line and keeps only the newest [`KEEP_LOGS`].
pub fn add_log(c: &Connection, log: &NewLog<'_>, now: i64) -> AppResult<()> {
    c.execute(
        "INSERT INTO automation_logs (rule_id, rule_name, event, outcome, message, at) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        params![log.rule_id, log.rule_name, log.event, log.outcome.as_str(), log.message, now],
    )?;
    c.execute(
        "DELETE FROM automation_logs WHERE id NOT IN (SELECT id FROM automation_logs ORDER BY id DESC LIMIT ?1)",
        [KEEP_LOGS],
    )?;
    Ok(())
}

/// Newest first.
pub fn logs(c: &Connection) -> AppResult<Vec<LogEntry>> {
    let mut stmt = c.prepare("SELECT id, rule_id, rule_name, event, outcome, message, at FROM automation_logs ORDER BY id DESC")?;
    let rows = stmt.query_map([], |r| {
        Ok(LogEntry {
            id: r.get(0)?,
            rule_id: r.get(1)?,
            rule_name: r.get(2)?,
            event: r.get(3)?,
            outcome: Outcome::parse(&r.get::<_, String>(4)?),
            message: r.get(5)?,
            at: r.get(6)?,
        })
    })?;
    Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
}

pub fn state(c: &Connection, key: &str) -> AppResult<Option<String>> {
    Ok(c.query_row("SELECT value FROM automation_state WHERE key = ?1", [key], |r| r.get(0)).optional()?)
}

pub fn set_state(c: &Connection, key: &str, value: &str) -> AppResult<()> {
    c.execute(
        "INSERT INTO automation_state (key, value) VALUES (?1, ?2) ON CONFLICT(key) DO UPDATE SET value = excluded.value",
        [key, value],
    )?;
    Ok(())
}

pub fn clear_state(c: &Connection, key: &str) -> AppResult<()> {
    c.execute("DELETE FROM automation_state WHERE key = ?1", [key])?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::db::Db;
    use crate::modules::automation::model::PowerPlan;

    fn input(name: &str, game: Option<&str>) -> RuleInput {
        RuleInput { name: name.into(), trigger: Trigger::GameLaunched, game_id: game.map(str::to_owned), action: Action::PowerPlan { plan: PowerPlan::HighPerformance } }
    }

    #[test]
    fn rules_round_trip_with_the_game_title() -> AppResult<()> {
        let db = Db::open_in_memory()?;
        db.run_blocking(|c| {
            c.execute("INSERT INTO games (id, title, exe_path, install_dir, added_at, updated_at) VALUES ('g', 'Hades', 'h.exe', 'C:\\H', 0, 0)", [])?;
            insert_rule(c, "a", &input("Any", None), 1)?;
            insert_rule(c, "b", &input("Hades only", Some("g")), 2)?;
            set_enabled(c, "a", false)?;
            let rules = rules(c)?;
            assert_eq!(rules.len(), 2);
            assert!(!rules[0].enabled && rules[1].enabled);
            assert_eq!(rules[1].game_title.as_deref(), Some("Hades"));
            assert_eq!(rules[1].action, Action::PowerPlan { plan: PowerPlan::HighPerformance });
            assert!(matches!(set_enabled(c, "nope", true), Err(AppError::NotFound(_))));
            c.execute("UPDATE automation_rules SET action_json = '{\"kind\":\"teleport\"}' WHERE id = 'a'", [])?;
            assert_eq!(rules_ids(c)?, ["b"], "an unreadable rule is skipped, the rest still load");
            delete_rule(c, "b")?;
            assert_eq!(rule_count(c)?, 1);
            Ok(())
        })
    }

    fn rules_ids(c: &Connection) -> AppResult<Vec<String>> {
        Ok(rules(c)?.into_iter().map(|r| r.id).collect())
    }

    #[test]
    fn the_log_keeps_the_newest_hundred() -> AppResult<()> {
        let db = Db::open_in_memory()?;
        db.run_blocking(|c| {
            for n in 0..105 {
                let message = format!("m{n}");
                add_log(c, &NewLog { rule_id: None, rule_name: None, event: "e", outcome: Outcome::Ok, message: &message }, n)?;
            }
            let logs = logs(c)?;
            assert_eq!(logs.len(), 100);
            assert_eq!((logs[0].message.as_str(), logs[99].message.as_str()), ("m104", "m5"), "newest first, oldest dropped");
            Ok(())
        })
    }

    #[test]
    fn state_values_are_set_replaced_and_cleared() -> AppResult<()> {
        let db = Db::open_in_memory()?;
        db.run_blocking(|c| {
            assert_eq!(state(c, POWER_RESTORE)?, None);
            set_state(c, POWER_RESTORE, "a")?;
            set_state(c, POWER_RESTORE, "b")?;
            assert_eq!(state(c, POWER_RESTORE)?.as_deref(), Some("b"));
            clear_state(c, POWER_RESTORE)?;
            assert_eq!(state(c, POWER_RESTORE)?, None);
            Ok(())
        })
    }
}
