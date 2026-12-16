//! The arithmetic between a temperature and a fan's duty. Pure functions over
//! one step of `dt` seconds.

use crate::config::CurvePoint;

/// Straight lines between the points; flat before the first and after the last.
pub fn interpolate(points: &[CurvePoint], temp: f32) -> f32 {
    let (Some(first), Some(last)) = (points.first(), points.last()) else {
        return 100.0;
    };
    if temp <= f32::from(first.temp) {
        return f32::from(first.duty);
    }
    for pair in points.windows(2) {
        let [a, b] = pair else { continue };
        let (from, to) = (f32::from(a.temp), f32::from(b.temp));
        if temp < to {
            let share = (temp - from) / (to - from);
            return f32::from(a.duty) + share * (f32::from(b.duty) - f32::from(a.duty));
        }
    }
    f32::from(last.duty)
}

/// Exponential moving average with a time constant, so it behaves the same
/// when a tick comes late.
pub fn smooth(before: Option<f32>, value: f32, dt: f32, time_constant: f32) -> f32 {
    match before {
        Some(before) if time_constant > 0.0 => before + (value - before) * (1.0 - (-dt / time_constant).exp()),
        _ => value,
    }
}

/// Backlash: a rise is followed at once, a fall only once it exceeds
/// `hysteresis`. A temperature swinging within it leaves the fan alone.
pub fn hold(held: Option<f32>, temp: f32, hysteresis: f32) -> f32 {
    held.unwrap_or(temp).clamp(temp, temp + hysteresis)
}

/// One step towards `wanted`, at most `up` / `down` percent per second.
pub fn ramp(current: f32, wanted: f32, up: f32, down: f32, dt: f32) -> f32 {
    if wanted > current { (current + up * dt).min(wanted) } else { (current - down * dt).max(wanted) }
}

/// No fan turns evenly between standstill and its slowest speed: below
/// `floor` there is only 0 or `floor`.
pub fn above_floor(duty: f32, wanted: f32, floor: f32) -> f32 {
    if duty >= floor {
        duty
    } else if wanted > 0.0 {
        floor
    } else {
        0.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(a: f32, b: f32) -> bool {
        (a - b).abs() < 0.01
    }

    fn points() -> Vec<CurvePoint> {
        [(40, 20), (60, 40), (80, 100)].into_iter().map(|(temp, duty)| CurvePoint { temp, duty }).collect()
    }

    #[test]
    fn a_curve_is_linear_between_its_points_and_flat_outside() {
        for (temp, duty) in [(-5.0, 20.0), (40.0, 20.0), (50.0, 30.0), (60.0, 40.0), (70.0, 70.0), (80.0, 100.0), (99.0, 100.0)] {
            assert!(close(interpolate(&points(), temp), duty), "{temp} °C");
        }
        assert!(close(interpolate(&[], 20.0), 100.0), "no curve at all is full speed, not silence");
    }

    #[test]
    fn smoothing_depends_on_time_not_on_the_number_of_ticks() {
        assert!(close(smooth(None, 70.0, 1.0, 5.0), 70.0), "starts at the first value");
        assert!(close(smooth(Some(40.0), 70.0, 1.0, 0.0), 70.0), "0 s: off");
        let one = smooth(Some(40.0), 80.0, 2.0, 4.0);
        let two = smooth(Some(smooth(Some(40.0), 80.0, 1.0, 4.0)), 80.0, 1.0, 4.0);
        assert!(close(one, two), "{one} {two}");
        assert!(close(smooth(Some(0.0), 100.0, 4.0, 4.0), 63.21), "63 % after one time constant");
    }

    #[test]
    fn hysteresis_follows_up_at_once_and_down_late() {
        let up = hold(Some(50.0), 60.0, 3.0);
        assert!(close(up, 60.0));
        assert!(close(hold(Some(up), 58.0, 3.0), 60.0), "within: nothing moves");
        assert!(close(hold(Some(up), 57.0, 3.0), 60.0));
        assert!(close(hold(Some(up), 50.0, 3.0), 53.0), "beyond: follows behind");
        assert!(close(hold(Some(60.0), 50.0, 0.0), 50.0), "off");
    }

    #[test]
    fn the_ramp_has_its_own_speed_in_each_direction_and_never_overshoots() {
        assert!(close(ramp(40.0, 100.0, 10.0, 2.0, 1.0), 50.0));
        assert!(close(ramp(40.0, 0.0, 10.0, 2.0, 1.0), 38.0));
        assert!(close(ramp(40.0, 45.0, 10.0, 2.0, 1.0), 45.0));
        assert!(close(ramp(40.0, 39.0, 10.0, 2.0, 1.0), 39.0));
        assert!(close(ramp(40.0, 100.0, 10.0, 2.0, 2.5), 65.0), "a late tick catches up");
    }

    #[test]
    fn there_is_nothing_between_standstill_and_the_floor() {
        assert!(close(above_floor(8.0, 50.0, 20.0), 20.0), "starting");
        assert!(close(above_floor(18.0, 0.0, 20.0), 0.0), "stopping");
        assert!(close(above_floor(35.0, 0.0, 20.0), 35.0), "on its way down");
    }
}
