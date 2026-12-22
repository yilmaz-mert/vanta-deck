//! Downloads that run and get nothing. Pure: the service feeds it what every
//! running download received, with the clock; this says which of them wait,
//! for what, and which no longer hold up the PC's sleep.
//!
//! - After [`SHOWN_AFTER`] without a byte a download *waits*, and its card
//!   says what is seen ([`Clock::waiting`]): nobody connected, or nobody among
//!   those connected who has all of it. It never says that nobody shares it:
//!   the engine only knows whom it is connected to.
//! - After [`LET_GO_AFTER`] it no longer holds up the sleep
//!   ([`Clock::holds_sleep`]), but only when the internet was there all that
//!   time: without it every download stands still, and so does the sleep.
//!   Another download that gets data proves it; when none does, the service
//!   asks Windows ([`Clock::must_ask`], [`Clock::answer`]).
//! - Only time that was watched counts. After a pause in the looks longer
//!   than [`GAP`] the PC slept, and every download starts anew.

use std::collections::HashMap;
use std::time::{Duration, Instant};

use super::model::Waiting;

/// A download waits after this long without a byte.
const SHOWN_AFTER: Duration = Duration::from_secs(5 * 60);
/// And no longer holds up the sleep after this long.
const LET_GO_AFTER: Duration = Duration::from_secs(30 * 60);
/// Whether the internet is there is asked this often, while it matters.
const ASK_EVERY: Duration = Duration::from_secs(5 * 60);
/// An answer counts a little longer than until the next one is due.
const ANSWER_COUNTS: Duration = Duration::from_secs(6 * 60);
/// The service looks every second; with this much between two looks it could not.
const GAP: Duration = Duration::from_secs(60);
/// Another reason is shown once it held this long: connections come and go.
const REASON_HOLDS: Duration = Duration::from_secs(10);

/// A running, unfinished download as the engine sees it now.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Flow {
    pub id: usize,
    /// Bytes received since it went live.
    pub fetched: u64,
    /// Connected right now.
    pub connected: u32,
    /// Of those, the ones that have everything.
    pub complete: u32,
}

impl Flow {
    fn reason(&self) -> Waiting {
        match (self.connected, self.complete) {
            (0, _) => Waiting::Nobody,
            (_, 0) => Waiting::Incomplete,
            _ => Waiting::NoData,
        }
    }
}

/// What a look found, for the log.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Change {
    Stalled { id: usize, reason: Waiting },
    /// Data again, after this long without.
    Moving { id: usize, after: Duration },
}

#[derive(Debug)]
struct Silence {
    fetched: u64,
    /// Since the last byte.
    lasted: Duration,
    /// How much of it the internet was known to be there.
    online: Duration,
    let_go: bool,
    reason: Waiting,
    /// How long the engine has shown another reason.
    other_reason: Duration,
}

impl Silence {
    fn from(flow: &Flow) -> Self {
        Self {
            fetched: flow.fetched,
            lasted: Duration::ZERO,
            online: Duration::ZERO,
            let_go: false,
            reason: flow.reason(),
            other_reason: Duration::ZERO,
        }
    }

    fn shown(&self) -> bool {
        self.lasted >= SHOWN_AFTER
    }
}

#[derive(Debug, Default)]
pub struct Clock {
    silences: HashMap<usize, Silence>,
    looked_at: Option<Instant>,
    /// The last answer: the internet is there.
    online: bool,
    since_answer: Duration,
}

impl Clock {
    /// One look at every running download; one that is not among them any
    /// more (paused, failed, finished, removed) is forgotten.
    pub fn look(&mut self, flows: &[Flow], now: Instant) -> Vec<Change> {
        let passed = self.looked_at.replace(now).map_or(Duration::ZERO, |before| now.saturating_duration_since(before));
        if passed > GAP {
            self.silences.clear();
            self.online = false;
        }
        self.silences.retain(|id, _| flows.iter().any(|flow| flow.id == *id));
        self.since_answer = self.since_answer.saturating_add(passed);
        let online = self.online && self.since_answer <= ANSWER_COUNTS;
        let mut changes = Vec::new();
        let mut data = false;
        for flow in flows {
            let Some(silence) = self.silences.get_mut(&flow.id) else {
                self.silences.insert(flow.id, Silence::from(flow));
                continue;
            };
            if silence.fetched != flow.fetched {
                if silence.shown() {
                    changes.push(Change::Moving { id: flow.id, after: silence.lasted });
                }
                *silence = Silence::from(flow);
                data = true;
                continue;
            }
            let shown = silence.shown();
            silence.lasted += passed;
            if online {
                silence.online += passed;
            }
            let reason = flow.reason();
            if reason == silence.reason {
                silence.other_reason = Duration::ZERO;
            } else {
                silence.other_reason += passed;
                if silence.other_reason >= REASON_HOLDS {
                    silence.reason = reason;
                    silence.other_reason = Duration::ZERO;
                }
            }
            if !shown && silence.shown() {
                changes.push(Change::Stalled { id: flow.id, reason: silence.reason });
            }
        }
        if data {
            self.answer(true);
        }
        changes
    }

    /// Why download `id` waits; `None` while it gets data or stopped only just now.
    pub fn waiting(&self, id: usize) -> Option<Waiting> {
        self.silences.get(&id).filter(|silence| silence.shown()).map(|silence| silence.reason)
    }

    /// Whether running download `id` holds up the PC's sleep.
    pub fn holds_sleep(&self, id: usize) -> bool {
        !self.silences.get(&id).is_some_and(|silence| silence.let_go)
    }

    /// Whether to find out now if the internet is there: a download waits, and
    /// no other one gets data. Once per [`ASK_EVERY`].
    pub fn must_ask(&mut self) -> bool {
        let due = self.since_answer >= ASK_EVERY && self.silences.values().any(|silence| silence.shown() && !silence.let_go);
        if due {
            self.since_answer = Duration::ZERO;
        }
        due
    }

    /// The internet is there, or not (or nobody can say). Without it the wait
    /// for letting go begins anew. Returns how many downloads were let go.
    pub fn answer(&mut self, online: bool) -> usize {
        self.online = online;
        self.since_answer = Duration::ZERO;
        let mut let_go = 0;
        for silence in self.silences.values_mut().filter(|silence| !silence.let_go) {
            if !online {
                silence.online = Duration::ZERO;
            } else if silence.online >= LET_GO_AFTER {
                silence.let_go = true;
                let_go += 1;
            }
        }
        let_go
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOBODY: (u32, u32) = (0, 0);
    const SOME: (u32, u32) = (4, 0);
    const ALL: (u32, u32) = (4, 1);

    fn flow(id: usize, fetched: u64, (connected, complete): (u32, u32)) -> Flow {
        Flow { id, fetched, connected, complete }
    }

    /// The service with a fake clock: looks every second and gets the same
    /// answer (`online`) whenever it asks.
    struct Watched {
        clock: Clock,
        now: Instant,
        asked: u32,
    }

    impl Watched {
        fn new() -> Self {
            Self { clock: Clock::default(), now: Instant::now(), asked: 0 }
        }

        fn seconds(&mut self, secs: u64, online: bool, mut flows: impl FnMut(u64) -> Vec<Flow>) -> Vec<Change> {
            let mut changes = Vec::new();
            for second in 0..secs {
                self.now += Duration::from_secs(1);
                changes.extend(self.clock.look(&flows(second), self.now));
                if self.clock.must_ask() {
                    self.asked += 1;
                    self.clock.answer(online);
                }
            }
            changes
        }

        fn minutes(&mut self, minutes: u64, online: bool, flows: impl FnMut(u64) -> Vec<Flow>) -> Vec<Change> {
            self.seconds(minutes * 60, online, flows)
        }
    }

    #[test]
    fn a_download_waits_after_five_minutes_without_a_byte_and_says_why() {
        for (peers, reason) in [(NOBODY, Waiting::Nobody), (SOME, Waiting::Incomplete), (ALL, Waiting::NoData)] {
            let mut watched = Watched::new();
            // The first look only learns where it stands.
            assert!(watched.seconds(300, true, |_| vec![flow(1, 9, peers)]).is_empty());
            assert_eq!(watched.clock.waiting(1), None);
            assert_eq!(watched.seconds(1, true, |_| vec![flow(1, 9, peers)]), [Change::Stalled { id: 1, reason }]);
            assert_eq!(watched.clock.waiting(1), Some(reason));
            assert!(watched.minutes(3, true, |_| vec![flow(1, 9, peers)]).is_empty(), "said once");
        }
    }

    #[test]
    fn a_single_byte_ends_the_wait() {
        let mut watched = Watched::new();
        watched.minutes(6, true, |_| vec![flow(1, 9, NOBODY)]);
        let after = Duration::from_secs(359);
        assert_eq!(watched.seconds(1, true, |_| vec![flow(1, 10, ALL)]), [Change::Moving { id: 1, after }]);
        assert_eq!(watched.clock.waiting(1), None);
        watched.minutes(4, true, |_| vec![flow(1, 10, ALL)]);
        assert_eq!(watched.clock.waiting(1), None, "five minutes from that byte on");
    }

    #[test]
    fn a_slow_download_never_waits() {
        let mut watched = Watched::new();
        let changes = watched.minutes(60, true, |second| vec![flow(1, second / 240, SOME)]);
        assert!(changes.is_empty(), "a byte every four minutes");
        assert!(watched.clock.holds_sleep(1));
        assert_eq!(watched.asked, 0);
    }

    #[test]
    fn a_download_paused_and_resumed_starts_anew() {
        let mut watched = Watched::new();
        watched.minutes(40, true, |_| vec![flow(1, 9, NOBODY)]);
        assert!(!watched.clock.holds_sleep(1));
        watched.seconds(1, true, |_| Vec::new());
        assert_eq!(watched.clock.waiting(1), None);
        watched.minutes(1, true, |_| vec![flow(1, 9, NOBODY)]);
        assert_eq!(watched.clock.waiting(1), None);
        assert!(watched.clock.holds_sleep(1));
    }

    #[test]
    fn another_reason_is_shown_once_it_lasts() {
        let mut watched = Watched::new();
        watched.minutes(6, true, |_| vec![flow(1, 9, NOBODY)]);
        watched.seconds(5, true, |_| vec![flow(1, 9, SOME)]);
        assert_eq!(watched.clock.waiting(1), Some(Waiting::Nobody), "a connection that came and went");
        watched.seconds(1, true, |_| vec![flow(1, 9, NOBODY)]);
        watched.seconds(9, true, |_| vec![flow(1, 9, SOME)]);
        assert_eq!(watched.clock.waiting(1), Some(Waiting::Nobody));
        watched.seconds(1, true, |_| vec![flow(1, 9, SOME)]);
        assert_eq!(watched.clock.waiting(1), Some(Waiting::Incomplete));
    }

    #[test]
    fn a_stuck_download_lets_the_pc_sleep_after_half_an_hour_beside_a_moving_one() {
        let mut watched = Watched::new();
        let flows = |second| vec![flow(1, 9, NOBODY), flow(2, second, ALL)];
        watched.minutes(30, true, flows);
        assert!(watched.clock.holds_sleep(1), "not yet half an hour");
        watched.seconds(5, true, |second| vec![flow(1, 9, NOBODY), flow(2, 5_000 + second, ALL)]);
        assert!(!watched.clock.holds_sleep(1));
        assert!(watched.clock.holds_sleep(2), "that one runs");
        assert_eq!(watched.asked, 0, "the other one shows that the internet is there");
    }

    #[test]
    fn the_last_download_lets_go_only_with_the_internet_there() {
        let mut watched = Watched::new();
        watched.minutes(34, true, |_| vec![flow(1, 9, NOBODY)]);
        assert!(watched.clock.holds_sleep(1), "half an hour from the first answer on");
        watched.minutes(2, true, |_| vec![flow(1, 9, NOBODY)]);
        assert!(!watched.clock.holds_sleep(1));
        let asked = watched.asked;
        watched.minutes(60, true, |_| vec![flow(1, 9, NOBODY)]);
        assert_eq!((asked, watched.asked), (7, 7), "nothing is left to ask about");

        watched.seconds(1, true, |_| vec![flow(1, 10, ALL)]);
        assert!(watched.clock.holds_sleep(1), "data again: it is waited for again");
    }

    #[test]
    fn without_the_internet_the_sleep_waits_and_half_an_hour_counts_from_its_return() {
        let mut watched = Watched::new();
        let stuck = |_| vec![flow(1, 9, NOBODY), flow(2, 9, NOBODY)];
        watched.minutes(8 * 60, false, stuck);
        assert_eq!(watched.clock.waiting(1), Some(Waiting::Nobody), "the card says what is seen");
        assert!(watched.clock.holds_sleep(1) && watched.clock.holds_sleep(2));
        watched.minutes(29, true, stuck);
        assert!(watched.clock.holds_sleep(1) && watched.clock.holds_sleep(2));
        watched.minutes(11, true, stuck);
        assert!(!watched.clock.holds_sleep(1) && !watched.clock.holds_sleep(2));
    }

    #[test]
    fn an_answer_that_never_comes_lets_nothing_go() {
        let (mut clock, mut now) = (Clock::default(), Instant::now());
        for _ in 0..7_200 {
            now += Duration::from_secs(1);
            clock.look(&[flow(1, 9, NOBODY)], now);
            clock.must_ask();
        }
        assert!(clock.holds_sleep(1));
    }

    #[test]
    fn the_time_the_pc_slept_does_not_count() {
        let mut watched = Watched::new();
        watched.minutes(29, true, |_| vec![flow(1, 9, NOBODY)]);
        watched.now += Duration::from_secs(8 * 3600);
        watched.minutes(5, true, |_| vec![flow(1, 9, NOBODY)]);
        assert_eq!(watched.clock.waiting(1), None, "it tries again first");
        assert!(watched.clock.holds_sleep(1));
    }
}
