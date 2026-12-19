//! The passive block detector. It only watches connections that already
//! happen; it never probes a site itself.
//!
//! Two signs of a block on a connection we left alone:
//! - a TCP reset right after the ClientHello (the DPI box cut it), or
//! - several *separate* connections to one name that stay unanswered (it
//!   swallowed them) while another name does get an answer.
//!
//! One connection repeating itself is a lost packet, and silence everywhere
//! is a network that is down: neither says anything about the name.

use std::net::IpAddr;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

use crate::bounded_map::BoundedMap;

pub const MAX_FLOWS: usize = 2048;
const MAX_SILENT_NAMES: usize = 512;
const RESET_WINDOW: Duration = Duration::from_millis(1500);
/// Attempts are counted together within this time.
const SILENCE_WINDOW: Duration = Duration::from_secs(30);
/// How long the first attempt must have stayed unanswered. Browsers open
/// several connections at once, so two ClientHellos alone prove nothing.
const SILENCE_GRACE: Duration = Duration::from_secs(3);
/// Connections from different local ports.
const SILENCE_ATTEMPTS: usize = 2;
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
    /// Name → local ports of its unanswered connections, at most
    /// [`SILENCE_ATTEMPTS`]. The age counts from the first one.
    silent: BoundedMap<String, Vec<u16>>,
    answers: LastAnswers,
}

impl Default for Detector {
    fn default() -> Self {
        Self {
            flows: BoundedMap::new(MAX_FLOWS, SILENCE_WINDOW),
            silent: BoundedMap::new(MAX_SILENT_NAMES, SILENCE_WINDOW),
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

impl Detector {
    /// `true` when this connection was not known yet (not a retransmission).
    pub fn client_hello(&mut self, key: FlowKey, domain: &str, watch: Watch, now: Instant) -> bool {
        let domain = domain.to_owned();
        let is_new = self.flows.get_mut(&key, now).is_none_or(|flow| flow.domain != domain);
        if watch == Watch::Block {
            match self.silent.get_mut(&domain, now) {
                Some(ports) if ports.len() < SILENCE_ATTEMPTS && !ports.contains(&key.local_port) => {
                    ports.push(key.local_port);
                }
                Some(_) => {}
                None => self.silent.insert(domain.clone(), vec![key.local_port], now),
            }
        }
        self.flows.insert(key, Flow { domain, sent_at: now, watch }, now);
        is_new
    }

    /// The server answered: this name gets through, and the network is up.
    pub fn server_reply(&mut self, key: &FlowKey, now: Instant) {
        if let Some(flow) = self.flows.remove(key, now) {
            if flow.watch == Watch::Block {
                self.silent.remove(&flow.domain, now);
            }
            self.answers.add(flow.domain, now);
        }
    }

    pub fn reset(&mut self, key: &FlowKey, now: Instant) -> Option<Detected> {
        let flow = self.flows.remove(key, now)?;
        if flow.watch == Watch::AnswerOnly || now.saturating_duration_since(flow.sent_at) >= RESET_WINDOW {
            return None;
        }
        self.silent.remove(&flow.domain, now);
        Some(Detected { domain: flow.domain, sign: BlockSign::TcpReset })
    }

    /// Call about once a second: finds the swallowed names and forgets what
    /// has expired. The answer of another name must have come after the first
    /// unanswered attempt: an older one says nothing about a connection that
    /// was lost in between.
    pub fn tick(&mut self, now: Instant) -> Vec<Detected> {
        self.flows.sweep(now);
        self.silent.sweep(now);
        let answers = &self.answers;
        self.silent
            .extract(|domain, first, ports| {
                ports.len() >= SILENCE_ATTEMPTS
                    && now.saturating_duration_since(first) >= SILENCE_GRACE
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
    fn a_reset_right_after_an_untouched_hello_is_a_block() {
        let start = Instant::now();
        let mut detector = Detector::default();
        assert!(detector.client_hello(key(1), "blocked.net", Watch::Block, start));
        let expected = Detected { domain: "blocked.net".into(), sign: BlockSign::TcpReset };
        assert_eq!(detector.reset(&key(1), after(start, 40)), Some(expected));
        assert_eq!(detector.reset(&key(1), after(start, 41)), None);
        network_is_up(&mut detector, after(start, 50));
        assert!(detector.tick(after(start, 5000)).is_empty());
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
        for port in [2, 3] {
            detector.client_hello(key(port), "flaky.net", Watch::Block, after(start, 50));
        }
        assert!(detector.tick(after(start, 5000)).is_empty());
        // The older of the two remembered answers is found as well.
        network_is_up(&mut detector, after(start, 5100));
        detector.client_hello(key(4), "flaky.net", Watch::AnswerOnly, after(start, 5200));
        detector.server_reply(&key(4), after(start, 5200));
        assert_eq!(detector.tick(after(start, 5300)).len(), 1);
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
            detector.client_hello(key(port), &format!("{port}.net"), Watch::Block, after(start, u64::from(port) / 10));
            assert!(detector.flow_count() <= MAX_FLOWS && detector.silent.len() <= MAX_SILENT_NAMES);
        }
        detector.tick(after(start, 60_000));
        assert_eq!((detector.flow_count(), detector.silent.len()), (0, 0));
    }
}