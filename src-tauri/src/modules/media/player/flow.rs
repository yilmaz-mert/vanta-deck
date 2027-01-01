//! Can a film that is still arriving be watched without a break? Pure.
//!
//! What is missing comes in order from where one is, at the speed of the
//! download; the film is eaten at its own rate. The wait is as long as the
//! place where the film would get ahead of the download the most.

use serde::Serialize;

use crate::core::playable::Arrival;

/// No film is equally dense everywhere.
const DENSER: f64 = 1.15;
/// A chase right after the start eats much more than the film as a whole. Later
/// what has come ahead by then makes up for it.
const DENSER_FIRST: f64 = 1.5;
const FIRST: f64 = 15.0 * 60.0;
/// So much is on its way at once: a piece counts only when all of it is there.
const AT_ONCE: u64 = 32 * 1024 * 1024;
/// The index of many films is in the last part, and nothing plays without it.
pub const TAIL: u64 = 4 * 1024 * 1024;
/// The player waits that long by itself, before anybody minds.
const SOON: f64 = 10.0;
/// Then one may as well wait for all of it.
const NEVER: f64 = 4.0 * 3600.0;

/// Mirrored by `Flow` in `src/lib/tauri.ts`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum Flow {
    /// It can be watched to its end without a break.
    Now,
    /// After so many seconds, at this speed.
    In { seconds: u64 },
    TooSlow,
    /// Nobody knows how long it is, or nothing comes right now.
    Unknown,
}

/// Where in the file `position` is, as far as anybody can tell from outside.
#[expect(clippy::cast_precision_loss, clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "a file is smaller than 2^53 bytes")]
pub fn byte(bytes: u64, position: f64, duration: Option<f64>) -> u64 {
    duration.filter(|duration| *duration > 0.0).map_or(0, |duration| ((position / duration).clamp(0.0, 1.0) * bytes as f64) as u64)
}

/// How long somebody watches `ahead` bytes of a film with so many a second, at least.
fn lasts(ahead: f64, average: f64) -> f64 {
    let first = average * DENSER_FIRST;
    if ahead <= first * FIRST { ahead / first } else { FIRST + (ahead - first * FIRST) / (average * DENSER) }
}

/// From the byte `from` on; `duration` in seconds.
#[expect(clippy::cast_precision_loss, clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "a file is smaller than 2^53 bytes, and the seconds are between 0 and NEVER")]
pub fn of(arrival: &Arrival, from: u64, duration: Option<f64>) -> Flow {
    let bytes = arrival.bytes;
    if arrival.is_whole() {
        return Flow::Now;
    }
    let Some(duration) = duration.filter(|duration| *duration > 0.0) else { return Flow::Unknown };
    let holes = arrival.holes(from..bytes);
    let index = arrival.missing(bytes.saturating_sub(TAIL)..bytes);
    if holes.is_empty() && index == 0 {
        return Flow::Now;
    }
    let speed = arrival.speed as f64;
    if speed <= 0.0 {
        return Flow::Unknown;
    }
    let average = bytes as f64 / duration;
    let all: u64 = holes.iter().map(|hole| hole.end - hole.start).sum();
    let mut come = 0;
    let mut wait: f64 = index as f64 / speed;
    for hole in &holes {
        for (at, missing) in [(hole.start, come), (hole.end, come + hole.end - hole.start)] {
            let beside = (all - missing).min(AT_ONCE);
            let there = (index + missing + beside).min(index.max(all)) as f64 / speed;
            wait = wait.max(there - lasts((at - from) as f64, average));
        }
        come += hole.end - hole.start;
    }
    if wait <= SOON {
        Flow::Now
    } else if wait > NEVER {
        Flow::TooSlow
    } else {
        Flow::In { seconds: wait.ceil() as u64 }
    }
}

#[cfg(test)]
#[expect(clippy::single_range_in_vec_init, reason = "the one part that is there")]
mod tests {
    use std::ops::Range;
    use std::path::PathBuf;

    use super::*;
    use crate::core::playable::Fetch;

    const MB: u64 = 1_000_000;
    /// Two hours at 10 Mbit/s.
    const HOURS: f64 = 7200.0;
    const FILM: u64 = 9_000 * MB;

    fn film(whole: Vec<Range<u64>>, speed: u64) -> Arrival {
        Arrival { path: PathBuf::new(), bytes: FILM, whole, speed, limit: None, fetch: Fetch::Arriving { peers: 5 } }
    }

    fn wait(whole: Vec<Range<u64>>, speed: u64, position: f64) -> Flow {
        of(&film(whole, speed), byte(FILM, position, Some(HOURS)), Some(HOURS))
    }

    fn seconds(flow: Flow) -> u64 {
        if let Flow::In { seconds } = flow { seconds } else { 0 }
    }

    #[test]
    fn a_download_faster_than_the_film_is_watched_at_once() {
        let begun = || vec![0..20 * MB, FILM - 5 * MB..FILM];
        assert_eq!(wait(begun(), 12 * MB, 0.0), Flow::Now);
        assert_eq!(wait(begun(), 0, 0.0), Flow::Unknown, "nothing comes");
        assert_eq!(of(&film(begun(), 12 * MB), 0, None), Flow::Unknown);
        assert_eq!(wait(vec![0..FILM], 0, 0.0), Flow::Now);
    }

    #[test]
    fn a_slower_one_waits_for_what_it_falls_behind() {
        // 1 MB/s: it comes in 8975 s. The film eats 1.9 in the first quarter of an hour and 1.44 after it: over in 5990.
        let slow = seconds(wait(vec![0..20 * MB, FILM - 5 * MB..FILM], MB, 0.0));
        assert!((2900..3050).contains(&slow), "{slow}");
        // Half of it is there: 4475 s for the rest, and 5990 to get to the end.
        assert_eq!(wait(vec![0..4_500 * MB, FILM - 5 * MB..FILM], MB, 0.0), Flow::Now);
        assert_eq!(wait(vec![0..20 * MB], MB / 4, 0.0), Flow::TooSlow);
    }

    #[test]
    fn somewhere_else_in_the_film_only_what_is_ahead_counts() {
        let parts = || vec![0..20 * MB, 4_500 * MB..FILM];
        assert_eq!(wait(parts(), MB, HOURS / 2.0), Flow::Now, "everything from here on is there");
        assert!(seconds(wait(parts(), MB, 0.0)) > 1000);
        assert_eq!(wait(parts(), 0, HOURS * 0.75), Flow::Now, "also when nothing comes any more");
        // One hole far ahead: it is filled long before one gets there.
        assert_eq!(wait(vec![0..5_000 * MB, 5_100 * MB..FILM], MB, 0.0), Flow::Now);
        // The same hole right in front.
        assert!(seconds(wait(vec![0..5_000 * MB, 5_100 * MB..FILM], MB, 3999.0)) > 25);
    }

    #[test]
    fn without_its_index_no_film_begins() {
        assert!(seconds(wait(vec![0..FILM - 4 * MB], MB / 8, 0.0)) > 20, "all but the last part");
    }
}
