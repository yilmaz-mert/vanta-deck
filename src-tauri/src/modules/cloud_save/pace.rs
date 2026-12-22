//! When an owed backup that failed is tried again while the app stays open:
//! soon at first, then ever less often. Pure; in memory only, because a new
//! start of the app tries everything that is owed anyway.

use std::collections::HashMap;

/// Seconds until the next try after the first, second… failure in a row; the
/// last one repeats.
const WAITS: [i64; 6] = [10 * 60, 20 * 60, 40 * 60, 60 * 60, 3 * 60 * 60, 12 * 60 * 60];
/// The first ones are all a missing connection gets: it may be back any time,
/// while a full Drive costs packing the saves again at every try.
const OFFLINE_WAITS: usize = 4;

#[derive(Debug, Default)]
pub struct Pace(HashMap<String, Failed>);

#[derive(Debug)]
struct Failed {
    /// Which of [`WAITS`] comes after another failure.
    next_wait: usize,
    next_at: i64,
}

impl Pace {
    /// Whether the game may be tried (again) now.
    pub fn is_due(&self, game_id: &str, now: i64) -> bool {
        self.0.get(game_id).is_none_or(|f| f.next_at <= now)
    }

    /// `offline`: there was no connection.
    pub fn failed(&mut self, game_id: &str, now: i64, offline: bool) {
        let waits = if offline { &WAITS[..OFFLINE_WAITS] } else { &WAITS[..] };
        let step = self.0.get(game_id).map_or(0, |f| f.next_wait).min(waits.len() - 1);
        self.0.insert(game_id.to_owned(), Failed { next_wait: step + 1, next_at: now + waits[step] });
    }

    /// It went through, or the game closed again: the waits start over.
    pub fn start_over(&mut self, game_id: &str) {
        self.0.remove(game_id);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_backup_that_keeps_failing_is_tried_ever_less_often_but_never_given_up() {
        let mut pace = Pace::default();
        assert!(pace.is_due("g", 0), "nothing failed yet");
        let mut now = 0;
        for minutes in [10, 20, 40, 60, 60] {
            pace.failed("g", now, true);
            assert!(!pace.is_due("g", now + minutes * 60 - 1), "{minutes}");
            assert!(pace.is_due("other", now), "each game has its own waits");
            now += minutes * 60;
            assert!(pace.is_due("g", now), "{minutes}");
        }
        pace.failed("g", now, true);
        pace.start_over("g");
        assert!(pace.is_due("g", now));
        pace.failed("g", now, true);
        assert!(pace.is_due("g", now + 10 * 60), "back to the first wait");
    }

    /// A full Drive: every try packs the saves again, only to be refused.
    #[test]
    fn what_a_new_connection_would_not_settle_waits_longer_than_an_hour() {
        let mut pace = Pace::default();
        let mut now = 0;
        for (minutes, offline) in [(10, false), (20, false), (40, false), (60, false), (180, false), (720, false), (720, false), (60, true), (180, false)] {
            pace.failed("g", now, offline);
            assert!(!pace.is_due("g", now + minutes * 60 - 1), "{minutes}");
            now += minutes * 60;
            assert!(pace.is_due("g", now), "{minutes}");
        }
    }
}
