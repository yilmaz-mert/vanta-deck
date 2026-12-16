//! `config.json`: written by Vanta Deck, read by the service at its start and
//! on `reload_config`.
//!
//! The user may write this file, so nothing in it can switch the protection
//! off: the critical temperature and the duty of a fan without its sensor
//! only move within safe bounds, and who may talk to the service is not in
//! here at all (it is on the service's command line, set by an administrator).

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::error::{HwError, HwResult};
use crate::model::FanId;
use crate::profiles::{self, BIOS};

const VERSION: u32 = 1;
const MAX_FILE_BYTES: usize = 256 * 1024;
const MAX_PROFILES: usize = 50;
const MAX_FANS: usize = 64;
const MAX_SENSORS: usize = 8;

/// The two sources every computer has; any other name is a board sensor's id.
pub const CPU: &str = "cpu";
pub const GPU: &str = "gpu";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields, default)]
pub struct Config {
    pub version: u32,
    pub active_profile: String,
    /// A processor or graphics card this hot turns every controlled fan to 100 %.
    pub critical_temp_c: u8,
    /// For a fan whose sensor stopped answering.
    pub lost_sensor_duty: u8,
    /// The user's own, and ready-made ones they changed (same id).
    pub profiles: Vec<Profile>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Profile {
    pub id: String,
    #[serde(default)]
    pub fans: BTreeMap<FanId, FanSettings>,
    /// Every controllable fan not named in `fans`.
    #[serde(default)]
    pub others: FanSettings,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields, default)]
pub struct FanSettings {
    pub mode: FanMode,
    /// What a curve follows: [`CPU`], [`GPU`] or a board sensor's id.
    pub sensors: Vec<String>,
    pub combine: Combine,
    /// How far it must cool down before a fan slows down.
    pub hysteresis_c: u8,
    /// Time constant of the smoothing; 0 = none.
    pub smoothing_secs: u8,
    /// Percent per second.
    pub ramp_up: u8,
    pub ramp_down: u8,
    /// The slowest the fan may turn.
    pub min_duty: u8,
    /// A curve below `min_duty` stops the fan instead. Read for a curve only:
    /// a fixed duty says itself whether the fan stands still.
    pub zero_rpm: bool,
    /// A short push when it starts from standstill.
    pub kick_start: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase", deny_unknown_fields)]
pub enum FanMode {
    #[default]
    Bios,
    /// 0 stops the fan; less than it can turn at is the slowest it can.
    Fixed {
        duty: u8,
    },
    Curve {
        points: Vec<CurvePoint>,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CurvePoint {
    pub temp: u8,
    pub duty: u8,
}

/// Several sensors, one temperature.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Combine {
    #[default]
    Max,
    Avg,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            version: VERSION,
            active_profile: BIOS.to_owned(),
            critical_temp_c: 90,
            lost_sensor_duty: 75,
            profiles: Vec::new(),
        }
    }
}

impl Default for FanSettings {
    fn default() -> Self {
        Self {
            mode: FanMode::Bios,
            sensors: vec![CPU.to_owned(), GPU.to_owned()],
            combine: Combine::Max,
            hysteresis_c: 3,
            smoothing_secs: 3,
            ramp_up: 8,
            ramp_down: 4,
            min_duty: 20,
            zero_rpm: false,
            kick_start: true,
        }
    }
}

impl Config {
    pub fn parse(bytes: &[u8]) -> HwResult<Self> {
        if bytes.len() > MAX_FILE_BYTES {
            return Err(invalid("dosya 256 KB'tan büyük"));
        }
        // Windows editors and PowerShell put a BOM in front.
        let bytes = bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(bytes);
        let config: Self = serde_json::from_slice(bytes).map_err(|err| HwError::InvalidConfig(err.to_string()))?;
        config.validate()?;
        Ok(config)
    }

    pub fn validate(&self) -> HwResult<()> {
        if self.version != VERSION {
            return Err(invalid(format!("desteklenmeyen sürüm: {}", self.version)));
        }
        within("criticalTempC", self.critical_temp_c, 70, 100)?;
        within("lostSensorDuty", self.lost_sensor_duty, 50, 100)?;
        if self.profiles.len() > MAX_PROFILES {
            return Err(invalid(format!("en fazla {MAX_PROFILES} profil")));
        }
        for (i, profile) in self.profiles.iter().enumerate() {
            profile.validate()?;
            if self.profiles.iter().take(i).any(|other| other.id == profile.id) {
                return Err(invalid(format!("profil iki kez yazılmış: {}", profile.id)));
            }
        }
        self.profile(&self.active_profile).map(|_| ())
    }

    /// The user's version of a profile, else the ready-made one.
    pub fn profile(&self, id: &str) -> HwResult<Profile> {
        self.profiles
            .iter()
            .find(|profile| profile.id == id)
            .cloned()
            .or_else(|| profiles::builtin(id))
            .ok_or_else(|| HwError::UnknownProfile(id.to_owned()))
    }
}

impl Profile {
    pub fn fan(&self, id: &str) -> &FanSettings {
        self.fans.get(id).unwrap_or(&self.others)
    }

    pub fn validate(&self) -> HwResult<()> {
        if !is_id(&self.id) {
            return Err(invalid(format!("geçersiz profil kimliği: {}", self.id)));
        }
        // "Leave it to the BIOS" must always mean just that.
        if self.id == BIOS {
            return Err(invalid("BIOS profili değiştirilemez"));
        }
        if self.fans.len() > MAX_FANS {
            return Err(invalid(format!("en fazla {MAX_FANS} fan")));
        }
        if let Some(bad) = self.fans.keys().find(|id| !is_id(id)) {
            return Err(invalid(format!("geçersiz fan kimliği: {bad}")));
        }
        self.fans.values().chain([&self.others]).try_for_each(FanSettings::validate)
    }
}

impl FanSettings {
    pub fn validate(&self) -> HwResult<()> {
        within("hysteresisC", self.hysteresis_c, 0, 20)?;
        within("smoothingSecs", self.smoothing_secs, 0, 60)?;
        within("rampUp", self.ramp_up, 1, 100)?;
        within("rampDown", self.ramp_down, 1, 100)?;
        within("minDuty", self.min_duty, 0, 100)?;
        if self.sensors.is_empty() || self.sensors.len() > MAX_SENSORS {
            return Err(invalid(format!("bir fan için 1-{MAX_SENSORS} sensör")));
        }
        if let Some(bad) = self.sensors.iter().find(|id| !is_id(id)) {
            return Err(invalid(format!("geçersiz sensör: {bad}")));
        }
        match &self.mode {
            FanMode::Bios => Ok(()),
            FanMode::Fixed { duty } => within("duty", *duty, 0, 100),
            FanMode::Curve { points } => validate_curve(points),
        }
    }
}

fn validate_curve(points: &[CurvePoint]) -> HwResult<()> {
    if !(2..=12).contains(&points.len()) {
        return Err(invalid("eğri 2-12 noktadan oluşur"));
    }
    if points.iter().any(|p| p.temp > 100 || p.duty > 100) {
        return Err(invalid("eğri noktaları 0-100 °C ve %0-100 arasındadır"));
    }
    let rising = points.windows(2).all(|pair| matches!(pair, [a, b] if a.temp < b.temp && a.duty <= b.duty));
    if rising { Ok(()) } else { Err(invalid("eğri, sıcaklıkla birlikte yükselmelidir")) }
}

/// Ids come from files and the pipe and end up in messages and as map keys.
pub fn is_id(text: &str) -> bool {
    !text.is_empty() && text.len() <= 64 && text.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b"-_/.".contains(&b))
}

fn within(name: &str, value: u8, min: u8, max: u8) -> HwResult<()> {
    if (min..=max).contains(&value) { Ok(()) } else { Err(invalid(format!("{name} {min}-{max} arasında olmalı"))) }
}

fn invalid(text: impl Into<String>) -> HwError {
    HwError::InvalidConfig(text.into())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn refused(json: &str) -> bool {
        matches!(Config::parse(json.as_bytes()), Err(HwError::InvalidConfig(_) | HwError::UnknownProfile(_)))
    }

    fn with_fan(fan: &str) -> String {
        format!(r#"{{ "profiles": [{{ "id": "mine", "fans": {{ "nct6798d/1": {fan} }} }}] }}"#)
    }

    #[test]
    fn an_empty_object_leaves_every_fan_to_the_bios() -> HwResult<()> {
        let config = Config::parse(b"\xEF\xBB\xBF{}")?;
        assert_eq!(config, Config::default());
        assert_eq!((config.critical_temp_c, config.lost_sensor_duty), (90, 75));
        assert_eq!(config.profile(&config.active_profile)?.fan("any").mode, FanMode::Bios);
        Ok(())
    }

    #[test]
    fn every_field_is_read_under_its_published_name() -> HwResult<()> {
        let config = Config::parse(
            br#"{ "version": 1, "activeProfile": "mine", "criticalTempC": 85, "lostSensorDuty": 80,
                  "profiles": [{ "id": "mine",
                    "fans": { "nct6798d/1": { "mode": { "kind": "curve", "points": [{ "temp": 30, "duty": 20 }, { "temp": 80, "duty": 100 }] },
                                              "sensors": ["gpu"], "combine": "avg", "hysteresisC": 5, "smoothingSecs": 4,
                                              "rampUp": 10, "rampDown": 2, "minDuty": 25, "zeroRpm": true, "kickStart": false },
                              "nct6798d/2": { "mode": { "kind": "fixed", "duty": 60 } } },
                    "others": { "mode": { "kind": "bios" } } }] }"#,
        )?;
        let profile = config.profile("mine")?;
        let fan = profile.fan("nct6798d/1");
        assert_eq!((fan.hysteresis_c, fan.smoothing_secs, fan.ramp_up, fan.ramp_down, fan.min_duty), (5, 4, 10, 2, 25));
        assert!(fan.zero_rpm && !fan.kick_start && fan.combine == Combine::Avg);
        assert_eq!(profile.fan("nct6798d/2").mode, FanMode::Fixed { duty: 60 });
        assert_eq!(profile.fan("nct6798d/3").mode, FanMode::Bios, "the others");
        // What the app writes is what the service reads.
        let written = serde_json::to_vec(&config).map_err(|e| HwError::InvalidConfig(e.to_string()))?;
        assert_eq!(Config::parse(&written)?, config);
        Ok(())
    }

    /// The file belongs to a standard user; the service runs as LocalSystem.
    #[test]
    fn the_protection_cannot_be_configured_away() {
        for bad in [
            r#"{ "criticalTempC": 110 }"#,
            r#"{ "criticalTempC": 0 }"#,
            r#"{ "lostSensorDuty": 10 }"#,
            r#"{ "profiles": [{ "id": "bios", "others": { "mode": { "kind": "fixed", "duty": 0 } } }] }"#,
        ] {
            assert!(refused(bad), "{bad}");
        }
    }

    #[test]
    fn unusable_curves_names_and_values_are_refused() {
        for fan in [
            r#"{ "mode": { "kind": "curve", "points": [{ "temp": 30, "duty": 20 }] } }"#,
            r#"{ "mode": { "kind": "curve", "points": [{ "temp": 50, "duty": 20 }, { "temp": 50, "duty": 60 }] } }"#,
            r#"{ "mode": { "kind": "curve", "points": [{ "temp": 30, "duty": 60 }, { "temp": 50, "duty": 20 }] } }"#,
            r#"{ "mode": { "kind": "curve", "points": [{ "temp": 30, "duty": 20 }, { "temp": 120, "duty": 100 }] } }"#,
            r#"{ "mode": { "kind": "fixed", "duty": 101 } }"#,
            r#"{ "mode": { "kind": "warp" } }"#,
            r#"{ "sensors": [] }"#,
            r#"{ "sensors": ["c:\\x"] }"#,
            r#"{ "rampUp": 0 }"#,
            r#"{ "unknown": 1 }"#,
        ] {
            assert!(refused(&with_fan(fan)), "{fan}");
        }
        assert!(refused(r#"{ "activeProfile": "gone" }"#));
        assert!(refused(r#"{ "version": 2 }"#));
        assert!(refused(r#"{ "profiles": [{ "id": "a" }, { "id": "a" }] }"#));
        assert!(refused("not json"));
    }
}
