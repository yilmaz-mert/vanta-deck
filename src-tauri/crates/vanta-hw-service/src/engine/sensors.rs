//! Remembers every temperature a fan follows, to tell a sensor this computer
//! does not have from one that stopped answering.

use std::collections::BTreeMap;

use crate::config::{CPU, Combine, GPU};
use crate::model::Readings;

/// One missed reading is no failure.
const GRACE_SECS: f32 = 3.0;
/// What a working sensor in a running computer can say.
const PLAUSIBLE: std::ops::RangeInclusive<f32> = -20.0..=125.0;

#[derive(Debug, Clone, Copy)]
struct Seen {
    value: f32,
    age: f32,
}

#[derive(Debug, Default)]
pub struct Sensors {
    seen: BTreeMap<String, Seen>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Mixed {
    Temp(f32),
    /// At least one stopped answering, or there is none at all. Carries what
    /// the others say.
    Lost(Option<f32>),
}

impl Sensors {
    pub fn update(&mut self, readings: &Readings, dt: f32) {
        for seen in self.seen.values_mut() {
            seen.age += dt;
        }
        let board = readings.board.temps.iter().map(|temp| (temp.id.as_str(), Some(temp.temp_c)));
        for (id, value) in [(CPU, readings.cpu.temp_c), (GPU, readings.gpu_temp())].into_iter().chain(board) {
            if let Some(value) = value.filter(|v| PLAUSIBLE.contains(v)) {
                self.seen.insert(id.to_owned(), Seen { value, age: 0.0 });
            }
        }
    }

    /// The processor and graphics card, as long as they answer.
    pub fn hottest(&self) -> Option<f32> {
        [CPU, GPU].iter().filter_map(|id| self.seen.get(*id)).filter(|seen| seen.age <= GRACE_SECS).map(|seen| seen.value).reduce(f32::max)
    }

    /// A source never seen is one this computer lacks (no NVIDIA card) and is
    /// left out. Not the processor: there always is one, and a curve must not
    /// quietly follow only the graphics card because its driver module failed.
    pub fn mix(&self, sources: &[String], combine: Combine) -> Mixed {
        let no_processor = sources.iter().any(|id| id == CPU) && !self.seen.contains_key(CPU);
        let known: Vec<&Seen> = sources.iter().filter_map(|id| self.seen.get(id)).collect();
        let fresh: Vec<f32> = known.iter().filter(|seen| seen.age <= GRACE_SECS).map(|seen| seen.value).collect();
        let mixed = match combine {
            Combine::Max => fresh.iter().copied().reduce(f32::max),
            #[expect(clippy::cast_precision_loss, reason = "at most 8 sensors")]
            Combine::Avg => (!fresh.is_empty()).then(|| fresh.iter().sum::<f32>() / fresh.len() as f32),
        };
        match mixed {
            Some(temp) if fresh.len() == known.len() && !no_processor => Mixed::Temp(temp),
            other => Mixed::Lost(other),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{BoardReading, CpuReading, GpuReading, TempReading};

    fn readings(cpu: Option<f32>, gpu: Option<f32>) -> Readings {
        Readings {
            cpu: CpuReading { temp_c: cpu, ..CpuReading::default() },
            gpus: gpu.map(|t| GpuReading { temp_c: Some(t), ..GpuReading::default() }).into_iter().collect(),
            board: BoardReading {
                temps: vec![TempReading { id: "nct6798d/systin".into(), label: "SYSTIN".into(), temp_c: 35.0 }],
                ..BoardReading::default()
            },
            ..Readings::default()
        }
    }

    fn both() -> Vec<String> {
        vec![CPU.into(), GPU.into()]
    }

    #[test]
    fn max_and_average_over_what_is_named() {
        let mut sensors = Sensors::default();
        sensors.update(&readings(Some(60.0), Some(80.0)), 1.0);
        assert_eq!(sensors.mix(&both(), Combine::Max), Mixed::Temp(80.0));
        assert_eq!(sensors.mix(&both(), Combine::Avg), Mixed::Temp(70.0));
        assert_eq!(sensors.mix(&["nct6798d/systin".into()], Combine::Max), Mixed::Temp(35.0));
        assert_eq!(sensors.hottest(), Some(80.0));
    }

    #[test]
    fn a_card_that_was_never_there_is_not_missing() {
        let mut sensors = Sensors::default();
        sensors.update(&readings(Some(60.0), None), 1.0);
        assert_eq!(sensors.mix(&both(), Combine::Max), Mixed::Temp(60.0));
        assert_eq!(sensors.mix(&[GPU.into()], Combine::Max), Mixed::Lost(None), "but a fan that follows nothing is");
    }

    #[test]
    fn a_processor_that_never_answered_is_lost_not_absent() {
        let mut sensors = Sensors::default();
        sensors.update(&readings(None, Some(60.0)), 1.0);
        assert_eq!(sensors.mix(&both(), Combine::Max), Mixed::Lost(Some(60.0)));
        assert_eq!(sensors.mix(&[GPU.into()], Combine::Max), Mixed::Temp(60.0), "a fan that does not ask for it is fine");
    }

    #[test]
    fn a_sensor_that_stops_is_lost_after_a_moment() {
        let mut sensors = Sensors::default();
        sensors.update(&readings(Some(60.0), Some(80.0)), 1.0);
        for _ in 0..3 {
            sensors.update(&readings(Some(61.0), None), 1.0);
        }
        assert_eq!(sensors.mix(&both(), Combine::Max), Mixed::Temp(80.0), "still the last value");
        sensors.update(&readings(Some(61.0), None), 1.0);
        assert_eq!(sensors.mix(&both(), Combine::Max), Mixed::Lost(Some(61.0)));
        sensors.update(&readings(Some(61.0), Some(70.0)), 1.0);
        assert_eq!(sensors.mix(&both(), Combine::Max), Mixed::Temp(70.0), "back again");
    }

    #[test]
    fn nonsense_is_no_reading() {
        let mut sensors = Sensors::default();
        for bad in [f32::NAN, f32::INFINITY, 255.0, -128.0] {
            sensors.update(&readings(Some(bad), None), 1.0);
        }
        assert_eq!(sensors.mix(&[CPU.into()], Combine::Max), Mixed::Lost(None));
    }
}
