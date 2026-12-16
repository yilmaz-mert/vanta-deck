//! The ready-made profiles. Each treats every controllable fan alike; the user
//! can then set single fans differently.

use std::collections::BTreeMap;

use crate::config::{CurvePoint, FanMode, FanSettings, Profile};

pub const BIOS: &str = "bios";
pub const SILENT: &str = "silent";
pub const BALANCED: &str = "balanced";
pub const GAMING: &str = "gaming";
pub const MAX: &str = "max";

pub const BUILTIN: [&str; 5] = [BIOS, SILENT, BALANCED, GAMING, MAX];

pub fn builtin(id: &str) -> Option<Profile> {
    let usual = FanSettings::default();
    let others = match id {
        BIOS => usual,
        SILENT => FanSettings {
            mode: curve([(40, 25), (60, 35), (75, 55), (85, 80), (90, 100)]),
            hysteresis_c: 4,
            smoothing_secs: 6,
            ramp_up: 4,
            ramp_down: 2,
            ..usual
        },
        BALANCED => FanSettings { mode: curve([(35, 30), (55, 45), (70, 65), (80, 85), (88, 100)]), ..usual },
        GAMING => FanSettings {
            mode: curve([(30, 40), (50, 55), (65, 75), (75, 90), (82, 100)]),
            smoothing_secs: 2,
            ramp_up: 12,
            ramp_down: 5,
            ..usual
        },
        MAX => FanSettings { mode: FanMode::Fixed { duty: 100 }, ramp_up: 100, ..usual },
        _ => return None,
    };
    Some(Profile { id: id.to_owned(), fans: BTreeMap::new(), others })
}

fn curve<const N: usize>(points: [(u8, u8); N]) -> FanMode {
    FanMode::Curve { points: points.into_iter().map(|(temp, duty)| CurvePoint { temp, duty }).collect() }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::{CPU, Combine, GPU};

    #[test]
    fn every_ready_made_profile_is_valid_and_follows_the_hotter_of_cpu_and_gpu() {
        for id in BUILTIN {
            let Some(profile) = builtin(id) else {
                assert!(builtin(id).is_some(), "{id}");
                continue;
            };
            assert!(profile.others.validate().is_ok(), "{id}");
            assert_eq!((profile.others.sensors.as_slice(), profile.others.combine), ([CPU.to_owned(), GPU.to_owned()].as_slice(), Combine::Max));
        }
        assert!(builtin("turbo").is_none());
    }

    #[test]
    fn they_get_louder_in_their_order() {
        let duty_at = |id: &str, temp: f32| match builtin(id).map(|p| p.others.mode) {
            Some(FanMode::Curve { points }) => crate::engine::curve::interpolate(&points, temp),
            Some(FanMode::Fixed { duty }) => f32::from(duty),
            _ => 0.0,
        };
        for temp in [30.0, 50.0, 70.0, 80.0] {
            let duties: Vec<f32> = [SILENT, BALANCED, GAMING, MAX].map(|id| duty_at(id, temp)).to_vec();
            assert!(duties.is_sorted(), "{temp} °C: {duties:?}");
        }
        for id in [SILENT, BALANCED, GAMING, MAX] {
            assert!((duty_at(id, 90.0) - 100.0).abs() < f32::EPSILON, "{id} is at full speed at 90 °C");
        }
    }
}
