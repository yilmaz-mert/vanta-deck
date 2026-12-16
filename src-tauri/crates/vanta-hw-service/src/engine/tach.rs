//! What a fan's counter says, made fit to be believed.
//!
//! A counter without pulses does not always say "standstill": on a socket
//! that is switched off it picks up noise and shows anything, 0 one second
//! and thousands of turns the next. Both the engine (is it stuck?) and the
//! calibration (does it still turn?) would believe that, so every reading
//! goes through here first.
//!
//! # Rules
//! - 0 is believed at once, a speed of a turning fan too.
//! - Leaving standstill takes two readings in a row that agree, three while
//!   the fan gets no power; so does speeding up without power.
//! - What cannot be true (faster than the fan can turn) is no reading. The
//!   last value stays for a moment, then the speed is unknown. A fan that
//!   stands still and gets no power goes on standing still.

use std::collections::BTreeMap;

use crate::model::{FanId, Readings};

/// How long the last speed is shown without a new one.
const HOLD_SECS: f32 = 3.0;
const PROOF: u8 = 2;
const PROOF_WITHOUT_POWER: u8 = 3;
/// Two readings agree within this many turns a minute, or this share.
const SAME_RPM: u32 = 250;
const SAME_SHARE: u32 = 4;
/// Below this the fan is switched off (the chip's duty is read back rounded).
const OFF_PERCENT: f32 = 1.0;

#[derive(Debug, Default)]
pub struct Tachometer {
    counters: BTreeMap<FanId, Counter>,
}

#[derive(Debug, Default)]
struct Counter {
    shown: Option<u32>,
    /// Since the last believed reading.
    unsure_for: f32,
    /// The last readings above 0 that agreed with each other.
    seen: Option<u32>,
    agreed: u8,
}

impl Tachometer {
    /// Replaces every fan's speed by the believed one. `limit`: the fastest
    /// this fan can turn.
    pub fn settle(&mut self, readings: &mut Readings, dt: f32, limit: impl Fn(&str) -> u32) {
        for fan in &mut readings.fans {
            let off = fan.duty_percent.is_some_and(|duty| duty < OFF_PERCENT);
            let rpm = fan.rpm.filter(|rpm| *rpm <= limit(&fan.id));
            fan.rpm = self.counters.entry(fan.id.clone()).or_default().next(rpm, off, dt);
        }
    }
}

impl Counter {
    fn next(&mut self, rpm: Option<u32>, off: bool, dt: f32) -> Option<u32> {
        if rpm.is_some_and(|rpm| self.is_proven(rpm, off)) {
            (self.shown, self.unsure_for) = (rpm, 0.0);
            return self.shown;
        }
        if rpm.is_none() {
            (self.seen, self.agreed) = (None, 0);
        }
        self.unsure_for += dt;
        let rests = off && self.shown == Some(0);
        if self.unsure_for > HOLD_SECS && !rests {
            self.shown = None;
        }
        self.shown
    }

    fn is_proven(&mut self, rpm: u32, off: bool) -> bool {
        if rpm == 0 {
            (self.seen, self.agreed) = (None, 0);
            return true;
        }
        let agrees = self.seen.replace(rpm).is_some_and(|before| same(before, rpm));
        self.agreed = if agrees { self.agreed.saturating_add(1) } else { 1 };
        let proof = match self.shown {
            Some(last) if last > 0 && (!off || rpm <= last || same(last, rpm)) => 1,
            _ if off => PROOF_WITHOUT_POWER,
            _ => PROOF,
        };
        self.agreed >= proof
    }
}

fn same(a: u32, b: u32) -> bool {
    a.abs_diff(b) <= SAME_RPM.max(a.max(b) / SAME_SHARE)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::FanReading;

    /// What is shown for these readings, one a second.
    fn shown(duty: f32, rpms: &[Option<u32>]) -> Vec<Option<u32>> {
        let mut tach = Tachometer::default();
        feed(&mut tach, duty, rpms)
    }

    fn feed(tach: &mut Tachometer, duty: f32, rpms: &[Option<u32>]) -> Vec<Option<u32>> {
        let one = |rpm: &Option<u32>| {
            let fan = FanReading { id: "a/0".into(), rpm: *rpm, duty_percent: Some(duty), ..FanReading::default() };
            let mut readings = Readings { fans: vec![fan], ..Readings::default() };
            tach.settle(&mut readings, 1.0, |_| 2000);
            readings.fans.first().and_then(|fan| fan.rpm)
        };
        rpms.iter().map(one).collect()
    }

    #[test]
    fn noise_of_a_stopped_fan_is_not_a_speed() {
        let noise = [Some(0), None, Some(0), Some(15_000), Some(1_700), Some(0), Some(600), Some(1_900), None, None, None, None, Some(0)];
        assert_eq!(shown(0.0, &noise), [Some(0); 13], "stands still throughout, also while nothing readable comes");
    }

    #[test]
    fn a_fan_that_turns_without_power_is_seen() {
        let seen = shown(0.0, &[Some(0), Some(820), Some(840), Some(830), Some(850)]);
        assert_eq!(seen, [Some(0), Some(0), Some(0), Some(830), Some(850)], "some sockets cannot switch their fan off");
    }

    #[test]
    fn starting_is_seen_at_the_second_reading_and_stopping_at_once() {
        let seen = shown(40.0, &[Some(0), Some(400), Some(600), Some(900), Some(0), Some(900), Some(0)]);
        assert_eq!(seen, [Some(0), Some(0), Some(600), Some(900), Some(0), Some(0), Some(0)]);
    }

    #[test]
    fn a_missed_reading_keeps_the_speed_for_a_moment_only() {
        let seen = shown(40.0, &[Some(900), Some(900), None, Some(9_000), None, None, Some(910), Some(905)]);
        assert_eq!(seen, [None, Some(900), Some(900), Some(900), Some(900), None, None, Some(905)]);
    }

    #[test]
    fn a_fan_losing_its_power_slows_down_visibly_and_does_not_speed_up() {
        let mut tach = Tachometer::default();
        feed(&mut tach, 40.0, &[Some(1000), Some(1000)]);
        let seen = feed(&mut tach, 0.0, &[Some(700), Some(300), Some(1_900), Some(0), Some(1_500)]);
        assert_eq!(seen, [Some(700), Some(300), Some(300), Some(0), Some(0)]);
    }
}
