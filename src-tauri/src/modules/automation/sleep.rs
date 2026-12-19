//! The way from "put the PC to sleep" to a sleeping PC: never at once, and
//! never in the middle of something. Pure state: the service owns the clock
//! (it passes `now`, unix seconds), looks whether the app is busy
//! (`core::busy`) and runs the timer; this decides what happens.
//!
//! - While something is going on (a game, an install, a move…) the request
//!   *waits*; the countdown starts when that is over.
//! - The countdown gives the user [`COUNTDOWN_SECS`] to cancel. If something
//!   has begun meanwhile, it goes back to waiting instead of sleeping.
//! - A cancelled or replaced request can never be followed by a sleep.

use super::model::SleepOrigin;

/// How long the user has to cancel before the PC sleeps.
pub const COUNTDOWN_SECS: u32 = 60;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pending {
    /// Identifies this request; a timer acts only on its own.
    pub id: u64,
    /// Unix seconds at which the PC sleeps unless cancelled.
    pub deadline: i64,
    /// `""` when the installs asked.
    pub rule_name: String,
    pub origin: SleepOrigin,
}

/// What asking for sleep led to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Request {
    /// The countdown runs.
    Counting(Pending),
    /// Something must end first; the request with this id waits.
    Waiting(u64),
    /// One is on its way already: a second trigger changes nothing.
    Already,
}

/// What the timer of a request finds.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Tick {
    /// Not yet.
    Wait,
    /// What was in the way is over: the countdown starts now.
    Started(Pending),
    /// The countdown ran out, but something is going on again: it waits.
    Postponed,
    /// Due and not cancelled: sleep now. The request is used up.
    Fire,
    /// Cancelled or replaced: the timer stops.
    Gone,
}

#[derive(Debug, Default)]
enum State {
    #[default]
    Idle,
    Waiting {
        id: u64,
        rule_name: String,
        origin: SleepOrigin,
    },
    Counting(Pending),
}

#[derive(Debug, Default)]
pub struct Countdown {
    next_id: u64,
    state: State,
}

impl Countdown {
    /// A rule (or the installs, `origin`) asks for sleep; `busy`: something
    /// is going on right now.
    pub fn request(&mut self, now: i64, rule_name: &str, origin: SleepOrigin, busy: bool) -> Request {
        if !matches!(self.state, State::Idle) {
            return Request::Already;
        }
        self.next_id += 1;
        let (id, rule_name) = (self.next_id, rule_name.to_owned());
        if busy {
            self.state = State::Waiting { id, rule_name, origin };
            return Request::Waiting(id);
        }
        Request::Counting(self.count_down(id, now, rule_name, origin))
    }

    fn count_down(&mut self, id: u64, now: i64, rule_name: String, origin: SleepOrigin) -> Pending {
        let pending = Pending { id, deadline: now + i64::from(COUNTDOWN_SECS), rule_name, origin };
        self.state = State::Counting(pending.clone());
        pending
    }

    /// What the timer of request `id` does at `now`.
    pub fn tick(&mut self, id: u64, now: i64, busy: bool) -> Tick {
        match &self.state {
            State::Waiting { id: own, .. } if *own == id && busy => Tick::Wait,
            State::Waiting { id: own, rule_name, origin } if *own == id => {
                let (rule_name, origin) = (rule_name.clone(), *origin);
                Tick::Started(self.count_down(id, now, rule_name, origin))
            }
            State::Counting(p) if p.id == id && now < p.deadline => Tick::Wait,
            State::Counting(p) if p.id == id && busy => {
                self.state = State::Waiting { id, rule_name: p.rule_name.clone(), origin: p.origin };
                Tick::Postponed
            }
            State::Counting(p) if p.id == id => {
                self.state = State::Idle;
                Tick::Fire
            }
            _ => Tick::Gone,
        }
    }

    /// The user cancels, whether it waits or counts. `true` = there was one.
    pub fn cancel(&mut self) -> bool {
        !matches!(std::mem::take(&mut self.state), State::Idle)
    }

    /// The countdown on screen, if one runs (a waiting request shows none).
    pub fn current(&self) -> Option<&Pending> {
        match &self.state {
            State::Counting(pending) => Some(pending),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FREE: bool = false;
    const BUSY: bool = true;

    fn id_of(request: Request) -> u64 {
        match request {
            Request::Counting(p) => p.id,
            Request::Waiting(id) => id,
            Request::Already => 0,
        }
    }

    #[test]
    fn a_countdown_waits_sixty_seconds_then_fires_once() {
        let mut countdown = Countdown::default();
        let id = id_of(countdown.request(1_000, "Uyut", SleepOrigin::Rule, FREE));
        assert_eq!(countdown.current().map(|p| p.deadline), Some(1_060));
        assert_eq!(countdown.tick(id, 1_000, FREE), Tick::Wait, "never at once");
        assert_eq!(countdown.tick(id, 1_059, FREE), Tick::Wait);
        assert_eq!(countdown.tick(id, 1_060, FREE), Tick::Fire);
        assert_eq!(countdown.tick(id, 1_061, FREE), Tick::Gone, "fires only once");
        assert!(countdown.current().is_none());
    }

    /// The rule used to look at nothing but the downloads: the PC went to
    /// sleep in the middle of a game, or of a two-hour install.
    #[test]
    fn nothing_counts_down_while_the_app_is_busy() {
        let mut countdown = Countdown::default();
        let request = countdown.request(1_000, "Uyut", SleepOrigin::Rule, BUSY);
        assert!(matches!(request, Request::Waiting(_)));
        let id = id_of(request);
        assert!(countdown.current().is_none(), "nothing to show yet");
        for now in [1_001, 1_060, 9_000] {
            assert_eq!(countdown.tick(id, now, BUSY), Tick::Wait, "however long it takes");
        }
        // The install is done: a full countdown from here, not from the request.
        let expected = Pending { id, deadline: 9_065, rule_name: "Uyut".into(), origin: SleepOrigin::Rule };
        assert_eq!(countdown.tick(id, 9_005, FREE), Tick::Started(expected.clone()));
        assert_eq!(countdown.current(), Some(&expected));
        assert_eq!(countdown.tick(id, 9_064, FREE), Tick::Wait);
        assert_eq!(countdown.tick(id, 9_065, FREE), Tick::Fire);
    }

    #[test]
    fn what_began_during_the_countdown_is_not_slept_into() {
        let mut countdown = Countdown::default();
        let id = id_of(countdown.request(0, "r", SleepOrigin::Rule, FREE));
        assert_eq!(countdown.tick(id, 30, BUSY), Tick::Wait, "the dialog stays: it may be over in time");
        assert_eq!(countdown.tick(id, 60, BUSY), Tick::Postponed);
        assert!(countdown.current().is_none(), "the dialog closes");
        assert_eq!(countdown.tick(id, 61, BUSY), Tick::Wait);
        assert!(matches!(countdown.tick(id, 90, FREE), Tick::Started(p) if p.deadline == 150), "and gives the full time again");
    }

    #[test]
    fn the_installs_asking_is_told_apart_also_after_waiting() {
        let mut countdown = Countdown::default();
        let id = id_of(countdown.request(0, "", SleepOrigin::Installs, BUSY));
        assert!(matches!(countdown.tick(id, 10, FREE), Tick::Started(p) if p.origin == SleepOrigin::Installs && p.rule_name.is_empty()));
        assert_eq!(countdown.tick(id, 70, BUSY), Tick::Postponed);
        assert!(matches!(countdown.tick(id, 80, FREE), Tick::Started(p) if p.origin == SleepOrigin::Installs));
        assert_eq!(countdown.request(81, "Uyut", SleepOrigin::Rule, FREE), Request::Already, "a rule does not take it over");
    }

    #[test]
    fn a_cancelled_request_never_fires() {
        for busy in [FREE, BUSY] {
            let mut countdown = Countdown::default();
            let id = id_of(countdown.request(0, "r", SleepOrigin::Rule, busy));
            assert!(countdown.cancel());
            assert!(!countdown.cancel(), "nothing left to cancel");
            assert_eq!(countdown.tick(id, 10_000, FREE), Tick::Gone, "even long after the deadline");
        }
    }

    #[test]
    fn a_second_trigger_does_not_restart_or_double_the_countdown() {
        let mut countdown = Countdown::default();
        assert!(matches!(countdown.request(0, "r", SleepOrigin::Rule, FREE), Request::Counting(_)));
        assert_eq!(countdown.request(30, "r", SleepOrigin::Rule, FREE), Request::Already, "one at a time");
        assert_eq!(countdown.current().map(|p| p.deadline), Some(60), "the first deadline stands");

        let mut waiting = Countdown::default();
        assert!(matches!(waiting.request(0, "r", SleepOrigin::Rule, BUSY), Request::Waiting(_)));
        assert_eq!(waiting.request(5, "r", SleepOrigin::Rule, FREE), Request::Already, "also while it waits");
    }

    #[test]
    fn the_timer_of_a_cancelled_countdown_cannot_fire_a_newer_one() {
        let mut countdown = Countdown::default();
        let old = id_of(countdown.request(0, "r", SleepOrigin::Rule, FREE));
        countdown.cancel();
        let new = id_of(countdown.request(100, "r", SleepOrigin::Rule, FREE));
        assert_ne!(old, new);
        assert_eq!(countdown.tick(old, 10_000, FREE), Tick::Gone, "the old timer stops");
        assert_eq!(countdown.tick(new, 100, FREE), Tick::Wait, "the new countdown is untouched");
        assert_eq!(countdown.tick(new, 160, FREE), Tick::Fire);
    }
}
