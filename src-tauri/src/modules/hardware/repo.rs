//! SQL of fan profiles (migrations 27 and 28), and the service's config made of it.
//! A row that no longer parses is left out: that fan then follows its profile.

use std::collections::{BTreeMap, BTreeSet};

use rusqlite::{Connection, OptionalExtension, params};

use vanta_hw_service::config::{Config, FanMode, FanSettings, Profile};
use vanta_hw_service::engine::CPU_FLOOR;
use vanta_hw_service::error::HwError;
use vanta_hw_service::model::FanId;
use vanta_hw_service::profiles::{BIOS, builtin};

use super::model::{FanLabel, FanProfile, HardwareError};
use crate::core::error::AppResult;

pub const MAX_NAME_CHARS: usize = 40;

pub fn active_profile(c: &Connection) -> AppResult<String> {
    Ok(c.query_row("SELECT active_profile FROM hardware_settings WHERE id = 1", [], |r| r.get(0))?)
}

pub fn set_active_profile(c: &Connection, id: &str) -> AppResult<()> {
    let known: Option<i64> = c.query_row("SELECT 1 FROM hardware_fan_profiles WHERE id = ?1", [id], |r| r.get(0)).optional()?;
    if known.is_none() {
        return Err(HardwareError::from(HwError::UnknownProfile(id.to_owned())).into());
    }
    c.execute("UPDATE hardware_settings SET active_profile = ?1 WHERE id = 1", [id])?;
    Ok(())
}

pub fn profiles(c: &Connection) -> AppResult<Vec<FanProfile>> {
    let mut query = c.prepare("SELECT id, name FROM hardware_fan_profiles ORDER BY position, id")?;
    let mut profiles = query
        .query_map([], |r| {
            let id: String = r.get(0)?;
            let others = builtin(&id).map(|profile| profile.others).unwrap_or_default();
            Ok(FanProfile { id, name: r.get(1)?, fans: BTreeMap::new(), others })
        })?
        .collect::<Result<Vec<_>, _>>()?;
    let mut query = c.prepare("SELECT profile_id, fan_id, settings_json FROM hardware_fan_configs")?;
    let rows = query.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?)))?;
    for row in rows {
        let (profile, fan, json) = row?;
        let settings = serde_json::from_str::<FanSettings>(&json).ok().filter(|settings| settings.validate().is_ok());
        match (profiles.iter_mut().find(|p| p.id == profile), settings) {
            (Some(profile), Some(settings)) => drop(profile.fans.insert(fan, settings)),
            _ => tracing::warn!("an unreadable fan setting is ignored"),
        }
    }
    Ok(profiles)
}

/// `None`: the fan follows the profile again. Refused when the service would
/// not take it; nothing is saved then.
pub fn set_fan(c: &Connection, profile: &str, fan: &str, settings: Option<&FanSettings>) -> AppResult<()> {
    if profile == BIOS {
        return Err(HardwareError::ProfileFixed.into());
    }
    let mut all = profiles(c)?;
    let Some(chosen) = all.iter_mut().find(|p| p.id == profile) else {
        return Err(HardwareError::from(HwError::UnknownProfile(profile.to_owned())).into());
    };
    let Some(settings) = settings else {
        c.execute("DELETE FROM hardware_fan_configs WHERE profile_id = ?1 AND fan_id = ?2", params![profile, fan])?;
        return Ok(());
    };
    chosen.fans.insert(fan.to_owned(), settings.clone());
    config_of(BIOS, &all, &BTreeSet::new()).validate().map_err(HardwareError::from)?;
    let json = serde_json::to_string(settings).map_err(|err| HardwareError::from(HwError::InvalidConfig(err.to_string())))?;
    c.execute(
        "INSERT INTO hardware_fan_configs (profile_id, fan_id, settings_json) VALUES (?1, ?2, ?3)
         ON CONFLICT (profile_id, fan_id) DO UPDATE SET settings_json = excluded.settings_json",
        params![profile, fan, json],
    )?;
    Ok(())
}

pub fn labels(c: &Connection) -> AppResult<Vec<FanLabel>> {
    let mut query = c.prepare("SELECT fan_id, name, hidden FROM hardware_fans ORDER BY fan_id")?;
    let labels = query.query_map([], |r| Ok(FanLabel { fan_id: r.get(0)?, name: r.get(1)?, hidden: r.get(2)? }))?;
    Ok(labels.collect::<Result<_, _>>()?)
}

/// An empty name gives the fan its own back.
pub fn set_label(c: &Connection, fan: &str, name: Option<&str>, hidden: bool) -> AppResult<()> {
    let name = name.map(str::trim).filter(|name| !name.is_empty());
    if name.is_some_and(|name| name.chars().count() > MAX_NAME_CHARS || name.chars().any(char::is_control)) {
        return Err(HardwareError::NameTooLong(MAX_NAME_CHARS as u64).into());
    }
    c.execute("DELETE FROM hardware_fans WHERE fan_id = ?1", [fan])?;
    if name.is_some() || hidden {
        c.execute("INSERT INTO hardware_fans (fan_id, name, hidden) VALUES (?1, ?2, ?3)", params![fan, name, hidden])?;
    }
    Ok(())
}

/// Fans the user said must never stand still, e.g. a pump on any socket.
fn protected(c: &Connection) -> AppResult<BTreeSet<FanId>> {
    let mut query = c.prepare("SELECT fan_id FROM hardware_fans WHERE protected")?;
    Ok(query.query_map([], |r| r.get(0))?.collect::<Result<_, _>>()?)
}

/// What the service reads: the user's profile, and those they changed.
pub fn config(c: &Connection) -> AppResult<Config> {
    Ok(config_of(&active_profile(c)?, &profiles(c)?, &protected(c)?))
}

/// A protected fan's settings are written so that no service, however old,
/// stops it. The database keeps what the user chose.
fn config_of(active: &str, profiles: &[FanProfile], protected: &BTreeSet<FanId>) -> Config {
    let changed = profiles.iter().filter(|p| p.id != BIOS && (!p.fans.is_empty() || builtin(&p.id).is_none()));
    let profiles = changed
        .map(|p| {
            let mut fans = p.fans.clone();
            fans.iter_mut().filter(|(id, _)| protected.contains(*id)).for_each(|(_, settings)| keep_turning(settings));
            Profile { id: p.id.clone(), fans, others: p.others.clone() }
        })
        .collect();
    Config { active_profile: active.to_owned(), profiles, ..Config::default() }
}

fn keep_turning(settings: &mut FanSettings) {
    settings.min_duty = settings.min_duty.max(CPU_FLOOR);
    settings.zero_rpm = false;
    if let FanMode::Fixed { duty } = &mut settings.mode {
        *duty = (*duty).max(CPU_FLOOR);
    }
}

#[cfg(test)]
mod tests {
    use vanta_hw_service::config::{CurvePoint, FanMode};
    use vanta_hw_service::profiles::{BUILTIN, GAMING, SILENT};

    use super::*;
    use crate::core::db::Db;

    fn fixed(duty: u8) -> FanSettings {
        FanSettings { mode: FanMode::Fixed { duty }, ..FanSettings::default() }
    }

    fn code<T>(result: AppResult<T>) -> Option<String> {
        result.err().and_then(|e| e.code()).map(|c| c.code)
    }

    #[test]
    fn a_fresh_database_holds_the_services_own_profiles_and_an_empty_config() -> AppResult<()> {
        Db::open_in_memory()?.run_blocking(|c| {
            let found = profiles(c)?;
            assert_eq!(found.iter().map(|p| p.id.as_str()).collect::<Vec<_>>(), BUILTIN);
            assert!(found.iter().all(|p| builtin(&p.id).is_some_and(|ready| ready.others == p.others)));
            assert_eq!(config(c)?, Config::default());
            assert_eq!(code(set_active_profile(c, "turbo")).as_deref(), Some("hardware.unknownProfile"));
            set_active_profile(c, GAMING)?;
            assert_eq!((active_profile(c)?.as_str(), config(c)?.active_profile.as_str()), (GAMING, GAMING));
            Ok(())
        })
    }

    #[test]
    fn a_changed_fan_reaches_the_config_and_the_rest_of_the_profile_stays() -> AppResult<()> {
        Db::open_in_memory()?.run_blocking(|c| {
            set_fan(c, SILENT, "nct6793d/1", Some(&fixed(40)))?;
            set_fan(c, SILENT, "nct6793d/1", Some(&fixed(50)))?;
            let written = config(c)?;
            assert!(written.validate().is_ok());
            let silent = written.profile(SILENT).map_err(HardwareError::from)?;
            assert_eq!(silent.fan("nct6793d/1"), &fixed(50));
            assert_eq!(Some(silent.fan("nct6793d/2")), builtin(SILENT).map(|p| p.others).as_ref());
            assert_eq!(written.profiles.len(), 1, "an untouched profile is the service's own");
            set_fan(c, SILENT, "nct6793d/1", None)?;
            assert_eq!(config(c)?, Config::default());
            Ok(())
        })
    }

    #[test]
    fn what_the_service_would_refuse_is_not_saved() -> AppResult<()> {
        Db::open_in_memory()?.run_blocking(|c| {
            let falling = FanSettings {
                mode: FanMode::Curve { points: vec![CurvePoint { temp: 30, duty: 80 }, CurvePoint { temp: 60, duty: 20 }] },
                ..FanSettings::default()
            };
            assert_eq!(code(set_fan(c, SILENT, "a/1", Some(&falling))).as_deref(), Some("hardware.configInvalid"));
            assert_eq!(code(set_fan(c, SILENT, "C:\\x", Some(&fixed(40)))).as_deref(), Some("hardware.configInvalid"));
            assert_eq!(code(set_fan(c, BIOS, "a/1", Some(&fixed(40)))).as_deref(), Some("hardware.profileFixed"));
            assert_eq!(code(set_fan(c, "turbo", "a/1", Some(&fixed(40)))).as_deref(), Some("hardware.unknownProfile"));
            // A row someone edited is not trusted either.
            let rows = "INSERT INTO hardware_fan_configs (profile_id, fan_id, settings_json) VALUES ('silent', 'a/1', '{\"rampUp\": 0}'), ('silent', 'a/2', 'x')";
            c.execute(rows, [])?;
            assert_eq!(config(c)?, Config::default());
            Ok(())
        })
    }

    #[test]
    fn a_protected_fan_is_never_told_to_stop_and_the_users_choice_is_kept() -> AppResult<()> {
        Db::open_in_memory()?.run_blocking(|c| {
            c.execute("INSERT INTO hardware_fans (fan_id, protected) VALUES ('a/1', 1)", [])?;
            let points = vec![CurvePoint { temp: 40, duty: 0 }, CurvePoint { temp: 80, duty: 100 }];
            let curve = FanSettings { mode: FanMode::Curve { points }, min_duty: 5, zero_rpm: true, ..FanSettings::default() };
            for (chosen, mode) in [(fixed(0), FanMode::Fixed { duty: 20 }), (curve.clone(), curve.mode.clone())] {
                for fan in ["a/1", "a/2"] {
                    set_fan(c, SILENT, fan, Some(&chosen))?;
                }
                let silent = config(c)?.profile(SILENT).map_err(HardwareError::from)?;
                let written = silent.fan("a/1");
                assert_eq!((&written.mode, written.min_duty, written.zero_rpm), (&mode, 20, false));
                assert_eq!(silent.fan("a/2"), &chosen, "only the one that is protected");
                assert!(profiles(c)?.iter().any(|p| p.fans.get("a/1") == Some(&chosen)));
            }
            // A protected fan without settings of its own follows the profile: that must be safe too.
            for id in BUILTIN.iter().filter(|id| **id != BIOS) {
                let others = builtin(id).map(|p| p.others).unwrap_or_default();
                let mut guarded = others.clone();
                keep_turning(&mut guarded);
                assert_eq!(guarded, others, "{id}");
            }
            Ok(())
        })
    }

    #[test]
    fn a_fan_can_be_named_and_hidden() -> AppResult<()> {
        Db::open_in_memory()?.run_blocking(|c| {
            set_label(c, "a/1", Some("  Ön üst "), false)?;
            set_label(c, "a/2", None, true)?;
            let label = |fan: &str, name: Option<&str>, hidden| FanLabel { fan_id: fan.into(), name: name.map(str::to_owned), hidden };
            assert_eq!(labels(c)?, [label("a/1", Some("Ön üst"), false), label("a/2", None, true)]);
            assert_eq!(code(set_label(c, "a/1", Some(&"x".repeat(41)), false)).as_deref(), Some("hardware.nameTooLong"));
            set_label(c, "a/1", Some(" "), false)?;
            set_label(c, "a/2", None, false)?;
            assert!(labels(c)?.is_empty());
            Ok(())
        })
    }
}
