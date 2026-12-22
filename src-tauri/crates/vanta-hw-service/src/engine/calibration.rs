//! Finds out what is plugged into a socket: whether anything is, how fast it
//! gets, where it stops turning and where it starts again.
//!
//! One fan after the other, so the rest go on cooling. The engine asks for one
//! duty per tick and may drop the run at any moment: nothing has to be undone
//! but the duty itself.

use std::collections::{BTreeMap, VecDeque};

use serde::{Deserialize, Serialize};

use crate::model::FanId;

/// Long enough for a big fan to reach full speed.
const SPIN_UP_SECS: f32 = 6.0;
/// Per step, so that the counter shows the new speed.
const STEP_SECS: f32 = 2.5;
const STEP: u8 = 5;
/// Slowing down begins here: nothing stalls above.
const DOWN_FROM: u8 = 60;
/// A step that could not be read for this long in all ends the run: its fan may
/// be standing still.
const BLIND_SECS: f32 = 10.0;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Calibration {
    /// `false`: the socket is empty (or the fan has no speed signal).
    pub connected: bool,
    pub max_rpm: u32,
    /// The slowest duty it still turned at; 0 = it never stops.
    pub min_spin_duty: u8,
    /// What it took to start it from standstill.
    pub start_duty: u8,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Phase {
    SpinUp,
    SlowDown,
    StartUp,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Progress {
    pub fan: FanId,
    /// 1-based, of `total`.
    pub number: usize,
    pub total: usize,
    pub phase: Phase,
    /// 0-1 over the whole run.
    pub fraction: f32,
    /// Whose turn comes later, in this order.
    #[serde(default)]
    pub waiting: Vec<FanId>,
}

#[derive(Debug)]
pub struct Run {
    waiting: VecDeque<FanId>,
    total: usize,
    current: Option<Fan>,
    results: BTreeMap<FanId, Calibration>,
}

#[derive(Debug)]
struct Fan {
    id: FanId,
    phase: Phase,
    duty: u8,
    elapsed: f32,
    /// Seconds of this step in which the fan could not be read; good ones in
    /// between do not undo them.
    unread_for: f32,
    found: Calibration,
}

impl Fan {
    fn new(id: FanId) -> Self {
        Self { id, phase: Phase::SpinUp, duty: 100, elapsed: 0.0, unread_for: 0.0, found: Calibration::default() }
    }

    fn to(&mut self, phase: Phase, duty: u8) {
        (self.phase, self.duty, self.elapsed, self.unread_for) = (phase, duty, 0.0, 0.0);
    }

    /// `true` once everything about this fan is known.
    fn step(&mut self, rpm: u32, dt: f32) -> bool {
        self.elapsed += dt;
        let turns = rpm > 0;
        match self.phase {
            Phase::SpinUp => {
                self.found.max_rpm = self.found.max_rpm.max(rpm);
                if self.elapsed < SPIN_UP_SECS {
                    return false;
                }
                self.found.connected = self.found.max_rpm > 0;
                self.to(Phase::SlowDown, DOWN_FROM);
                !self.found.connected
            }
            Phase::SlowDown => {
                if self.elapsed < STEP_SECS {
                    return false;
                }
                if !turns {
                    self.found.min_spin_duty = self.duty + STEP;
                    self.to(Phase::StartUp, STEP);
                    return false;
                }
                // Turns even without power: some fans never stop.
                let never_stops = self.duty == 0;
                self.to(Phase::SlowDown, self.duty.saturating_sub(STEP));
                never_stops
            }
            Phase::StartUp => {
                if self.elapsed < STEP_SECS {
                    return false;
                }
                if turns || self.duty >= 100 {
                    self.found.start_duty = self.duty;
                    return true;
                }
                self.to(Phase::StartUp, self.duty + STEP);
                false
            }
        }
    }

    fn fraction(&self) -> f32 {
        let (duty, from) = (f32::from(self.duty), f32::from(DOWN_FROM));
        match self.phase {
            Phase::SpinUp => 0.1 * (self.elapsed / SPIN_UP_SECS).min(1.0),
            Phase::SlowDown => 0.1 + 0.6 * (1.0 - duty / from),
            Phase::StartUp => 0.7 + 0.3 * (duty / from).min(1.0),
        }
    }
}

impl Run {
    pub fn new(fans: Vec<FanId>) -> Self {
        let mut waiting: VecDeque<FanId> = fans.into();
        let total = waiting.len();
        let current = waiting.pop_front().map(Fan::new);
        Self { waiting, total, current, results: BTreeMap::new() }
    }

    /// The fan being looked at and the duty it needs now.
    pub fn duty(&self) -> Option<(&str, u8)> {
        self.current.as_ref().map(|fan| (fan.id.as_str(), fan.duty))
    }

    /// One tick; `rpm` is the current fan's. A finished fan is in `results`.
    pub fn step(&mut self, rpm: Option<u32>, dt: f32) {
        let Some(fan) = &mut self.current else { return };
        if fan.step(rpm.unwrap_or(0), dt) {
            self.results.insert(fan.id.clone(), fan.found);
            self.current = self.waiting.pop_front().map(Fan::new);
        }
    }

    /// A tick in which the fan could not be read. It says nothing about the
    /// fan: the second does not count, and the step it was in is measured again
    /// (the way up to full speed only goes on).
    pub fn skip(&mut self, dt: f32) {
        let Some(fan) = &mut self.current else { return };
        fan.unread_for += dt;
        if fan.phase != Phase::SpinUp {
            fan.elapsed = 0.0;
        }
    }

    pub fn is_blind(&self) -> bool {
        self.current.as_ref().is_some_and(|fan| fan.unread_for > BLIND_SECS)
    }

    pub fn is_done(&self) -> bool {
        self.current.is_none()
    }

    /// Of the fans that are done; also when the run is dropped half way.
    pub fn into_results(self) -> BTreeMap<FanId, Calibration> {
        self.results
    }

    #[expect(clippy::cast_precision_loss, reason = "a handful of fans")]
    pub fn progress(&self) -> Option<Progress> {
        let fan = self.current.as_ref()?;
        let done = self.results.len();
        Some(Progress {
            fan: fan.id.clone(),
            number: done + 1,
            total: self.total,
            phase: fan.phase,
            fraction: ((done as f32 + fan.fraction()) / self.total as f32).min(1.0),
            waiting: self.waiting.iter().cloned().collect(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A fan that stalls below `stall` and needs `start` from standstill.
    struct FakeFan {
        stall: u8,
        start: u8,
        turning: bool,
    }

    impl FakeFan {
        fn rpm(&mut self, duty: u8) -> u32 {
            self.turning = if self.turning { duty >= self.stall } else { duty >= self.start };
            if self.turning { u32::from(duty.max(10)) * 15 } else { 0 }
        }
    }

    fn calibrate(fan: &mut FakeFan) -> Option<Calibration> {
        let mut run = Run::new(vec!["a/0".into()]);
        let mut last = 0.0;
        for _ in 0..400 {
            let Some((_, duty)) = run.duty() else { break };
            let progress = run.progress().map_or(0.0, |p| p.fraction);
            assert!(progress >= last && progress <= 1.0, "never backwards: {last} → {progress}");
            last = progress;
            run.step(Some(fan.rpm(duty)), 1.0);
        }
        run.into_results().remove("a/0")
    }

    #[test]
    fn finds_top_speed_stall_and_start() {
        let found = calibrate(&mut FakeFan { stall: 22, start: 33, turning: true });
        assert_eq!(found, Some(Calibration { connected: true, max_rpm: 1500, min_spin_duty: 25, start_duty: 35 }));
    }

    #[test]
    fn a_fan_that_never_stops_needs_no_push() {
        let found = calibrate(&mut FakeFan { stall: 0, start: 0, turning: true });
        assert_eq!(found, Some(Calibration { connected: true, max_rpm: 1500, min_spin_duty: 0, start_duty: 0 }));
    }

    #[test]
    fn an_empty_socket_is_known_after_the_first_step() {
        let mut run = Run::new(vec!["a/0".into(), "a/1".into()]);
        assert_eq!(run.progress().map(|p| p.waiting), Some(vec!["a/1".to_owned()]));
        for _ in 0..6 {
            run.step(None, 1.0);
        }
        assert_eq!(run.duty(), Some(("a/1", 100)), "on to the next one");
        assert_eq!(run.progress().map(|p| (p.number, p.total)), Some((2, 2)));
        assert_eq!(run.into_results().get("a/0").map(|c| c.connected), Some(false));
    }

    #[test]
    fn nothing_to_calibrate_is_done_at_once() {
        let run = Run::new(Vec::new());
        assert!(run.is_done() && run.progress().is_none());
    }
}
