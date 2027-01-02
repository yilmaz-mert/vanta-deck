//! The passive block detector. It only watches connections that already
//! happen; it never probes a site itself.
//!
//! Two signs of a block on connections we left alone, both on several
//! *separate* ones to one name with no answer in between:
//! - a TCP reset right after the ClientHello (the DPI box cut it), or
//! - silence (it swallowed them) while another name does get an answer.
//!
//! One connection repeating itself is a lost packet, one reset is a server
//! that was busy, and silence everywhere is a network that is down: none says
//! anything about the name. A site that opened untouched a short while ago is
//! probably only stuck for a moment, so it takes more of the same ([`Proof`]).

use std::net::IpAddr;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

use crate::bounded_map::BoundedMap;

pub const MAX_FLOWS: usize = 2048;
const MAX_SILENT_NAMES: usize = 512;
const RESET_WINDOW: Duration = Duration::from_millis(1500);
/// Attempts are counted together within this time.
const SILENCE_WINDOW: Duration = Duration::from_secs(30);
/// Resets are counted together within this time: a page that failed is often
/// tried again only after a while.
const RESETS_WINDOW: Duration = Duration::from_secs(10 * 60);
const MAX_RESET_NAMES: usize = 512;
/// How long an untouched answer speaks for a name.
const OPEN_FOR: Duration = Duration::from_secs(60 * 60);
const MAX_OPEN_NAMES: usize = 2048;

/// What it takes to call a name blocked.
#[derive(Debug, Clone, Copy)]
struct Proof {
    /// Connections from different local ports that were all cut, or all swallowed.
    connections: usize,
    /// How long the first one must have stayed unanswered. Browsers open several
    /// at once, so ClientHellos alone prove nothing.
    silence: Duration,
}

const USUAL: Proof = Proof { connections: 2, silence: Duration::from_secs(3) };
/// For a name that answered within [`OPEN_FOR`].
const WAS_OPEN: Proof = Proof { connections: 4, silence: Duration::from_secs(20) };

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BlockSign {
    TcpReset,
    NoAnswer,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Detected {
    pub domain: String,
    pub sign: BlockSign,
}

/// A TCP connection seen from this computer.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct FlowKey {
    pub local_port: u16,
    pub remote: IpAddr,
    pub remote_port: u16,
}

/// What a connection is watched for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Watch {
    /// Sent as it is, on no list: a reset or silence may be a block.
    Block,
    /// Bypassed or excluded: only its answer counts, as a sign of life.
    AnswerOnly,
}

#[derive(Debug)]
struct Flow {
    domain: String,
    sent_at: Instant,
    watch: Watch,
}

#[derive(Debug)]
pub struct Detector {
    flows: BoundedMap<FlowKey, Flow>,
    /// Name → local ports of its unanswered connections, no more than are ever
    /// asked for. The age counts from the first one.
    silent: BoundedMap<String, Vec<u16>>,
    /// Name → local ports of its connections that were reset; likewise.
    cut: BoundedMap<String, Vec<u16>>,
    /// Names that answered untouched.
    open: BoundedMap<String, ()>,
    answers: LastAnswers,
}

impl Default for Detector {
    fn default() -> Self {
        Self {
            flows: BoundedMap::new(MAX_FLOWS, SILENCE_WINDOW),
            silent: BoundedMap::new(MAX_SILENT_NAMES, SILENCE_WINDOW),
            cut: BoundedMap::new(MAX_RESET_NAMES, RESETS_WINDOW),
            open: BoundedMap::new(MAX_OPEN_NAMES, OPEN_FOR),
            answers: LastAnswers::default(),
        }
    }
}

/// The two names that answered last. Two are enough to know when any name
/// *but* a given one did.
#[derive(Debug, Default)]
struct LastAnswers {
    latest: Option<(String, Instant)>,
    /// Not the name in `latest`.
    before: Option<(String, Instant)>,
}

impl LastAnswers {
    fn add(&mut self, domain: String, at: Instant) {
        if self.latest.as_ref().is_some_and(|(latest, _)| *latest != domain) {
            self.before = self.latest.take();
        }
        self.latest = Some((domain, at));
    }

    fn since(&self, start: Instant, except: &str) -> bool {
        [&self.latest, &self.before].into_iter().flatten().any(|(domain, at)| domain != except && *at >= start)
    }
}

/// Adds a connection to `name` and says how many there are now.
fn count(ports: &mut BoundedMap<String, Vec<u16>>, name: &str, port: u16, now: Instant) -> usize {
    let name = name.to_owned();
    let Some(known) = ports.get_mut(&name, now) else {
        ports.insert(name, vec![port], now);
        return 1;
    };
    if known.len() < WAS_OPEN.connections && !known.contains(&port) {
        known.push(port);
    }
    known.len()
}

fn proof_for(open: &BoundedMap<String, ()>, name: &String, now: Instant) -> Proof {
    if open.contains(name, now) { WAS_OPEN } else { USUAL }
}

impl Detector {
    /// `true` when this connection was not known yet (not a retransmission).
    pub fn client_hello(&mut self, key: FlowKey, domain: &str, watch: Watch, now: Instant) -> bool {
        let domain = domain.to_owned();
        let is_new = self.flows.get_mut(&key, now).is_none_or(|flow| flow.domain != domain);
        if watch == Watch::Block {
            count(&mut self.silent, &domain, key.local_port, now);
        }
        self.flows.insert(key, Flow { domain, sent_at: now, watch }, now);
        is_new
    }

    /// The server answered: this name gets through, and the network is up.
    pub fn server_reply(&mut self, key: &FlowKey, now: Instant) {
        if let Some(flow) = self.flows.remove(key, now) {
            if flow.watch == Watch::Block {
                self.silent.remove(&flow.domain, now);
                self.cut.remove(&flow.domain, now);
                self.open.insert(flow.domain.clone(), (), now);
            }
            self.answers.add(flow.domain, now);
        }
    }

    pub fn reset(&mut self, key: &FlowKey, now: Instant) -> Option<Detected> {
        let flow = self.flows.remove(key, now)?;
        if flow.watch == Watch::AnswerOnly || now.saturating_duration_since(flow.sent_at) >= RESET_WINDOW {
            return None;
        }
        // It was answered, though only with a reset: no silence.
        self.silent.remove(&flow.domain, now);
        if count(&mut self.cut, &flow.domain, key.local_port, now) < proof_for(&self.open, &flow.domain, now).connections {
            return None;
        }
        self.cut.remove(&flow.domain, now);
        Some(Detected { domain: flow.domain, sign: BlockSign::TcpReset })
    }

    /// Call about once a second: finds the swallowed names and forgets what
    /// has expired. The answer of another name must have come after the first
    /// unanswered attempt: an older one says nothing about a connection that
    /// was lost in between.
    pub fn tick(&mut self, now: Instant) -> Vec<Detected> {
        self.flows.sweep(now);
        self.silent.sweep(now);
        self.cut.sweep(now);
        self.open.sweep(now);
        let (answers, open) = (&self.answers, &self.open);
        self.silent
            .extract(|domain, first, ports| {
                let proof = proof_for(open, domain, now);
                ports.len() >= proof.connections
                    && now.saturating_duration_since(first) >= proof.silence
                    && answers.since(first, domain)
            })
            .into_iter()
            .map(|domain| Detected { domain, sign: BlockSign::NoAnswer })
            .collect()
    }

    #[cfg(test)]
    pub fn flow_count(&self) -> usize {
        self.flows.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(local_port: u16) -> FlowKey {
        FlowKey { local_port, remote: IpAddr::from([1, 2, 3, 4]), remote_port: 443 }
    }

    fn after(start: Instant, millis: u64) -> Instant {
        start + Duration::from_millis(millis)
    }

    /// Another site that answers at `at`.
    fn network_is_up(detector: &mut Detector, at: Instant) {
        detector.client_hello(key(60_000), "other.org", Watch::AnswerOnly, at);
        detector.server_reply(&key(60_000), at);
    }

    #[test]
    fn a_second_connection_reset_right_after_its_hello_is_a_block() {
        let start = Instant::now();
        let mut detector = Detector::default();
        assert!(detector.client_hello(key(1), "blocked.net", Watch::Block, start));
        assert_eq!(detector.reset(&key(1), after(start, 40)), None, "one alone may be a busy server");
        assert_eq!(detector.reset(&key(1), after(start, 41)), None, "the same one again");
        assert!(detector.client_hello(key(2), "blocked.net", Watch::Block, after(start, 42)));
        let expected = Detected { domain: "blocked.net".into(), sign: BlockSign::TcpReset };
        assert_eq!(detector.reset(&key(2), after(start, 50)), Some(expected));
        network_is_up(&mut detector, after(start, 50));
        assert!(detector.tick(after(start, 5000)).is_empty());
    }

    /// A connection to `host` that is cut at once.
    fn cut(detector: &mut Detector, port: u16, host: &str, at: Instant) -> Option<Detected> {
        detector.client_hello(key(port), host, Watch::Block, at);
        detector.reset(&key(port), after(at, 20))
    }

    /// A connection to `host` that works.
    fn opens(detector: &mut Detector, port: u16, host: &str, at: Instant) {
        detector.client_hello(key(port), host, Watch::Block, at);
        detector.server_reply(&key(port), after(at, 20));
    }

    #[test]
    fn a_reset_now_and_then_is_not_a_block() {
        let start = Instant::now();
        let mut detector = Detector::default();
        for round in 0..20u16 {
            let at = after(start, u64::from(round) * 1000);
            assert_eq!(cut(&mut detector, round * 2, "busy.net", at), None, "{round}");
            opens(&mut detector, round * 2 + 1, "busy.net", after(at, 100));
        }
        assert_eq!(cut(&mut detector, 100, "rare.net", start), None);
        assert_eq!(cut(&mut detector, 101, "rare.net", start + RESETS_WINDOW), None, "the first is forgotten");
    }

    #[test]
    fn a_site_that_was_just_open_takes_more_resets_until_that_is_long_ago() {
        let start = Instant::now();
        let mut detector = Detector::default();
        opens(&mut detector, 1, "open.net", start);
        let at = after(start, 1000);
        let results: Vec<_> = (2..=5).map(|port| cut(&mut detector, port, "open.net", at).is_some()).collect();
        assert_eq!(results, [false, false, false, true], "a block that is new is still found");

        opens(&mut detector, 6, "old.net", start);
        let later = start + OPEN_FOR + Duration::from_secs(1);
        assert!(cut(&mut detector, 7, "old.net", later).is_none());
        assert!(cut(&mut detector, 8, "old.net", later).is_some(), "the usual two again");
    }

    /// kick.com, in the field: several connections of a site that had just worked got stuck.
    #[test]
    fn a_site_that_was_just_open_may_be_stuck_for_a_moment() {
        let start = Instant::now();
        let mut detector = Detector::default();
        opens(&mut detector, 1, "kick.example", start);
        let at = after(start, 1000);
        for port in 2..=7 {
            detector.client_hello(key(port), "kick.example", Watch::Block, at);
        }
        network_is_up(&mut detector, after(at, 100));
        assert!(detector.tick(after(at, 19_000)).is_empty());
        assert_eq!(detector.tick(after(at, 20_000)).len(), 1, "but not for this long");

        for port in 12..=14 {
            detector.client_hello(key(port), "kick.example", Watch::Block, after(at, 21_000));
        }
        network_is_up(&mut detector, after(at, 21_100));
        assert!(detector.tick(after(at, 48_000)).is_empty(), "too few of them");
    }

    /// Only an untouched answer speaks for a name: a bypassed one says nothing about a block.
    #[test]
    fn a_bypassed_answer_does_not_make_a_name_open() {
        let start = Instant::now();
        let mut detector = Detector::default();
        detector.client_hello(key(1), "blocked.net", Watch::AnswerOnly, start);
        detector.server_reply(&key(1), start);
        assert!(cut(&mut detector, 2, "blocked.net", start).is_none());
        assert!(cut(&mut detector, 3, "blocked.net", start).is_some());
    }

    #[test]
    fn late_bypassed_answered_and_unknown_resets_are_not() {
        let start = Instant::now();
        let mut detector = Detector::default();
        detector.client_hello(key(1), "late.net", Watch::Block, start);
        detector.client_hello(key(2), "bypassed.net", Watch::AnswerOnly, start);
        detector.client_hello(key(3), "answered.net", Watch::Block, start);
        detector.server_reply(&key(3), after(start, 30));
        assert_eq!(detector.reset(&key(1), after(start, 1500)), None);
        for port in [2, 3, 4] {
            assert_eq!(detector.reset(&key(port), after(start, 50)), None);
        }
        assert!(detector.cut.is_empty(), "none of them counts as a first one either");
    }

    #[test]
    fn one_connection_repeating_itself_is_never_a_block() {
        let start = Instant::now();
        let mut detector = Detector::default();
        detector.client_hello(key(1), "once.net", Watch::Block, start);
        for millis in [300, 900, 2100, 4500, 9300] {
            let repeated = detector.client_hello(key(1), "once.net", Watch::Block, after(start, millis));
            assert!(!repeated, "a retransmission");
            network_is_up(&mut detector, after(start, millis + 10));
            assert!(detector.tick(after(start, millis + 20)).is_empty(), "{millis}");
        }
    }

    #[test]
    fn two_silent_connections_are_a_block_while_another_site_answers() {
        let start = Instant::now();
        let mut detector = Detector::default();
        detector.client_hello(key(1), "silent.net", Watch::Block, start);
        detector.client_hello(key(2), "silent.net", Watch::Block, after(start, 300));
        network_is_up(&mut detector, after(start, 400));
        assert!(detector.tick(after(start, 2900)).is_empty(), "still within the grace time");
        let expected = Detected { domain: "silent.net".into(), sign: BlockSign::NoAnswer };
        assert_eq!(detector.tick(after(start, 3100)), [expected]);
        assert!(detector.tick(after(start, 3200)).is_empty());
    }

    #[test]
    fn nothing_is_learned_while_the_whole_network_is_silent() {
        let start = Instant::now();
        let mut detector = Detector::default();
        // Everything worked until the modem went away.
        network_is_up(&mut detector, start);
        for (port, host) in [(1, "one.net"), (2, "one.net"), (3, "two.net"), (4, "two.net")] {
            detector.client_hello(key(port), host, Watch::Block, after(start, 100));
        }
        for seconds in 1..=40 {
            assert!(detector.tick(after(start, seconds * 1000)).is_empty(), "{seconds}");
        }
    }

    #[test]
    fn its_own_answer_does_not_prove_the_network_for_a_name() {
        let start = Instant::now();
        let mut detector = Detector::default();
        detector.client_hello(key(1), "flaky.net", Watch::Block, start);
        detector.server_reply(&key(1), after(start, 50));
        for port in 2..=5 {
            detector.client_hello(key(port), "flaky.net", Watch::Block, after(start, 50));
        }
        assert!(detector.tick(after(start, 25_000)).is_empty());
        // The older of the two remembered answers is found as well.
        network_is_up(&mut detector, after(start, 25_100));
        detector.client_hello(key(6), "flaky.net", Watch::AnswerOnly, after(start, 25_200));
        detector.server_reply(&key(6), after(start, 25_200));
        assert_eq!(detector.tick(after(start, 25_300)).len(), 1);
    }

    #[test]
    fn parallel_connections_to_a_working_site_are_not_a_block() {
        let start = Instant::now();
        let mut detector = Detector::default();
        for port in 1..=6 {
            detector.client_hello(key(port), "fine.net", Watch::Block, start);
        }
        detector.server_reply(&key(4), after(start, 60));
        network_is_up(&mut detector, after(start, 70));
        assert!(detector.tick(after(start, 4000)).is_empty());
    }

    #[test]
    fn attempts_far_apart_do_not_add_up() {
        let start = Instant::now();
        let mut detector = Detector::default();
        detector.client_hello(key(1), "rare.net", Watch::Block, start);
        detector.client_hello(key(2), "rare.net", Watch::Block, after(start, 31_000));
        network_is_up(&mut detector, after(start, 31_100));
        assert!(detector.tick(after(start, 36_000)).is_empty());
    }

    #[test]
    fn the_tables_stay_within_their_size() {
        let start = Instant::now();
        let mut detector = Detector::default();
        for port in 0..10_000u16 {
            let at = after(start, u64::from(port) / 10);
            detector.client_hello(key(port), &format!("{port}.net"), Watch::Block, at);
            assert!(detector.flow_count() <= MAX_FLOWS && detector.silent.len() <= MAX_SILENT_NAMES);
            cut(&mut detector, port, &format!("{port}.org"), at);
            opens(&mut detector, port, &format!("{port}.com"), at);
            assert!(detector.cut.len() <= MAX_RESET_NAMES && detector.open.len() <= MAX_OPEN_NAMES);
        }
        detector.tick(start + OPEN_FOR + Duration::from_secs(2));
        assert_eq!((detector.flow_count(), detector.silent.len(), detector.cut.len(), detector.open.len()), (0, 0, 0, 0));
    }
}