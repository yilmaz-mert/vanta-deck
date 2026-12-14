//! The cancellable countdown in front of "put the PC to sleep". Pure state:
//! the service owns the clock (it passes `now`, unix seconds) and the timer
//! task; this decides whether a countdown may start, whether it was
//! cancelled, and when it is due — so a cancel or a replaced countdown can
//! never be followed by a sleep.

/// How long the user has to cancel before the PC sleeps.
pub const COUNTDOWN_SECS: u32 = 60;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pending {
    /// Identifies this countdown; a timer acts only on its own.
    pub id: u64,
    /// Unix seconds at which the PC sleeps unless cancelled.
    pub deadline: i64,
    pub rule_name: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Check {
    /// Not yet.
    Wait,
    /// Due and not cancelled: sleep now. The countdown is consumed.
    Fire,
    /// Cancelled or replaced: the timer stops.
    Gone,
}

#[derive(Debug, Default)]
pub struct Countdown {
    next_id: u64,
    pending: Option<Pending>,
}

impl Countdown {
    /// Starts a countdown of [`COUNTDOWN_SECS`]. `None` when one already runs
    /// (a second trigger never restarts or doubles it).
    pub fn begin(&mut self, now: i64, rule_name: &str) -> Option<Pending> {
        if self.pending.is_some() {
            return None;
        }
        self.next_id += 1;
        let pending = Pending { id: self.next_id, deadline: now + i64::from(COUNTDOWN_SECS), rule_name: rule_name.to_owned() };
        self.pending = Some(pending.clone());
        Some(pending)
    }

    /// The user (or a newly started game) cancels. `true` = one was running.
    pub fn cancel(&mut self) -> bool {
        self.pending.take().is_some()
    }

    /// What the timer of countdown `id` does at `now`.
    pub fn check(&mut self, id: u64, now: i64) -> Check {
        match &self.pending {
            Some(p) if p.id == id && now >= p.deadline => {
                self.pending = None;
                Check::Fire
            }
            Some(p) if p.id == id => Check::Wait,
            _ => Check::Gone,
        }
    }

    pub fn current(&self) -> Option<&Pending> {
        self.pending.as_ref()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_countdown_waits_sixty_seconds_then_fires_once() {
        let mut countdown = Countdown::default();
        let pending = countdown.begin(1_000, "Uyut");
        let id = pending.as_ref().map(|p| p.id);
        assert_eq!(pending.map(|p| p.deadline), Some(1_060));
        let Some(id) = id else { return };
        assert_eq!(countdown.check(id, 1_000), Check::Wait, "never at once");
        assert_eq!(countdown.check(id, 1_059), Check::Wait);
        assert_eq!(countdown.check(id, 1_060), Check::Fire);
        assert_eq!(countdown.check(id, 1_061), Check::Gone, "fires only once");
        assert!(countdown.current().is_none());
    }

    #[test]
    fn a_cancelled_countdown_never_fires() {
        let mut countdown = Countdown::default();
        let id = countdown.begin(0, "r").map(|p| p.id).unwrap_or(0);
        assert!(countdown.cancel());
        assert!(!countdown.cancel(), "nothing left to cancel");
        assert_eq!(countdown.check(id, 10_000), Check::Gone, "even long after the deadline");
    }

    #[test]
    fn a_second_trigger_does_not_restart_or_double_the_countdown() {
        let mut countdown = Countdown::default();
        let first = countdown.begin(0, "r");
        assert!(first.is_some());
        assert!(countdown.begin(30, "r").is_none(), "one at a time");
        assert_eq!(countdown.current().map(|p| p.deadline), Some(60), "the first deadline stands");
    }

    #[test]
    fn the_timer_of_a_cancelled_countdown_cannot_fire_a_newer_one() {
        let mut countdown = Countdown::default();
        let old = countdown.begin(0, "r").map(|p| p.id).unwrap_or(0);
        countdown.cancel();
        let new = countdown.begin(100, "r").map(|p| p.id).unwrap_or(0);
        assert_ne!(old, new);
        assert_eq!(countdown.check(old, 10_000), Check::Gone, "the old timer stops");
        assert_eq!(countdown.check(new, 100), Check::Wait, "the new countdown is untouched");
        assert_eq!(countdown.check(new, 160), Check::Fire);
    }
}
