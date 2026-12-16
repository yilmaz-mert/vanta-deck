//! Decides once a second what every fan should do. It never touches the
//! hardware: [`Engine::tick`] turns readings into one [`Command`] per fan and
//! the runtime carries them out.
//!
//! # Who decides about a fan (first match wins)
//! 1. calibration of this very fan (it aborts itself before it gets hot),
//! 2. critical temperature → 100 %,
//! 3. boost → 100 %,
//! 4. "which fan is this?" → 80 % for a moment,
//! 5. paused → the BIOS,
//! 6. a duty set by hand,
//! 7. the profile; a lost sensor → the safe duty.
//!
//! Safety never waits for the ramp. Everything else does.

pub mod calibration;
pub mod curve;
pub mod sensors;

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

use crate::config::{Config, FanMode, FanSettings, Profile};
use crate::error::{HwError, HwResult, ReportedError};
use crate::model::{FanId, FanReading, Readings};
use calibration::{Calibration, Progress, Run};
use sensors::{Mixed, Sensors};

pub const IDENTIFY_SECS: u32 = 5;
pub const IDENTIFY_DUTY: u8 = 80;
pub const MAX_BOOST_SECS: u32 = 600;

/// Below the critical temperature by this much the fans are normal again.
const CRITICAL_RELEASE_C: f32 = 3.0;
/// A fan is only stopped for calibration this far below critical …
const CALIBRATION_START_MARGIN_C: f32 = 20.0;
/// … and gets its curve back at this distance.
const CALIBRATION_ABORT_MARGIN_C: f32 = 10.0;
/// The slow sensors need a moment after the start; until then nothing is taken
/// from the BIOS.
const WARM_UP_SECS: f32 = 6.0;
const KICK_SECS: f32 = 2.0;
/// Enough for nearly every fan; calibration replaces it with the fan's own.
const KICK_DUTY: u8 = 60;
/// A fan that is powered, used to turn and shows no speed for this long.
const STALL_SECS: f32 = 4.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Command {
    /// Leave it to, or give it back to, the BIOS.
    Bios,
    Duty(u8),
}

/// Why a fan does what it does.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Control {
    #[default]
    Bios,
    Fixed,
    Curve,
    Override,
    Identify,
    Calibrating,
    Boost,
    Critical,
    LostSensor,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct FanStatus {
    pub control: Control,
    pub target_duty: Option<u8>,
    /// Where on its curve it stands: smoothed, after hysteresis.
    pub temp_c: Option<f32>,
    pub stalled: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct EngineStatus {
    pub paused: bool,
    pub critical: bool,
    pub boost_secs_left: u32,
    pub calibration: Option<Progress>,
    pub fans: BTreeMap<FanId, FanStatus>,
    pub warnings: Vec<ReportedError>,
}

#[derive(Debug, Default)]
struct Fan {
    /// `None` while the BIOS has it.
    duty: Option<f32>,
    smoothed: Option<f32>,
    held: Option<f32>,
    kick_left: f32,
    has_turned: bool,
    still_for: f32,
    status: FanStatus,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Wanted {
    Bios,
    /// At once.
    Now(u8, Control),
    /// Along the ramp, with the floor and the start-up push.
    Ramped(f32, Control),
}

#[derive(Debug)]
pub struct Engine {
    critical_temp: f32,
    lost_duty: u8,
    profile: Profile,
    sensors: Sensors,
    fans: BTreeMap<FanId, Fan>,
    controllable: BTreeSet<FanId>,
    overrides: BTreeMap<FanId, u8>,
    identifying: Option<(FanId, f32)>,
    boost_left: f32,
    calibration: Option<Run>,
    calibrations: BTreeMap<FanId, Calibration>,
    calibration_changed: bool,
    calibration_too_hot: bool,
    paused: bool,
    critical: bool,
    uptime: f32,
}

impl Engine {
    pub fn new(config: &Config, calibrations: BTreeMap<FanId, Calibration>) -> HwResult<Self> {
        Ok(Self {
            critical_temp: f32::from(config.critical_temp_c),
            lost_duty: config.lost_sensor_duty,
            profile: config.profile(&config.active_profile)?,
            sensors: Sensors::default(),
            fans: BTreeMap::new(),
            controllable: BTreeSet::new(),
            overrides: BTreeMap::new(),
            identifying: None,
            boost_left: 0.0,
            calibration: None,
            calibrations,
            calibration_changed: false,
            calibration_too_hot: false,
            paused: false,
            critical: false,
            uptime: 0.0,
        })
    }

    /// Keeps the fans' present speed, so a change is a ramp and not a jump, and
    /// a pause: only the user lifts that.
    pub fn configure(&mut self, config: &Config) -> HwResult<()> {
        let profile = config.profile(&config.active_profile)?;
        self.critical_temp = f32::from(config.critical_temp_c);
        self.lost_duty = config.lost_sensor_duty;
        self.profile = profile;
        self.overrides.clear();
        Ok(())
    }

    /// Choosing a profile also ends what was set by hand and the pause.
    pub fn set_profile(&mut self, profile: Profile) {
        self.profile = profile;
        self.overrides.clear();
        self.paused = false;
    }

    pub fn profile_id(&self) -> &str {
        &self.profile.id
    }

    /// `None` gives the fan back to the profile.
    pub fn set_override(&mut self, fan: &str, duty: Option<u8>) -> HwResult<()> {
        self.check_fan(fan)?;
        match duty {
            Some(duty) if duty > 100 => return Err(HwError::BadRequest("duty > 100".into())),
            Some(duty) => self.overrides.insert(fan.to_owned(), duty),
            None => self.overrides.remove(fan),
        };
        Ok(())
    }

    pub fn identify(&mut self, fan: &str) -> HwResult<()> {
        self.check_fan(fan)?;
        if self.calibration.is_some() {
            return Err(HwError::Busy);
        }
        #[expect(clippy::cast_precision_loss, reason = "5")]
        let secs = IDENTIFY_SECS as f32;
        self.identifying = Some((fan.to_owned(), secs));
        Ok(())
    }

    /// An empty list ends a running calibration.
    pub fn calibrate(&mut self, fans: Vec<FanId>) -> HwResult<()> {
        if fans.is_empty() {
            self.end_calibration();
            return Ok(());
        }
        fans.iter().try_for_each(|fan| self.check_fan(fan))?;
        if self.calibration.is_some() || self.boost_left > 0.0 {
            return Err(HwError::Busy);
        }
        // Without any temperature nobody would notice that it gets hot.
        if self.sensors.hottest().is_none_or(|temp| temp > self.critical_temp - CALIBRATION_START_MARGIN_C) {
            return Err(HwError::TooHot);
        }
        let mut unique = fans;
        unique.sort_unstable();
        unique.dedup();
        self.identifying = None;
        self.calibration_too_hot = false;
        self.calibration = Some(Run::new(unique));
        Ok(())
    }

    /// 0 ends it.
    pub fn boost(&mut self, secs: u32) {
        #[expect(clippy::cast_precision_loss, reason = "at most 600")]
        let secs = secs.min(MAX_BOOST_SECS) as f32;
        self.boost_left = secs;
        if secs > 0.0 {
            self.end_calibration();
        }
    }

    /// Every fan back to the BIOS until it is lifted or a profile is chosen.
    pub fn pause(&mut self, paused: bool) {
        self.paused = paused;
        if paused {
            self.boost_left = 0.0;
            self.identifying = None;
            self.overrides.clear();
            self.end_calibration();
        }
    }

    pub fn calibrations(&self) -> &BTreeMap<FanId, Calibration> {
        &self.calibrations
    }

    /// `true` once after new results.
    pub fn take_calibration_change(&mut self) -> bool {
        std::mem::take(&mut self.calibration_changed)
    }

    pub fn tick(&mut self, readings: &Readings, dt: f32) -> BTreeMap<FanId, Command> {
        self.uptime += dt;
        self.sensors.update(readings, dt);
        self.controllable = readings.fans.iter().filter(|fan| fan.controllable).map(|fan| fan.id.clone()).collect();
        self.watch_critical();
        self.step_calibration(readings, dt);

        let commands = readings.fans.iter().filter(|fan| fan.controllable).map(|reading| (reading.id.clone(), self.decide(reading, dt))).collect();

        // Afterwards, so that "5 seconds" are five ticks.
        self.boost_left = (self.boost_left - dt).max(0.0);
        if let Some((_, left)) = &mut self.identifying {
            *left -= dt;
        }
        self.identifying.take_if(|(_, left)| *left <= 0.0);
        commands
    }

    pub fn status(&self) -> EngineStatus {
        let fans: BTreeMap<FanId, FanStatus> =
            self.fans.iter().filter(|(id, _)| self.controllable.contains(*id)).map(|(id, fan)| (id.clone(), fan.status.clone())).collect();
        let mut warnings = Vec::new();
        let mut warn = |code: &str, message: String| warnings.push(ReportedError { code: code.to_owned(), message });
        if self.critical {
            warn("hardware.critical", "Kritik sıcaklık: kontrollü fanlar tam hızda".into());
        }
        if self.calibration_too_hot {
            warn("hardware.calibrationTooHot", "Kalibrasyon, sıcaklık yükseldiği için durduruldu".into());
        }
        for (id, fan) in &fans {
            if fan.control == Control::LostSensor {
                warn("hardware.sensorLost", format!("{id}: sıcaklık sensörü yanıt vermiyor, fan güvenli hızda"));
            }
            if fan.stalled {
                warn("hardware.fanStalled", format!("{id}: fan dönmüyor"));
            }
        }
        EngineStatus {
            paused: self.paused,
            critical: self.critical,
            #[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "0-600")]
            boost_secs_left: self.boost_left.ceil() as u32,
            calibration: self.calibration.as_ref().and_then(Run::progress),
            fans,
            warnings,
        }
    }

    fn check_fan(&self, fan: &str) -> HwResult<()> {
        if self.controllable.contains(fan) { Ok(()) } else { Err(HwError::UnknownFan(fan.to_owned())) }
    }

    /// Once hot, only a temperature that says otherwise ends it: no reading is
    /// not "cool".
    fn watch_critical(&mut self) {
        if let Some(temp) = self.sensors.hottest() {
            self.critical = if self.critical { temp > self.critical_temp - CRITICAL_RELEASE_C } else { temp >= self.critical_temp };
        }
    }

    fn step_calibration(&mut self, readings: &Readings, dt: f32) {
        let Some(run) = &mut self.calibration else { return };
        if self.sensors.hottest().is_none_or(|temp| temp > self.critical_temp - CALIBRATION_ABORT_MARGIN_C) {
            self.calibration_too_hot = true;
            self.end_calibration();
            return;
        }
        let rpm = run.duty().and_then(|(id, _)| readings.fan(id)).and_then(|fan| fan.rpm);
        run.step(rpm, dt);
        if run.is_done() {
            self.end_calibration();
        }
    }

    /// Keeps what was found so far.
    fn end_calibration(&mut self) {
        let Some(run) = self.calibration.take() else { return };
        let results = run.into_results();
        self.calibration_changed |= !results.is_empty();
        self.calibrations.extend(results);
    }

    fn decide(&mut self, reading: &FanReading, dt: f32) -> Command {
        let id = reading.id.as_str();
        // Taken out so that the rest of `self` stays readable.
        let mut fan = self.fans.remove(id).unwrap_or_default();
        let settings = self.profile.fan(id);
        let calibration = self.calibrations.get(id).copied().filter(|found| found.connected).unwrap_or_default();

        let wanted = self.wanted(id, settings, &mut fan, dt);
        fan.status.target_duty = None;
        let command = match wanted {
            Wanted::Bios => {
                fan.release();
                Command::Bios
            }
            Wanted::Now(duty, control) => {
                fan.duty = Some(f32::from(duty));
                fan.kick_left = 0.0;
                fan.status.control = control;
                Command::Duty(duty)
            }
            Wanted::Ramped(target, control) => {
                fan.status.control = control;
                Command::Duty(fan.follow(target, reading, settings, calibration, dt))
            }
        };
        if let Command::Duty(duty) = command {
            fan.status.target_duty = Some(duty);
        }
        fan.watch_stall(command, reading, wanted, dt);
        self.fans.insert(reading.id.clone(), fan);
        command
    }

    fn wanted(&self, id: &str, settings: &FanSettings, fan: &mut Fan, dt: f32) -> Wanted {
        if let Some((_, duty)) = self.calibration.as_ref().and_then(Run::duty).filter(|(current, _)| *current == id) {
            return Wanted::Now(duty, Control::Calibrating);
        }
        let identified = self.identifying.as_ref().is_some_and(|(current, _)| current == id);
        let by_hand = self.overrides.get(id).copied();
        let ours = self.boost_left > 0.0 || identified || (!self.paused && (by_hand.is_some() || settings.mode != FanMode::Bios));
        if !ours {
            return Wanted::Bios;
        }
        if self.critical {
            return Wanted::Now(100, Control::Critical);
        }
        if self.boost_left > 0.0 {
            return Wanted::Now(100, Control::Boost);
        }
        if identified {
            return Wanted::Now(IDENTIFY_DUTY, Control::Identify);
        }
        if let Some(duty) = by_hand {
            return Wanted::Ramped(f32::from(duty), Control::Override);
        }
        match &settings.mode {
            FanMode::Bios => Wanted::Bios,
            FanMode::Fixed { duty } => Wanted::Ramped(f32::from(*duty), Control::Fixed),
            FanMode::Curve { points } => {
                let (temp, lost) = match self.sensors.mix(&settings.sensors, settings.combine) {
                    Mixed::Temp(temp) => (Some(temp), false),
                    Mixed::Lost(rest) => (rest, true),
                };
                let on_curve = temp.map(|temp| {
                    let smoothed = curve::smooth(fan.smoothed, temp, dt, f32::from(settings.smoothing_secs));
                    let held = curve::hold(fan.held, smoothed, f32::from(settings.hysteresis_c));
                    (fan.smoothed, fan.held, fan.status.temp_c) = (Some(smoothed), Some(held), Some(held));
                    curve::interpolate(points, held)
                });
                match on_curve {
                    Some(duty) if !lost => Wanted::Ramped(duty, Control::Curve),
                    _ if self.uptime < WARM_UP_SECS && fan.duty.is_none() => Wanted::Bios,
                    rest => {
                        #[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "0-100")]
                        let duty = rest.unwrap_or(0.0).round() as u8;
                        Wanted::Now(duty.max(self.lost_duty), Control::LostSensor)
                    }
                }
            }
        }
    }
}

impl Fan {
    fn release(&mut self) {
        let has_turned = self.has_turned;
        *self = Self { has_turned, ..Self::default() };
    }

    /// One step along the ramp.
    fn follow(&mut self, target: f32, reading: &FanReading, settings: &FanSettings, calibration: Calibration, dt: f32) -> u8 {
        let floor = f32::from(settings.min_duty.max(calibration.min_spin_duty));
        let target = if target >= floor {
            target
        } else if settings.zero_rpm {
            0.0
        } else {
            floor
        };
        // Taken over from the BIOS: go on from where it is.
        let current = self.duty.or(reading.duty_percent).unwrap_or(target).clamp(0.0, 100.0);
        let next = curve::ramp(current, target, f32::from(settings.ramp_up), f32::from(settings.ramp_down), dt);
        let next = curve::above_floor(next, target, floor);
        self.duty = Some(next);

        let starts = next > 0.0 && (current <= 0.0 || self.still_for > STALL_SECS);
        if starts && settings.kick_start && self.kick_left <= 0.0 {
            self.kick_left = KICK_SECS;
        }
        #[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "clamped to 0-100")]
        let duty = next.round().clamp(0.0, 100.0) as u8;
        if self.kick_left > 0.0 && duty > 0 {
            self.kick_left -= dt;
            let push = if calibration.start_duty > 0 { calibration.start_duty.saturating_add(10).min(100) } else { KICK_DUTY };
            return duty.max(push);
        }
        duty
    }

    fn watch_stall(&mut self, command: Command, reading: &FanReading, wanted: Wanted, dt: f32) {
        let turns = reading.rpm.is_some_and(|rpm| rpm > 0);
        self.has_turned |= turns;
        let calibrating = matches!(wanted, Wanted::Now(_, Control::Calibrating));
        let powered = matches!(command, Command::Duty(duty) if duty > 0);
        if turns || !powered || calibrating || !self.has_turned || reading.rpm.is_none() {
            self.still_for = 0.0;
            self.status.stalled = false;
            return;
        }
        if self.still_for > STALL_SECS {
            // The push was just given; wait again before the next one.
            self.still_for = 0.0;
            self.status.stalled = true;
        }
        self.still_for += dt;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::{CPU, Combine, CurvePoint, GPU};
    use crate::model::{CpuReading, GpuReading};
    use crate::profiles::{BIOS, GAMING, MAX, SILENT, builtin};

    const FAN: &str = "nct6798d/1";
    const OTHER: &str = "nct6798d/2";

    struct World {
        engine: Engine,
        readings: Readings,
    }

    impl World {
        fn new(fan: FanSettings) -> HwResult<Self> {
            let profile = Profile { id: "test".into(), fans: BTreeMap::from([(FAN.to_owned(), fan)]), others: FanSettings::default() };
            let config = Config { active_profile: "test".into(), profiles: vec![profile], ..Config::default() };
            Ok(Self { engine: Engine::new(&config, BTreeMap::new())?, readings: readings(Some(50.0), None) })
        }

        fn builtin(id: &str) -> HwResult<Self> {
            let config = Config { active_profile: id.into(), ..Config::default() };
            Ok(Self { engine: Engine::new(&config, BTreeMap::new())?, readings: readings(Some(50.0), Some(50.0)) })
        }

        fn temps(&mut self, cpu: Option<f32>, gpu: Option<f32>) -> &mut Self {
            self.readings = Readings { fans: std::mem::take(&mut self.readings.fans), ..readings(cpu, gpu) };
            self
        }

        fn tick(&mut self) -> Option<Command> {
            self.engine.tick(&self.readings, 1.0).get(FAN).copied()
        }

        fn run(&mut self, ticks: usize) -> Option<Command> {
            (0..ticks).map(|_| self.tick()).last().flatten()
        }

        fn control(&self) -> Control {
            self.engine.status().fans.get(FAN).map(|fan| fan.control).unwrap_or_default()
        }

        fn warns(&self, code: &str) -> bool {
            self.engine.status().warnings.iter().any(|warning| warning.code == code)
        }
    }

    fn fan(id: &str) -> FanReading {
        FanReading { id: id.into(), label: id.into(), rpm: Some(900), duty_percent: Some(40.0), controllable: true }
    }

    fn readings(cpu: Option<f32>, gpu: Option<f32>) -> Readings {
        Readings {
            cpu: CpuReading { temp_c: cpu, ..CpuReading::default() },
            gpus: vec![GpuReading { temp_c: gpu, ..GpuReading::default() }],
            fans: vec![fan(FAN), fan(OTHER), FanReading { controllable: false, ..fan("gpu/0") }],
            ..Readings::default()
        }
    }

    /// 40 °C → 20 %, 80 °C → 100 %, without smoothing and almost without ramp.
    fn direct() -> FanSettings {
        FanSettings {
            mode: FanMode::Curve { points: vec![CurvePoint { temp: 40, duty: 20 }, CurvePoint { temp: 80, duty: 100 }] },
            hysteresis_c: 0,
            smoothing_secs: 0,
            ramp_up: 100,
            ramp_down: 100,
            min_duty: 20,
            ..FanSettings::default()
        }
    }

    #[test]
    fn the_bios_profile_touches_nothing() -> HwResult<()> {
        let mut world = World::builtin(BIOS)?;
        assert_eq!(world.temps(Some(99.0), Some(99.0)).run(5), Some(Command::Bios), "not even when it is hot: the BIOS has them");
        assert_eq!(world.control(), Control::Bios);
        Ok(())
    }

    #[test]
    fn a_curve_follows_the_hotter_of_cpu_and_gpu() -> HwResult<()> {
        let mut world = World::new(direct())?;
        assert_eq!(world.temps(Some(50.0), Some(70.0)).run(2), Some(Command::Duty(80)));
        assert_eq!(world.temps(Some(60.0), Some(40.0)).run(2), Some(Command::Duty(60)));
        assert_eq!(world.engine.tick(&world.readings, 1.0).get(OTHER), Some(&Command::Bios), "set for one fan only");
        assert!(!world.engine.tick(&world.readings, 1.0).contains_key("gpu/0"), "read-only fans get no command");
        Ok(())
    }

    #[test]
    fn an_average_and_a_single_source_are_respected() -> HwResult<()> {
        let mut world = World::new(FanSettings { combine: Combine::Avg, ..direct() })?;
        assert_eq!(world.temps(Some(50.0), Some(70.0)).run(2), Some(Command::Duty(60)));
        let mut world = World::new(FanSettings { sensors: vec![CPU.into()], ..direct() })?;
        assert_eq!(world.temps(Some(50.0), Some(79.0)).run(2), Some(Command::Duty(40)));
        Ok(())
    }

    #[test]
    fn speeding_up_and_slowing_down_have_their_own_ramp() -> HwResult<()> {
        let mut world = World::new(FanSettings { ramp_up: 10, ramp_down: 5, ..direct() })?;
        world.temps(Some(80.0), None);
        let up: Vec<_> = (0..7).map(|_| world.tick()).collect();
        assert_eq!(up, [50, 60, 70, 80, 90, 100, 100].map(|d| Some(Command::Duty(d))), "from the BIOS's 40 %");
        world.temps(Some(40.0), None);
        assert_eq!((world.tick(), world.tick()), (Some(Command::Duty(95)), Some(Command::Duty(90))));
        Ok(())
    }

    #[test]
    fn a_small_dip_does_not_slow_the_fan() -> HwResult<()> {
        let mut world = World::new(FanSettings { hysteresis_c: 5, ..direct() })?;
        assert_eq!(world.temps(Some(70.0), None).run(2), Some(Command::Duty(80)));
        assert_eq!(world.temps(Some(66.0), None).run(5), Some(Command::Duty(80)));
        assert_eq!(world.temps(Some(60.0), None).run(5), Some(Command::Duty(70)), "5 °C behind");
        Ok(())
    }

    #[test]
    fn smoothing_swallows_a_spike() -> HwResult<()> {
        let mut world = World::new(FanSettings { smoothing_secs: 10, ..direct() })?;
        world.temps(Some(50.0), None).run(3);
        let spike = world.temps(Some(80.0), None).tick();
        assert!(matches!(spike, Some(Command::Duty(40..=47))), "{spike:?}");
        Ok(())
    }

    #[test]
    fn critical_means_full_speed_at_once_and_until_it_is_cooler() -> HwResult<()> {
        let mut world = World::builtin(SILENT)?;
        world.run(5);
        assert_eq!(world.temps(Some(50.0), Some(90.0)).tick(), Some(Command::Duty(100)), "no ramp");
        assert!(world.control() == Control::Critical && world.warns("hardware.critical"));
        assert_eq!(world.temps(Some(50.0), Some(88.0)).run(3), Some(Command::Duty(100)), "not cooler by 3 °C yet");
        assert_eq!(world.temps(None, None).run(10), Some(Command::Duty(100)), "no reading is not cool");
        world.temps(Some(50.0), Some(60.0)).tick();
        assert!(!world.warns("hardware.critical") && world.control() == Control::Curve);
        assert!(matches!(world.run(2), Some(Command::Duty(90..=99))), "and then slowly down");
        Ok(())
    }

    #[test]
    fn a_fan_whose_sensor_went_away_runs_at_the_safe_duty() -> HwResult<()> {
        let mut world = World::new(direct())?;
        world.temps(Some(45.0), Some(50.0)).run(3);
        assert_eq!(world.temps(Some(45.0), None).run(3), Some(Command::Duty(40)), "one missed reading is nothing");
        assert_eq!(world.tick(), Some(Command::Duty(75)));
        assert!(world.control() == Control::LostSensor && world.warns("hardware.sensorLost"));
        assert_eq!(world.temps(Some(78.0), None).run(2), Some(Command::Duty(96)), "the sensor that is left may want more");
        assert_eq!(world.temps(Some(45.0), Some(45.0)).run(2), Some(Command::Duty(30)), "back to normal");
        Ok(())
    }

    #[test]
    fn nothing_is_taken_from_the_bios_before_there_is_a_temperature() -> HwResult<()> {
        let mut world = World::new(direct())?;
        assert_eq!(world.temps(None, None).run(5), Some(Command::Bios));
        assert_eq!(world.run(3), Some(Command::Duty(75)), "but not forever");
        Ok(())
    }

    #[test]
    fn a_fan_never_turns_slower_than_its_floor_but_may_stand_still() -> HwResult<()> {
        let low = FanSettings {
            mode: FanMode::Curve { points: vec![CurvePoint { temp: 40, duty: 0 }, CurvePoint { temp: 80, duty: 100 }] },
            min_duty: 30,
            ..direct()
        };
        let mut world = World::new(low.clone())?;
        assert_eq!(world.temps(Some(45.0), None).run(3), Some(Command::Duty(30)));

        let mut world = World::new(FanSettings { zero_rpm: true, ..low })?;
        assert_eq!(world.temps(Some(45.0), None).run(3), Some(Command::Duty(0)));
        world.temps(Some(56.0), None);
        assert_eq!((world.tick(), world.tick(), world.tick()), (Some(Command::Duty(60)), Some(Command::Duty(60)), Some(Command::Duty(40))), "a push, then the curve");
        Ok(())
    }

    #[test]
    fn calibration_results_set_the_floor_and_the_push() -> HwResult<()> {
        let mut world = World::new(FanSettings { zero_rpm: true, ..direct() })?;
        world.engine.calibrations.insert(FAN.into(), Calibration { connected: true, max_rpm: 1500, min_spin_duty: 35, start_duty: 45 });
        assert_eq!(world.temps(Some(45.0), None).run(3), Some(Command::Duty(0)), "30 % would stall it");
        assert_eq!(world.temps(Some(50.0), None).tick(), Some(Command::Duty(55)), "start + 10");
        Ok(())
    }

    #[test]
    fn a_stuck_fan_gets_pushes_and_is_reported() -> HwResult<()> {
        let mut world = World::new(direct())?;
        world.temps(Some(45.0), None).run(3);
        for fan in &mut world.readings.fans {
            fan.rpm = Some(0);
        }
        let duties: Vec<_> = (0..12).map(|_| world.tick()).collect();
        assert!(duties.contains(&Some(Command::Duty(60))) && duties.contains(&Some(Command::Duty(30))), "{duties:?}");
        assert!(world.warns("hardware.fanStalled"));
        world.readings.fans.iter_mut().for_each(|fan| fan.rpm = Some(700));
        world.tick();
        assert!(!world.warns("hardware.fanStalled"));
        Ok(())
    }

    #[test]
    fn identify_lasts_five_seconds_also_for_a_bios_fan() -> HwResult<()> {
        let mut world = World::builtin(BIOS)?;
        world.tick();
        world.engine.identify(FAN)?;
        let seen: Vec<_> = (0..6).map(|_| world.tick()).collect();
        assert_eq!(seen[..5], [Some(Command::Duty(80)); 5]);
        assert_eq!(seen.last(), Some(&Some(Command::Bios)));
        assert!(matches!(world.engine.identify("nct6798d/9"), Err(HwError::UnknownFan(_))));
        assert!(matches!(world.engine.identify("gpu/0"), Err(HwError::UnknownFan(_))), "a graphics card's fan is not ours");
        Ok(())
    }

    #[test]
    fn boost_is_every_fan_and_ends_by_itself() -> HwResult<()> {
        let mut world = World::builtin(BIOS)?;
        world.tick();
        world.engine.boost(3);
        assert_eq!(world.engine.tick(&world.readings, 1.0).get(OTHER), Some(&Command::Duty(100)));
        assert_eq!(world.engine.status().boost_secs_left, 2);
        world.run(2);
        assert_eq!(world.tick(), Some(Command::Bios));
        world.engine.boost(u32::MAX);
        assert_eq!(world.engine.status().boost_secs_left, MAX_BOOST_SECS);
        world.engine.boost(0);
        assert_eq!(world.tick(), Some(Command::Bios));
        Ok(())
    }

    #[test]
    fn pausing_gives_everything_back_until_a_profile_is_chosen() -> HwResult<()> {
        let mut world = World::builtin(GAMING)?;
        world.run(3);
        world.engine.set_override(FAN, Some(60))?;
        world.engine.boost(60);
        world.engine.pause(true);
        assert_eq!(world.tick(), Some(Command::Bios));
        assert!(world.engine.status().paused);
        world.engine.pause(false);
        assert!(matches!(world.tick(), Some(Command::Duty(_))));
        world.engine.pause(true);
        world.engine.set_profile(builtin(MAX).ok_or(HwError::UnknownProfile(MAX.into()))?);
        assert_eq!(world.run(2), Some(Command::Duty(100)));
        assert!(!world.engine.status().paused);
        Ok(())
    }

    #[test]
    fn a_duty_set_by_hand_wins_until_it_is_cleared_but_not_over_the_critical_temperature() -> HwResult<()> {
        let mut world = World::new(direct())?;
        world.temps(Some(50.0), None).tick();
        world.engine.set_override(FAN, Some(65))?;
        assert_eq!(world.run(2), Some(Command::Duty(65)));
        assert_eq!(world.temps(Some(95.0), None).tick(), Some(Command::Duty(100)));
        world.temps(Some(50.0), None).run(2);
        world.engine.set_override(FAN, None)?;
        assert_eq!(world.run(2), Some(Command::Duty(40)));
        assert!(matches!(world.engine.set_override(FAN, Some(101)), Err(HwError::BadRequest(_))));
        Ok(())
    }

    #[test]
    fn calibration_takes_one_fan_and_keeps_the_rest_cooling() -> HwResult<()> {
        let mut world = World::builtin(MAX)?;
        world.run(3);
        world.engine.calibrate(vec![FAN.into(), FAN.into()])?;
        assert!(matches!(world.engine.calibrate(vec![OTHER.into()]), Err(HwError::Busy)));
        assert!(matches!(world.engine.identify(OTHER), Err(HwError::Busy)));
        let mut slowest = 100;
        for _ in 0..200 {
            let commands = world.engine.tick(&world.readings, 1.0);
            assert_eq!(commands.get(OTHER), Some(&Command::Duty(100)));
            if let Some(Command::Duty(duty)) = commands.get(FAN) {
                slowest = slowest.min(*duty);
                world.readings.fans.iter_mut().filter(|f| f.id == FAN).for_each(|f| f.rpm = Some(if *duty < 20 { 0 } else { u32::from(*duty) * 10 }));
            }
            if world.engine.status().calibration.is_none() {
                break;
            }
        }
        assert!(slowest < 20, "{slowest}");
        assert!(world.engine.take_calibration_change() && !world.engine.take_calibration_change());
        assert_eq!(
            world.engine.calibrations().get(FAN),
            Some(&Calibration { connected: true, max_rpm: 1000, min_spin_duty: 20, start_duty: 20 })
        );
        Ok(())
    }

    #[test]
    fn calibration_never_lets_it_get_hot() -> HwResult<()> {
        let mut world = World::new(direct())?;
        world.temps(Some(75.0), None).tick();
        assert!(matches!(world.engine.calibrate(vec![FAN.into()]), Err(HwError::TooHot)));
        world.temps(Some(50.0), None).tick();
        world.engine.calibrate(vec![FAN.into()])?;
        world.run(10);
        assert_eq!(world.temps(Some(81.0), None).tick(), Some(Command::Duty(100)), "its own curve again");
        assert!(world.warns("hardware.calibrationTooHot") && world.engine.status().calibration.is_none());

        world.temps(None, None).run(5);
        assert!(matches!(world.engine.calibrate(vec![FAN.into()]), Err(HwError::TooHot)), "blind: not at all");
        Ok(())
    }

    #[test]
    fn calibration_can_be_cancelled_at_any_moment() -> HwResult<()> {
        let mut world = World::builtin(BIOS)?;
        world.tick();
        world.engine.calibrate(vec![FAN.into(), OTHER.into()])?;
        world.run(8);
        assert_eq!(world.control(), Control::Calibrating);
        world.engine.calibrate(Vec::new())?;
        assert_eq!(world.tick(), Some(Command::Bios));
        assert!(world.engine.calibrations().is_empty(), "half a result is none");
        Ok(())
    }

    #[test]
    fn a_new_config_changes_the_speed_by_ramp() -> HwResult<()> {
        let mut world = World::new(FanSettings { ramp_up: 5, ..direct() })?;
        assert_eq!(world.temps(Some(50.0), None).run(3), Some(Command::Duty(40)));
        let faster = FanSettings { mode: FanMode::Fixed { duty: 90 }, ramp_up: 5, ..direct() };
        let profile = Profile { id: "test".into(), fans: BTreeMap::from([(FAN.to_owned(), faster)]), others: FanSettings::default() };
        world.engine.configure(&Config { active_profile: "test".into(), profiles: vec![profile], ..Config::default() })?;
        assert_eq!(world.tick(), Some(Command::Duty(45)));
        assert!(world.engine.configure(&Config { active_profile: "gone".into(), ..Config::default() }).is_err());
        assert_eq!(world.tick(), Some(Command::Duty(50)), "a refused config changes nothing");
        Ok(())
    }

    #[test]
    fn a_gpu_only_source_works_without_any_driver() -> HwResult<()> {
        let mut world = World::new(FanSettings { sensors: vec![GPU.into()], ..direct() })?;
        assert_eq!(world.temps(None, Some(60.0)).run(2), Some(Command::Duty(60)));
        Ok(())
    }
}
