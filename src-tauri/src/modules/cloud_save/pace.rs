//! When an owed backup that failed is tried again while the app stays open:
//! soon at first, then ever less often. Pure; in memory only, because a new
//! start of the app tries everything that is owed anyway.

use std::collections::HashMap;

/// Seconds until the next try after the first, second… failure in a row; the
/// last one repeats.
const WAITS: [i64; 4] = [10 * 60, 20 * 60, 40 * 60, 60 * 60];

#[derive(Debug, Default)]
pub struct Pace(HashMap<String, Failed>);

#[derive(Debug)]
struct Failed {
    in_a_row: usize,
    next_at: i64,
}

impl Pace {
    /// Whether the game may be tried (again) now.
    pub fn is_due(&self, game_id: &str, now: i64) -> bool {
        self.0.get(game_id).is_none_or(|f| f.next_at <= now)
    }

    pub fn failed(&mut self, game_id: &str, now: i64) {
        let in_a_row = self.0.get(game_id).map_or(0, |f| f.in_a_row);
        let wait = WAITS.get(in_a_row).or(WAITS.last()).copied().unwrap_or_default();
        self.0.insert(game_id.to_owned(), Failed { in_a_row: in_a_row + 1, next_at: now + wait });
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
            pace.failed("g", now);
            assert!(!pace.is_due("g", now + minutes * 60 - 1), "{minutes}");
            assert!(pace.is_due("other", now), "each game has its own waits");
            now += minutes * 60;
            assert!(pace.is_due("g", now), "{minutes}");
        }
        pace.failed("g", now);
        pace.start_over("g");
        assert!(pace.is_due("g", now));
        pace.failed("g", now);
        assert!(pace.is_due("g", now + 10 * 60), "back to the first wait");
    }
}
