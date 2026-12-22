//! SQL of the network module (migration 24). What is read back goes through
//! the same checks as what the user types: a row that does not pass counts
//! as absent.

use rusqlite::{Connection, OptionalExtension, params};

use super::dns::DohBefore;
use super::model::{CustomInput, DnsProfile, ProfileId, Servers};
use crate::core::error::{AppError, AppResult};

/// What an adapter used before Vanta Deck changed it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Backup {
    pub guid: String,
    /// Its own static servers; empty = automatic.
    pub previous: Servers,
    /// What Vanta Deck set, or may have set when the result is not known.
    pub applied: Servers,
    /// Windows' DoH list about the servers Vanta Deck changed there.
    pub doh_before: Vec<DohBefore>,
    pub saved_at: i64,
}

fn json<T: serde::Serialize>(value: &T) -> AppResult<String> {
    serde_json::to_string(value).map_err(|err| AppError::Remote(format!("DNS yedeği yazılamadı: {err}")))
}

/// The profile applied last and the user's own one.
pub fn settings(c: &Connection) -> AppResult<(ProfileId, Option<DnsProfile>)> {
    let (profile, custom): (String, Option<String>) =
        c.query_row("SELECT profile, custom_json FROM network_settings WHERE id = 1", [], |r| Ok((r.get(0)?, r.get(1)?)))?;
    let profile = serde_json::from_value(serde_json::Value::String(profile)).unwrap_or(ProfileId::Cloudflare);
    let custom = custom.and_then(|text| serde_json::from_str::<CustomInput>(&text).ok()).and_then(|input| input.checked().ok());
    Ok((profile, custom))
}

/// Remembers `profile` as the one applied last, and its content when it is
/// the user's own.
pub fn save_profile(c: &Connection, profile: &DnsProfile) -> AppResult<()> {
    let id = serde_json::to_value(profile.id).ok().and_then(|v| v.as_str().map(str::to_owned)).unwrap_or_default();
    let custom = match profile.id {
        ProfileId::Custom => Some(json(&CustomInput {
            ipv4: profile.servers.ipv4.iter().map(ToString::to_string).collect(),
            ipv6: profile.servers.ipv6.iter().map(ToString::to_string).collect(),
            doh_template: profile.doh_template.clone(),
        })?),
        _ => None,
    };
    c.execute("UPDATE network_settings SET profile = ?1, custom_json = COALESCE(?2, custom_json) WHERE id = 1", params![id, custom])?;
    Ok(())
}

pub fn backups(c: &Connection) -> AppResult<Vec<Backup>> {
    let mut query = c.prepare("SELECT interface_guid, previous_json, applied_json, doh_before_json, saved_at FROM network_dns_backups")?;
    let rows = query.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?, r.get::<_, String>(3)?, r.get::<_, i64>(4)?)))?;
    let mut found = Vec::new();
    for row in rows {
        let (guid, previous, applied, doh_before, saved_at) = row?;
        let (Ok(previous), Ok(applied), Ok(doh_before)) = (serde_json::from_str(&previous), serde_json::from_str(&applied), serde_json::from_str(&doh_before)) else {
            tracing::warn!("an unreadable DNS backup is ignored");
            continue;
        };
        found.push(Backup { guid, previous, applied, doh_before, saved_at });
    }
    Ok(found)
}

pub fn put_backup(c: &Connection, backup: &Backup) -> AppResult<()> {
    c.execute(
        "INSERT INTO network_dns_backups (interface_guid, previous_json, applied_json, doh_before_json, saved_at) VALUES (?1, ?2, ?3, ?4, ?5)
         ON CONFLICT (interface_guid) DO UPDATE SET previous_json = excluded.previous_json, applied_json = excluded.applied_json,
             doh_before_json = excluded.doh_before_json, saved_at = excluded.saved_at",
        params![backup.guid, json(&backup.previous)?, json(&backup.applied)?, json(&backup.doh_before)?, backup.saved_at],
    )?;
    Ok(())
}

pub fn remove_backup(c: &Connection, guid: &str) -> AppResult<()> {
    c.execute("DELETE FROM network_dns_backups WHERE interface_guid = ?1", params![guid]).optional()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::net::{IpAddr, Ipv4Addr};

    use super::*;
    use crate::core::db::Db;
    use crate::modules::network::doh_presets;

    #[test]
    fn the_last_profile_and_the_users_own_servers_are_remembered() -> AppResult<()> {
        Db::open_in_memory()?.run_blocking(|c| {
            assert_eq!(settings(c)?, (ProfileId::Cloudflare, None));
            let own = CustomInput { ipv4: vec!["45.90.28.10".into()], ipv6: vec!["2a07:a8c0::ab:1".into()], doh_template: Some("https://dns.nextdns.io/ab12".into()) }.checked()?;
            save_profile(c, &own)?;
            assert_eq!(settings(c)?, (ProfileId::Custom, Some(own.clone())));
            for preset in doh_presets::all() {
                save_profile(c, &preset)?;
                assert_eq!(settings(c)?, (preset.id, Some(own.clone())), "a preset keeps the own servers");
            }
            // A row someone edited is not trusted.
            c.execute("UPDATE network_settings SET profile = 'x', custom_json = '{\"ipv4\":[\"1.1.1.1; calc\"]}'", [])?;
            assert_eq!(settings(c)?, (ProfileId::Cloudflare, None));
            Ok(())
        })
    }

    #[test]
    fn a_backup_is_kept_per_adapter() -> AppResult<()> {
        Db::open_in_memory()?.run_blocking(|c| {
            let mut backup = Backup {
                guid: "{A}".into(),
                previous: Servers { ipv4: vec![Ipv4Addr::new(10, 0, 0, 2)], ipv6: vec![] },
                applied: Servers { ipv4: vec![Ipv4Addr::new(1, 1, 1, 1)], ipv6: vec![] },
                doh_before: vec![DohBefore { server: IpAddr::V4(Ipv4Addr::new(1, 1, 1, 1)), known: None }],
                saved_at: 5,
            };
            put_backup(c, &backup)?;
            assert_eq!(backups(c)?, [backup.clone()]);
            backup.saved_at = 6;
            put_backup(c, &backup)?;
            assert_eq!(backups(c)?, [backup]);
            remove_backup(c, "{a}")?;
            assert!(backups(c)?.is_empty(), "the GUID's case does not matter");
            c.execute("INSERT INTO network_dns_backups (interface_guid, previous_json, applied_json, saved_at) VALUES ('{B}', 'x', '{}', 1)", [])?;
            assert!(backups(c)?.is_empty(), "an unreadable row counts as absent");
            Ok(())
        })
    }
}
