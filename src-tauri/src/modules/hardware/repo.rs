//! SQL of fan profiles and fans (migrations 27 and 28), and the service's config made of it.
//! A row that no longer parses is left out: that fan then follows its profile.

use std::collections::{BTreeMap, BTreeSet};

use rusqlite::{Connection, OptionalExtension, params};

use vanta_hw_service::config::{Config, CurvePoint, FanMode, FanSettings, Profile, is_id};
use vanta_hw_service::engine::CPU_FLOOR;
use vanta_hw_service::error::HwError;
use vanta_hw_service::model::FanId;
use vanta_hw_service::profiles::{BIOS, builtin};

use super::model::{FanChanges, FanLabel, FanProfile, HardwareError};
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
            Ok(FanProfile { id, name: r.get(1)?, fans: BTreeMap::new(), others, curves: BTreeMap::new() })
        })?
        .collect::<Result<Vec<_>, _>>()?;
    let mut query = c.prepare("SELECT profile_id, fan_id, settings_json, curve_json FROM hardware_fan_configs")?;
    let mut rows = query.query([])?;
    while let Some(row) = rows.next()? {
        let (profile, fan): (String, String) = (row.get(0)?, row.get(1)?);
        let settings = serde_json::from_str::<FanSettings>(&row.get::<_, String>(2)?).ok().filter(|settings| settings.validate().is_ok());
        let (Some(profile), Some(settings)) = (profiles.iter_mut().find(|p| p.id == profile), settings) else {
            tracing::warn!("an unreadable fan setting is ignored");
            continue;
        };
        let last = row.get::<_, Option<String>>(3)?.and_then(|json| serde_json::from_str::<Vec<CurvePoint>>(&json).ok());
        if let Some(points) = last.filter(|points| points_of(&settings).is_none() && is_curve(points)) {
            profile.curves.insert(fan.clone(), points);
        }
        profile.fans.insert(fan, settings);
    }
    Ok(profiles)
}

fn points_of(settings: &FanSettings) -> Option<&Vec<CurvePoint>> {
    match &settings.mode {
        FanMode::Curve { points } => Some(points),
        FanMode::Bios | FanMode::Fixed { .. } => None,
    }
}

fn is_curve(points: &[CurvePoint]) -> bool {
    FanSettings { mode: FanMode::Curve { points: points.to_vec() }, ..FanSettings::default() }.validate().is_ok()
}

fn json(value: &impl serde::Serialize) -> AppResult<String> {
    Ok(serde_json::to_string(value).map_err(|err| HardwareError::from(HwError::InvalidConfig(err.to_string())))?)
}

/// Everything or nothing: refused as a whole when the service would not take
/// one of them.
pub fn set_fans(c: &mut Connection, profile: &str, changes: &FanChanges) -> AppResult<()> {
    if profile == BIOS {
        return Err(HardwareError::ProfileFixed.into());
    }
    let tx = c.transaction()?;
    let mut all = profiles(&tx)?;
    let Some(chosen) = all.iter_mut().find(|p| p.id == profile) else {
        return Err(HardwareError::from(HwError::UnknownProfile(profile.to_owned())).into());
    };
    for (fan, settings) in changes {
        let before = chosen.fans.remove(fan);
        let Some(settings) = settings else {
            tx.execute("DELETE FROM hardware_fan_configs WHERE profile_id = ?1 AND fan_id = ?2", params![profile, fan])?;
            continue;
        };
        let curve = points_of(settings).or(before.as_ref().and_then(points_of)).or(chosen.curves.get(fan)).map(json).transpose()?;
        tx.execute(
            "INSERT INTO hardware_fan_configs (profile_id, fan_id, settings_json, curve_json) VALUES (?1, ?2, ?3, ?4)
             ON CONFLICT (profile_id, fan_id) DO UPDATE SET settings_json = excluded.settings_json, curve_json = excluded.curve_json",
            params![profile, fan, json(settings)?, curve],
        )?;
        chosen.fans.insert(fan.clone(), settings.clone());
    }
    config_of(BIOS, &all, &BTreeSet::new()).validate().map_err(HardwareError::from)?;
    Ok(tx.commit()?)
}

pub fn labels(c: &Connection) -> AppResult<Vec<FanLabel>> {
    let mut query = c.prepare("SELECT fan_id, name, hidden, position, protected FROM hardware_fans ORDER BY position IS NULL, position, fan_id")?;
    let labels = query.query_map([], |r| Ok(FanLabel { fan_id: r.get(0)?, name: r.get(1)?, hidden: r.get(2)?, position: r.get(3)?, protected: r.get(4)? }))?;
    Ok(labels.collect::<Result<_, _>>()?)
}

fn known_form(fan: &str) -> AppResult<()> {
    if is_id(fan) { Ok(()) } else { Err(HardwareError::from(HwError::UnknownFan(fan.to_owned())).into()) }
}

/// An empty name gives the fan its own back. The row stays: the page shows a
/// socket the user said something about, even one it would hide by itself.
pub fn set_label(c: &Connection, fan: &str, name: Option<&str>, hidden: bool) -> AppResult<()> {
    known_form(fan)?;
    let name = name.map(str::trim).filter(|name| !name.is_empty());
    if name.is_some_and(|name| name.chars().count() > MAX_NAME_CHARS || name.chars().any(char::is_control)) {
        return Err(HardwareError::NameTooLong(MAX_NAME_CHARS as u64).into());
    }
    c.execute(
        "INSERT INTO hardware_fans (fan_id, name, hidden) VALUES (?1, ?2, ?3)
         ON CONFLICT (fan_id) DO UPDATE SET name = excluded.name, hidden = excluded.hidden",
        params![fan, name, hidden],
    )?;
    Ok(())
}

/// The list's new order. Fans it does not name come after the ones it does.
pub fn set_order(c: &mut Connection, fans: &[FanId]) -> AppResult<()> {
    fans.iter().try_for_each(|fan| known_form(fan))?;
    let tx = c.transaction()?;
    tx.execute("UPDATE hardware_fans SET position = NULL", [])?;
    for (place, fan) in (0u32..).zip(fans) {
        tx.execute(
            "INSERT INTO hardware_fans (fan_id, position) VALUES (?1, ?2) ON CONFLICT (fan_id) DO UPDATE SET position = excluded.position",
            params![fan, place],
        )?;
    }
    Ok(tx.commit()?)
}

pub fn set_protected(c: &Connection, fan: &str, on: bool) -> AppResult<()> {
    known_form(fan)?;
    c.execute("INSERT INTO hardware_fans (fan_id, protected) VALUES (?1, ?2) ON CONFLICT (fan_id) DO UPDATE SET protected = excluded.protected", params![fan, on])?;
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
    use vanta_hw_service::profiles::{BUILTIN, GAMING, SILENT};

    use super::*;
    use crate::core::db::Db;

    fn fixed(duty: u8) -> FanSettings {
        FanSettings { mode: FanMode::Fixed { duty }, ..FanSettings::default() }
    }

    fn curve(points: &[(u8, u8)]) -> FanSettings {
        let points = points.iter().map(|&(temp, duty)| CurvePoint { temp, duty }).collect();
        FanSettings { mode: FanMode::Curve { points }, ..FanSettings::default() }
    }

    fn set_fan(c: &mut Connection, profile: &str, fan: &str, settings: Option<&FanSettings>) -> AppResult<()> {
        set_fans(c, profile, &FanChanges::from([(fan.to_owned(), settings.cloned())]))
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
            let falling = curve(&[(30, 80), (60, 20)]);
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
    fn several_fans_are_saved_together_or_not_at_all() -> AppResult<()> {
        Db::open_in_memory()?.run_blocking(|c| {
            let changes = |second: Option<FanSettings>| FanChanges::from([("a/1".into(), Some(fixed(40))), ("a/2".into(), second)]);
            assert_eq!(code(set_fans(c, SILENT, &changes(Some(curve(&[(30, 80), (60, 20)]))))).as_deref(), Some("hardware.configInvalid"));
            assert_eq!(config(c)?, Config::default(), "the good one is not saved alone");
            set_fans(c, SILENT, &changes(Some(fixed(60))))?;
            set_fans(c, SILENT, &changes(None))?;
            let silent = profiles(c)?.into_iter().find(|p| p.id == SILENT);
            assert_eq!(silent.map(|p| p.fans), Some(BTreeMap::from([("a/1".into(), fixed(40))])));
            Ok(())
        })
    }

    #[test]
    fn a_fans_last_curve_outlives_a_fixed_speed() -> AppResult<()> {
        Db::open_in_memory()?.run_blocking(|c| {
            let last = |c: &Connection| -> AppResult<Option<Vec<CurvePoint>>> { Ok(profiles(c)?.into_iter().find(|p| p.id == SILENT).and_then(|mut p| p.curves.remove("a/1"))) };
            let mine = curve(&[(30, 25), (70, 90)]);
            set_fan(c, SILENT, "a/1", Some(&mine))?;
            assert_eq!(last(c)?, None, "it is still on it");
            // As one saved before the column existed.
            c.execute("UPDATE hardware_fan_configs SET curve_json = NULL", [])?;
            for duty in [40, 0] {
                set_fan(c, SILENT, "a/1", Some(&fixed(duty)))?;
                assert_eq!(last(c)?.as_ref(), points_of(&mine), "{duty}");
            }
            c.execute("UPDATE hardware_fan_configs SET curve_json = '[{\"temp\":60,\"duty\":90},{\"temp\":30,\"duty\":20}]'", [])?;
            assert_eq!(last(c)?, None, "one the service would refuse is not offered");
            set_fan(c, SILENT, "a/1", Some(&mine))?;
            set_fan(c, SILENT, "a/1", None)?;
            set_fan(c, SILENT, "a/1", Some(&fixed(40)))?;
            assert_eq!(last(c)?, None, "going back to the profile's own forgets it");
            Ok(())
        })
    }

    #[test]
    fn a_protected_fan_is_never_told_to_stop_and_the_users_choice_is_kept() -> AppResult<()> {
        Db::open_in_memory()?.run_blocking(|c| {
            set_protected(c, "a/1", true)?;
            let curve = FanSettings { min_duty: 5, zero_rpm: true, ..curve(&[(40, 0), (80, 100)]) };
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
            set_protected(c, "a/1", false)?;
            assert_eq!(config(c)?.profile(SILENT).map_err(HardwareError::from)?.fan("a/1"), &curve);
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
            let label = |fan: &str, name: Option<&str>, hidden| FanLabel { fan_id: fan.into(), name: name.map(str::to_owned), hidden, position: None, protected: false };
            assert_eq!(labels(c)?, [label("a/1", Some("Ön üst"), false), label("a/2", None, true)]);
            assert_eq!(code(set_label(c, "a/1", Some(&"x".repeat(41)), false)).as_deref(), Some("hardware.nameTooLong"));
            assert_eq!(code(set_label(c, "C:\\x", None, true)).as_deref(), Some("hardware.unknownFan"));
            set_label(c, "a/1", Some(" "), false)?;
            set_label(c, "a/2", None, false)?;
            assert_eq!(labels(c)?, [label("a/1", None, false), label("a/2", None, false)], "shown on purpose is not the same as never asked");
            Ok(())
        })
    }

    #[test]
    fn fans_keep_the_users_order_and_everything_else_said_about_them() -> AppResult<()> {
        Db::open_in_memory()?.run_blocking(|c| {
            let order = |c: &Connection| -> AppResult<Vec<(String, Option<u32>)>> { Ok(labels(c)?.into_iter().map(|l| (l.fan_id, l.position)).collect()) };
            set_label(c, "a/1", Some("Arka"), true)?;
            set_protected(c, "a/3", true)?;
            set_order(c, &["a/3".into(), "a/2".into(), "a/1".into()])?;
            assert_eq!(order(c)?, [("a/3".into(), Some(0)), ("a/2".into(), Some(1)), ("a/1".into(), Some(2))]);
            // Renaming or showing a fan leaves it where it is.
            set_label(c, "a/1", Some("Arka"), false)?;
            // One that is not named goes to the end, and nothing is forgotten.
            set_order(c, &["a/1".into(), "a/2".into()])?;
            assert_eq!(order(c)?, [("a/1".into(), Some(0)), ("a/2".into(), Some(1)), ("a/3".into(), None)]);
            let found = labels(c)?;
            assert!(found.iter().any(|l| l.name.as_deref() == Some("Arka") && !l.hidden) && found.iter().any(|l| l.fan_id == "a/3" && l.protected));
            assert_eq!(code(set_order(c, &["a/2".into(), "a 1".into()])).as_deref(), Some("hardware.unknownFan"));
            assert_eq!(labels(c)?, found, "all of it or nothing");
            Ok(())
        })
    }
}
