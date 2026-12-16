//! SQL of the DPI engine (migration 25). A stored value that no longer parses
//! counts as the default; a name that is none is left out.

use rusqlite::{Connection, params};
use serde::Serialize;
use serde::de::DeserializeOwned;

use vanta_dpi_service::domains::normalize_domain;
use vanta_dpi_service::profiles::Profile;

use super::model::{DomainRow, DpiSettings, DpiSetupError, Tier};
use crate::core::error::AppResult;

/// The user's own names, both lists together. The service takes far more;
/// this keeps the page usable.
pub const MAX_OWN_DOMAINS: u64 = 500;

fn read<T: DeserializeOwned + Default>(raw: String) -> T {
    serde_json::from_value(serde_json::Value::String(raw)).unwrap_or_default()
}

fn write(value: impl Serialize) -> String {
    serde_json::to_value(value).ok().and_then(|v| v.as_str().map(str::to_owned)).unwrap_or_default()
}

pub fn settings(c: &Connection) -> AppResult<DpiSettings> {
    let mut settings = c.query_row(
        "SELECT profile, scope_mode, auto_learn, quic_drop, discord_udp_voice, start_on_boot FROM network_dpi_settings WHERE id = 1",
        [],
        |r| {
            Ok(DpiSettings {
                profile: read(r.get(0)?),
                scope_mode: read(r.get(1)?),
                auto_learn: r.get(2)?,
                quic_drop: r.get(3)?,
                discord_udp_voice: r.get(4)?,
                start_on_boot: r.get(5)?,
            })
        },
    )?;
    if settings.profile == Profile::Custom {
        settings.profile = Profile::default();
    }
    Ok(settings)
}

pub fn save_settings(c: &Connection, s: &DpiSettings) -> AppResult<()> {
    c.execute(
        "UPDATE network_dpi_settings SET profile = ?1, scope_mode = ?2, auto_learn = ?3, quic_drop = ?4, discord_udp_voice = ?5, start_on_boot = ?6 WHERE id = 1",
        params![write(s.profile), write(s.scope_mode), s.auto_learn, s.quic_drop, s.discord_udp_voice, s.start_on_boot],
    )?;
    Ok(())
}

/// An automation rule stopped the service and it has not been started since.
pub fn stopped_by_rule(c: &Connection) -> AppResult<bool> {
    Ok(c.query_row("SELECT stopped_by_rule FROM network_dpi_settings WHERE id = 1", [], |r| r.get(0))?)
}

pub fn set_stopped_by_rule(c: &Connection, stopped: bool) -> AppResult<()> {
    c.execute("UPDATE network_dpi_settings SET stopped_by_rule = ?1 WHERE id = 1", [stopped])?;
    Ok(())
}

pub fn domains(c: &Connection) -> AppResult<Vec<DomainRow>> {
    let mut query = c.prepare("SELECT domain, tier, is_builtin, enabled FROM network_dpi_domains ORDER BY domain")?;
    let rows = query.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get(2)?, r.get(3)?)))?;
    let mut found = Vec::new();
    for row in rows {
        let (domain, tier, builtin, enabled) = row?;
        match (normalize_domain(&domain), Tier::parse(&tier)) {
            (Some(domain), Some(tier)) => found.push(DomainRow { domain, tier, builtin, enabled }),
            _ => tracing::warn!("an unreadable DPI domain row is ignored"),
        }
    }
    Ok(found)
}

/// Puts an own name on `tier`, taking it off the other list.
pub fn put_own(c: &Connection, domain: &str, tier: Tier) -> AppResult<()> {
    let others: i64 = c.query_row("SELECT COUNT(*) FROM network_dpi_domains WHERE is_builtin = 0 AND domain <> ?1", [domain], |r| r.get(0))?;
    if u64::try_from(others).unwrap_or(0) >= MAX_OWN_DOMAINS {
        return Err(DpiSetupError::DomainLimit(MAX_OWN_DOMAINS).into());
    }
    c.execute(
        "INSERT INTO network_dpi_domains (domain, tier, is_builtin, enabled) VALUES (?1, ?2, 0, 1)
         ON CONFLICT (domain, is_builtin) DO UPDATE SET tier = excluded.tier",
        params![domain, tier.as_str()],
    )?;
    Ok(())
}

pub fn remove_own(c: &Connection, domain: &str, tier: Tier) -> AppResult<()> {
    c.execute("DELETE FROM network_dpi_domains WHERE domain = ?1 AND tier = ?2 AND is_builtin = 0", params![domain, tier.as_str()])?;
    Ok(())
}

/// Switches a built-in name on or off. Only "off" needs a row.
pub fn set_builtin(c: &Connection, domain: &str, tier: Tier, enabled: bool) -> AppResult<()> {
    c.execute("DELETE FROM network_dpi_domains WHERE domain = ?1 AND is_builtin = 1", [domain])?;
    if !enabled {
        c.execute("INSERT INTO network_dpi_domains (domain, tier, is_builtin, enabled) VALUES (?1, ?2, 1, 0)", params![domain, tier.as_str()])?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use vanta_dpi_service::domains::ScopeMode;

    use super::*;
    use crate::core::db::Db;

    #[test]
    fn settings_round_trip_and_start_with_the_field_tested_profile() -> AppResult<()> {
        Db::open_in_memory()?.run_blocking(|c| {
            assert_eq!(settings(c)?, DpiSettings::default());
            let changed = DpiSettings {
                profile: Profile::TurkeyFakeTtlLow,
                scope_mode: ScopeMode::AllExceptExcluded,
                auto_learn: false,
                quic_drop: true,
                discord_udp_voice: true,
                start_on_boot: true,
            };
            save_settings(c, &changed)?;
            assert_eq!(settings(c)?, changed);
            for odd in ["custom", "turkey_turbo", ""] {
                c.execute("UPDATE network_dpi_settings SET profile = ?1", [odd])?;
                assert_eq!(settings(c)?.profile, Profile::TurkeyBalanced, "{odd}");
            }
            assert!(!stopped_by_rule(c)?);
            set_stopped_by_rule(c, true)?;
            save_settings(c, &changed)?;
            assert!(stopped_by_rule(c)?, "saving the settings leaves it alone");
            Ok(())
        })
    }

    #[test]
    fn an_own_name_is_on_one_list_and_a_built_in_one_is_only_switched() -> AppResult<()> {
        Db::open_in_memory()?.run_blocking(|c| {
            put_own(c, "a.example", Tier::Include)?;
            put_own(c, "a.example", Tier::Exclude)?;
            set_builtin(c, "ea.com", Tier::Exclude, false)?;
            set_builtin(c, "ea.com", Tier::Exclude, false)?;
            let rows: Vec<_> = domains(c)?.into_iter().map(|r| (r.domain, r.tier, r.builtin, r.enabled)).collect();
            assert_eq!(rows, [("a.example".to_owned(), Tier::Exclude, false, true), ("ea.com".to_owned(), Tier::Exclude, true, false)]);
            remove_own(c, "a.example", Tier::Include)?;
            assert_eq!(domains(c)?.len(), 2, "not on that list");
            remove_own(c, "a.example", Tier::Exclude)?;
            set_builtin(c, "ea.com", Tier::Exclude, true)?;
            assert!(domains(c)?.is_empty());
            c.execute("INSERT INTO network_dpi_domains (domain, tier) VALUES ('not a name', 'include')", [])?;
            assert!(domains(c)?.is_empty(), "a row someone edited is not trusted");
            Ok(())
        })
    }

    #[test]
    fn there_is_a_limit_and_moving_a_name_does_not_count() -> AppResult<()> {
        Db::open_in_memory()?.run_blocking(|c| {
            for i in 0..MAX_OWN_DOMAINS {
                put_own(c, &format!("n{i}.example"), Tier::Include)?;
            }
            assert!(put_own(c, "one-more.example", Tier::Include).is_err());
            put_own(c, "n0.example", Tier::Exclude)
        })
    }
}
