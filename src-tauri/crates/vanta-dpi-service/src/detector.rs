//! The passive block detector. It only watches connections that already
//! happen; it never probes a site itself.
//!
//! Two signs of a block on a connection we left alone:
//! - a TCP reset right after the ClientHello (the DPI box cut it), or
//! - ClientHellos to one name that stay unanswered (it swallowed them).
//!
//! The caller keeps excluded names and local addresses out of here.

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
const SILENCE_ATTEMPTS: u32 = 2;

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

#[derive(Debug)]
struct Flow {
    domain: String,
    sent_at: Instant,
    bypassed: bool,
}

#[derive(Debug)]
pub struct Detector {
    flows: BoundedMap<FlowKey, Flow>,
    /// Name → ClientHellos (repeats included) since the first unanswered one.
    silent: BoundedMap<String, u32>,
}

impl Default for Detector {
    fn default() -> Self {
        Self {
            flows: BoundedMap::new(MAX_FLOWS, SILENCE_WINDOW),
            silent: BoundedMap::new(MAX_SILENT_NAMES, SILENCE_WINDOW),
        }
    }
}

impl Detector {
    /// `true` when this connection was not known yet (not a retransmission).
    pub fn client_hello(&mut self, key: FlowKey, domain: &str, bypassed: bool, now: Instant) -> bool {
        let domain = domain.to_owned();
        let is_new = self.flows.get_mut(&key, now).is_none_or(|flow| flow.domain != domain);
        if !bypassed {
            match self.silent.get_mut(&domain, now) {
                Some(attempts) => *attempts = attempts.saturating_add(1),
                None => self.silent.insert(domain.clone(), 1, now),
            }
        }
        self.flows.insert(key, Flow { domain, sent_at: now, bypassed }, now);
        is_new
    }

    /// The server answered: this name gets through.
    pub fn server_reply(&mut self, key: &FlowKey, now: Instant) {
        if let Some(flow) = self.flows.remove(key, now)
            && !flow.bypassed
        {
            self.silent.remove(&flow.domain, now);
        }
    }

    pub fn reset(&mut self, key: &FlowKey, now: Instant) -> Option<Detected> {
        let flow = self.flows.remove(key, now)?;
        if flow.bypassed || now.saturating_duration_since(flow.sent_at) >= RESET_WINDOW {
            return None;
        }
        self.silent.remove(&flow.domain, now);
        Some(Detected { domain: flow.domain, sign: BlockSign::TcpReset })
    }

    /// Call about once a second: finds the swallowed names and forgets what
    /// has expired.
    pub fn tick(&mut self, now: Instant) -> Vec<Detected> {
        self.flows.sweep(now);
        self.silent.sweep(now);
        self.silent
            .extract(now, |age, attempts| *attempts >= SILENCE_ATTEMPTS && age >= SILENCE_GRACE)
            .into_iter()
            .map(|domain| Detected { domain, sign: BlockSign::NoAnswer })
            .collect()
    }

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

    #[test]
    fn a_reset_right_after_an_untouched_hello_is_a_block() {
        let start = Instant::now();
        let mut detector = Detector::default();
        assert!(detector.client_hello(key(1), "blocked.net", false, start));
        let expected = Detected { domain: "blocked.net".into(), sign: BlockSign::TcpReset };
        assert_eq!(detector.reset(&key(1), after(start, 40)), Some(expected));
        assert_eq!(detector.reset(&key(1), after(start, 41)), None);
        assert!(detector.tick(after(start, 5000)).is_empty());
    }

    #[test]
    fn late_bypassed_answered_and_unknown_resets_are_not() {
        let start = Instant::now();
        let mut detector = Detector::default();
        detector.client_hello(key(1), "late.net", false, start);
        detector.client_hello(key(2), "bypassed.net", true, start);
        detector.client_hello(key(3), "answered.net", false, start);
        detector.server_reply(&key(3), after(start, 30));
        assert_eq!(detector.reset(&key(1), after(start, 1500)), None);
        for port in [2, 3, 4] {
            assert_eq!(detector.reset(&key(port), after(start, 50)), None);
        }
    }

    #[test]
    fn two_unanswered_hellos_are_a_block_one_is_not() {
        let start = Instant::now();
        let mut detector = Detector::default();
        detector.client_hello(key(1), "once.net", false, start);
        detector.client_hello(key(2), "silent.net", false, start);
        assert!(!detector.client_hello(key(2), "silent.net", false, after(start, 300)), "a retransmission");
        assert!(detector.tick(after(start, 2900)).is_empty(), "still within the grace time");
        let expected = Detected { domain: "silent.net".into(), sign: BlockSign::NoAnswer };
        assert_eq!(detector.tick(after(start, 3100)), [expected]);
        assert!(detector.tick(after(start, 3200)).is_empty());
    }

    #[test]
    fn parallel_connections_to_a_working_site_are_not_a_block() {
        let start = Instant::now();
        let mut detector = Detector::default();
        for port in 1..=6 {
            detector.client_hello(key(port), "fine.net", false, start);
        }
        detector.server_reply(&key(4), after(start, 60));
        assert!(detector.tick(after(start, 4000)).is_empty());
    }

    #[test]
    fn attempts_far_apart_do_not_add_up() {
        let start = Instant::now();
        let mut detector = Detector::default();
        detector.client_hello(key(1), "rare.net", false, start);
        detector.client_hello(key(2), "rare.net", false, after(start, 31_000));
        assert!(detector.tick(after(start, 36_000)).is_empty());
    }

    #[test]
    fn the_tables_stay_within_their_size() {
        let start = Instant::now();
        let mut detector = Detector::default();
        for port in 0..10_000u16 {
            detector.client_hello(key(port), &format!("{port}.net"), false, after(start, u64::from(port) / 10));
            assert!(detector.flow_count() <= MAX_FLOWS && detector.silent.len() <= MAX_SILENT_NAMES);
        }
        detector.tick(after(start, 60_000));
        assert_eq!((detector.flow_count(), detector.silent.len()), (0, 0));
    }
}
