//! Decides about one captured packet at a time. The rule above all others:
//! whatever is not understood is sent on exactly as it was captured.

use std::mem;
use std::time::{Duration, Instant};

use crate::bounded_map::BoundedMap;
use crate::config::Policy;
use crate::detector::{Detected, Detector, FlowKey, Watch};
use crate::domains::{Decision, normalize_domain};
use crate::filter::{HTTP_PORT, TLS_PORT, is_quic_initial, is_voice_discovery};
use crate::packet::http::parse_host;
use crate::packet::tls::{ClientHello, is_server_reply, parse_client_hello};
use crate::packet::transform::TransformedPacket;
use crate::packet::{Packet, TcpPacket, UdpPacket, is_local_address, parse};
use crate::strategy::{NamePlace, QuicDropMode};

/// ClientHellos that span segments and have not shown their name yet.
const MAX_PARTIAL: usize = 64;
const PARTIAL_TTL: Duration = Duration::from_secs(10);
const MAX_HELLO_BYTES: usize = 16 * 1024;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Verdict {
    /// Send the captured packet unchanged.
    Pass,
    /// Send these instead, in this order.
    Replace(Vec<TransformedPacket>),
    Drop,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Counters {
    pub bypassed_connections: u64,
    pub excluded_skipped: u64,
}

/// The start of a ClientHello that was already sent on.
#[derive(Debug)]
struct PartialHello {
    bytes: Vec<u8>,
    next_seq: u32,
}

#[derive(Debug)]
pub struct Engine {
    policy: Policy,
    detector: Detector,
    partial: BoundedMap<FlowKey, PartialHello>,
    counters: Counters,
    detected: Vec<Detected>,
}

impl Engine {
    pub fn new(policy: Policy) -> Self {
        Self {
            policy,
            detector: Detector::default(),
            partial: BoundedMap::new(MAX_PARTIAL, PARTIAL_TTL),
            counters: Counters::default(),
            detected: Vec::new(),
        }
    }

    /// The next packet is judged by the new policy (learned names included,
    /// see `Runtime`); open connections and counters stay.
    pub fn set_policy(&mut self, policy: Policy) {
        self.policy = policy;
    }

    pub fn counters(&self) -> Counters {
        self.counters
    }

    /// Names found blocked since the last call. They are bypassed already;
    /// the caller writes them down.
    pub fn take_detected(&mut self, now: Instant) -> Vec<Detected> {
        for detected in self.detector.tick(now) {
            self.learn(detected);
        }
        mem::take(&mut self.detected)
    }

    pub fn process(&mut self, outbound: bool, bytes: &[u8], now: Instant) -> Verdict {
        match (parse(bytes), outbound) {
            (Some(Packet::Tcp(packet)), true) => self.tcp_out(&packet, now),
            (Some(Packet::Tcp(packet)), false) => {
                self.tcp_in(&packet, now);
                Verdict::Pass
            }
            (Some(Packet::Udp(packet)), true) => self.udp_out(&packet),
            _ => Verdict::Pass,
        }
    }

    fn tcp_out(&mut self, packet: &TcpPacket, now: Instant) -> Verdict {
        let remote = packet.ip.destination();
        if packet.payload.is_empty() || packet.tcp.syn || packet.tcp.rst || is_local_address(remote) {
            return Verdict::Pass;
        }
        let key = FlowKey { local_port: packet.tcp.source_port, remote, remote_port: packet.tcp.destination_port };
        let plan = match packet.tcp.destination_port {
            TLS_PORT => self.tls_out(packet, key, now),
            HTTP_PORT => self.http_out(packet, key, now),
            _ => None,
        };
        plan.map_or(Verdict::Pass, Verdict::Replace)
    }

    fn tls_out(&mut self, packet: &TcpPacket, key: FlowKey, now: Instant) -> Option<Vec<TransformedPacket>> {
        // The bytes of this ClientHello that went out before this packet.
        let mut hello = match self.partial.remove(&key, now) {
            Some(partial) if partial.next_seq == packet.tcp.sequence_number => partial.bytes,
            _ => Vec::new(),
        };
        let sent_before = hello.len();
        hello.extend_from_slice(packet.payload);

        let (host, range) = match parse_client_hello(&hello) {
            ClientHello::Sni { host, range } => (host, range),
            ClientHello::Partial if hello.len() < MAX_HELLO_BYTES => {
                let next_seq = packet.tcp.sequence_number.wrapping_add(u32::try_from(packet.payload.len()).ok()?);
                self.partial.insert(key, PartialHello { bytes: hello, next_seq }, now);
                return None;
            }
            _ => return None,
        };
        if !self.should_bypass(&host, key, true, now) {
            return None;
        }
        // The name always ends in this packet: without its last byte the
        // hello would still be partial.
        let name = NamePlace {
            visible: range.start.saturating_sub(sent_before)..range.end.checked_sub(sent_before)?,
            middle: (range.start + range.len() / 2).checked_sub(sent_before).filter(|cut| *cut > 0),
            starts_hello: sent_before == 0,
        };
        self.policy.strategy.tls(packet, &name)
    }

    fn http_out(&mut self, packet: &TcpPacket, key: FlowKey, now: Instant) -> Option<Vec<TransformedPacket>> {
        self.policy.strategy.http.as_ref()?;
        let header = parse_host(packet.payload)?;
        if !self.should_bypass(&header.host, key, false, now) {
            return None;
        }
        self.policy.strategy.http(packet, &header)
    }

    /// Looks the name up, counts, and hands unlisted TLS names to the detector.
    fn should_bypass(&mut self, host: &str, key: FlowKey, watch: bool, now: Instant) -> bool {
        match self.policy.matcher.decide(host) {
            Decision::Excluded => {
                self.counters.excluded_skipped += 1;
                if watch && self.policy.auto_learn {
                    // Only its answer counts: it shows that the network is up.
                    self.detector.client_hello(key, host, Watch::AnswerOnly, now);
                }
                false
            }
            Decision::Bypass => {
                if self.detector.client_hello(key, host, Watch::AnswerOnly, now) {
                    self.counters.bypassed_connections += 1;
                }
                true
            }
            Decision::Unlisted => {
                if watch && self.policy.auto_learn {
                    self.detector.client_hello(key, host, Watch::Block, now);
                }
                false
            }
        }
    }

    fn tcp_in(&mut self, packet: &TcpPacket, now: Instant) {
        let key = FlowKey {
            local_port: packet.tcp.destination_port,
            remote: packet.ip.source(),
            remote_port: packet.tcp.source_port,
        };
        if packet.tcp.rst {
            if let Some(detected) = self.detector.reset(&key, now) {
                self.learn(detected);
            }
        } else if is_server_reply(packet.payload) {
            self.detector.server_reply(&key, now);
        }
    }

    /// The lists are asked again here: they may have changed since the
    /// ClientHello, and an excluded name must never get on the learned list.
    fn learn(&mut self, detected: Detected) {
        let Some(domain) = normalize_domain(&detected.domain) else {
            return;
        };
        if self.policy.auto_learn && self.policy.matcher.decide(&domain) == Decision::Unlisted {
            self.policy.matcher.learn(domain.clone());
            self.detected.push(Detected { domain, sign: detected.sign });
        }
    }

    fn udp_out(&self, packet: &UdpPacket) -> Verdict {
        let (port, strategy) = (packet.udp.destination_port, &self.policy.strategy);
        if is_local_address(packet.ip.destination()) {
            Verdict::Pass
        } else if strategy.quic_drop_mode == QuicDropMode::All443 && is_quic_initial(port, packet.payload) {
            Verdict::Drop
        } else if is_voice_discovery(port, packet.payload) {
            strategy.voice(packet).map_or(Verdict::Pass, Verdict::Replace)
        } else {
            Verdict::Pass
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Config;
    use crate::detector::BlockSign;
    use crate::packet::testing::{LOCAL_PORT, SEQ, Tcp, TestResult, client_hello, tcp, udp_bytes};
    use crate::packet::transform::PacketKind;

    fn engine(json: &str) -> Result<Engine, crate::error::DpiError> {
        Ok(Engine::new(Config::parse(json.as_bytes())?.policy()?))
    }

    fn hello(host: &str) -> Vec<u8> {
        Tcp::default().bytes(&client_hello(host, 0))
    }

    fn reset_to(local_port: u16) -> Vec<u8> {
        Tcp { local_port, outbound: false, rst: true, ..Default::default() }.bytes(b"")
    }

    /// Two separate connections to `host`, each cut at once: what teaches a name.
    fn cut_twice(engine: &mut Engine, host: &str, at: Instant) {
        for port in [1, 2] {
            assert_eq!(engine.process(true, &hello_from(port, host), at), Verdict::Pass);
            assert_eq!(engine.process(false, &reset_to(port), at), Verdict::Pass);
        }
    }

    fn replaced(verdict: Verdict) -> Result<Vec<TransformedPacket>, String> {
        match verdict {
            Verdict::Replace(packets) => Ok(packets),
            other => Err(format!("not replaced: {other:?}")),
        }
    }

    /// The real data of `packets`, put back in order.
    fn data(packets: &[TransformedPacket]) -> Result<Vec<u8>, String> {
        let mut parts = Vec::new();
        for packet in packets.iter().filter(|packet| packet.kind == PacketKind::Segment) {
            let packet = tcp(&packet.bytes)?;
            parts.push((packet.tcp.sequence_number, packet.payload.to_vec()));
        }
        parts.sort();
        Ok(parts.into_iter().flat_map(|(_, payload)| payload).collect())
    }

    #[test]
    fn only_listed_names_are_touched() -> TestResult {
        let mut engine = engine("{}")?;
        let now = Instant::now();
        let sent = replaced(engine.process(true, &hello("gateway.discord.gg"), now))?;
        assert_eq!(data(&sent)?, client_hello("gateway.discord.gg", 0));
        for host in ["turkiye.gov.tr", "store.steampowered.com", "example.org"] {
            assert_eq!(engine.process(true, &hello(host), now), Verdict::Pass, "{host}");
        }
        assert_eq!(engine.counters(), Counters { bypassed_connections: 1, excluded_skipped: 2 });
        Ok(())
    }

    #[test]
    fn a_retransmission_is_bypassed_again_but_is_one_connection() -> TestResult {
        let mut engine = engine("{}")?;
        let now = Instant::now();
        for _ in 0..3 {
            replaced(engine.process(true, &hello("discord.com"), now))?;
        }
        let other = Tcp { local_port: 9, ..Default::default() }.bytes(&client_hello("discord.com", 0));
        replaced(engine.process(true, &other, now))?;
        assert_eq!(engine.counters().bypassed_connections, 2);
        Ok(())
    }

    /// Chrome's post-quantum ClientHello: the name may be in the second
    /// segment, or lie across the border.
    #[test]
    fn a_name_in_the_second_segment_is_found_wherever_the_border_is() -> TestResult {
        let payload = client_hello("discord.com", 1216);
        let ClientHello::Sni { range, .. } = parse_client_hello(&payload) else {
            return Err("no SNI".into());
        };
        for v6 in [false, true] {
            for border in [range.start - 300, range.start, range.start + 2, range.start + 8, range.end - 1] {
                let mut engine = engine("{}")?;
                let now = Instant::now();
                let first = Tcp { v6, ..Default::default() }.bytes(&payload[..border]);
                let second = Tcp { v6, seq: SEQ + border as u32, ..Default::default() }.bytes(&payload[border..]);
                assert_eq!(engine.process(true, &first, now), Verdict::Pass);
                let sent = replaced(engine.process(true, &second, now))?;
                assert_eq!(data(&sent)?, &payload[border..], "border {border}");
                assert_eq!(sent[0].kind, PacketKind::Fake);
                let visible = &payload[range.start.max(border)..range.end];
                let shows_name = |bytes: &[u8]| bytes.windows(visible.len()).any(|window| window == visible);
                if visible.len() > 4 {
                    assert!(!shows_name(tcp(&sent[0].bytes)?.payload), "border {border}");
                }
            }
        }
        Ok(())
    }

    #[test]
    fn a_segment_that_does_not_continue_the_hello_is_left_alone() -> TestResult {
        let payload = client_hello("discord.com", 1216);
        let mut engine = engine("{}")?;
        let now = Instant::now();
        engine.process(true, &Tcp::default().bytes(&payload[..800]), now);
        let elsewhere = Tcp { seq: SEQ + 801, ..Default::default() }.bytes(&payload[800..]);
        assert_eq!(engine.process(true, &elsewhere, now), Verdict::Pass);
        Ok(())
    }

    #[test]
    fn two_resets_teach_the_name_and_the_next_connection_is_bypassed() -> TestResult {
        let mut engine = engine("{}")?;
        let now = Instant::now();
        let soon = now + Duration::from_millis(30);
        cut_twice(&mut engine, "www.blocked.net", now);
        let expected = Detected { domain: "www.blocked.net".into(), sign: BlockSign::TcpReset };
        assert_eq!(engine.take_detected(soon), [expected]);
        replaced(engine.process(true, &hello("www.blocked.net"), soon))?;
        assert!(engine.take_detected(soon).is_empty());
        Ok(())
    }

    #[test]
    fn an_excluded_name_is_never_learned_not_even_one_excluded_meanwhile() -> TestResult {
        let now = Instant::now();
        let mut first = engine("{}")?;
        for host in ["turkiye.gov.tr", "steampowered.com"] {
            for _ in 0..3 {
                first.process(true, &hello(host), now);
            }
            cut_twice(&mut first, host, now);
        }
        assert!(first.take_detected(now + Duration::from_secs(5)).is_empty());

        for port in [1, 2] {
            first.process(true, &hello_from(port, "mine.example"), now);
        }
        first.set_policy(Config::parse(br#"{"exclude":["mine.example"]}"#)?.policy()?);
        for port in [1, 2] {
            first.process(false, &reset_to(port), now);
        }
        assert!(first.take_detected(now).is_empty());
        assert_eq!(first.process(true, &hello("mine.example"), now), Verdict::Pass);

        let mut off = engine(r#"{"autoLearn":false}"#)?;
        cut_twice(&mut off, "blocked.net", now);
        assert!(off.take_detected(now).is_empty());
        Ok(())
    }

    fn hello_from(local_port: u16, host: &str) -> Vec<u8> {
        Tcp { local_port, ..Default::default() }.bytes(&client_hello(host, 0))
    }

    fn reply_to(local_port: u16) -> Vec<u8> {
        Tcp { local_port, outbound: false, ..Default::default() }.bytes(&[0x16, 3, 3, 0, 90, 2, 0])
    }

    #[test]
    fn silence_teaches_a_name_only_while_another_site_answers() -> TestResult {
        let now = Instant::now();
        let later = now + Duration::from_secs(5);
        // An excluded site, a bypassed one and a plain one all prove it.
        for other in ["turkiye.gov.tr", "discord.com", "example.org"] {
            let mut engine = engine("{}")?;
            engine.process(true, &hello_from(1, "silent.net"), now);
            engine.process(true, &hello_from(2, "silent.net"), now);
            engine.process(true, &hello_from(3, other), now);
            assert!(engine.take_detected(later).is_empty(), "{other} has not answered");
            assert_eq!(engine.process(false, &reply_to(3), later), Verdict::Pass);
            let expected = Detected { domain: "silent.net".into(), sign: BlockSign::NoAnswer };
            assert_eq!(engine.take_detected(later), [expected], "{other}");
        }
        Ok(())
    }

    #[test]
    fn an_answer_clears_the_suspicion() -> TestResult {
        let mut engine = engine("{}")?;
        let now = Instant::now();
        for (port, host) in [(1, "fine.net"), (2, "fine.net"), (3, "example.org")] {
            engine.process(true, &hello_from(port, host), now);
        }
        for port in [2, 3] {
            engine.process(false, &reply_to(port), now);
        }
        assert!(engine.take_detected(now + Duration::from_secs(5)).is_empty());
        Ok(())
    }

    /// What the field test of Step 8.2a got wrong: one connection of Defender
    /// that was repeated. Windows' own services are excluded as well now.
    #[test]
    fn windows_services_are_never_learned() -> TestResult {
        let mut engine = engine("{}")?;
        let now = Instant::now();
        for host in ["wdcp.microsoft.com", "windowsupdate.com", "settings-win.data.microsoft.com", "www.msftconnecttest.com"] {
            for port in 1..=4 {
                engine.process(true, &hello_from(port, host), now);
            }
            engine.process(true, &hello_from(9, "example.org"), now);
            engine.process(false, &reply_to(9), now);
            cut_twice(&mut engine, host, now);
            assert!(engine.take_detected(now + Duration::from_secs(5)).is_empty(), "{host}");
        }
        Ok(())
    }

    #[test]
    fn a_local_server_is_neither_bypassed_nor_learned() -> TestResult {
        let mut engine = engine(r#"{"scopeMode":"all_except_excluded"}"#)?;
        let mut bytes = hello("discord.com");
        bytes[16..20].copy_from_slice(&[192, 168, 1, 1]);
        assert_eq!(engine.process(true, &bytes, Instant::now()), Verdict::Pass);
        assert_eq!(engine.counters(), Counters::default());
        Ok(())
    }

    #[test]
    fn http_is_mixed_only_where_the_profile_says_so() -> TestResult {
        let request = b"GET / HTTP/1.1\r\nHost: discord.com\r\n\r\n";
        let captured = Tcp { port: 80, ..Default::default() }.bytes(request);
        let sent = replaced(engine("{}")?.process(true, &captured, Instant::now()))?;
        assert_eq!(data(&sent)?, b"GET / HTTP/1.1\r\nhoSt: discord.com\r\n\r\n");
        let minimal = engine(r#"{"profile":"turkey_minimal"}"#)?.process(true, &captured, Instant::now());
        assert_eq!(minimal, Verdict::Pass);
        Ok(())
    }

    #[test]
    fn udp_is_touched_only_by_its_own_techniques_and_signatures() -> TestResult {
        let mut quic = vec![0u8; 1250];
        quic[..5].copy_from_slice(&[0xC1, 0, 0, 0, 1]);
        let mut discovery = [0u8; 74];
        discovery[..4].copy_from_slice(&[0, 1, 0, 70]);
        let now = Instant::now();
        for v6 in [false, true] {
            let mut plain = engine("{}")?;
            assert_eq!(plain.process(true, &udp_bytes(v6, 443, &quic), now), Verdict::Pass);
            assert_eq!(plain.process(true, &udp_bytes(v6, 50_001, &discovery), now), Verdict::Pass);

            let mut on = engine(r#"{"profile":"turkey_fake_ttl_low","quicDropMode":"all_443"}"#)?;
            assert_eq!(on.process(true, &udp_bytes(v6, 443, &quic), now), Verdict::Drop);
            assert_eq!(replaced(on.process(true, &udp_bytes(v6, 50_001, &discovery), now))?.len(), 3);
            let game: [(u16, &[u8]); 4] =
                [(27_015, &quic), (50_001, &quic), (50_001, &discovery[..60]), (27_015, &discovery)];
            for (port, payload) in game {
                assert_eq!(on.process(true, &udp_bytes(v6, port, payload), now), Verdict::Pass, "{port}");
            }
        }
        Ok(())
    }

    #[test]
    fn whatever_cannot_be_read_is_passed_on() -> TestResult {
        let mut engine = engine(r#"{"scopeMode":"all_except_excluded","quicDropMode":"all_443"}"#)?;
        let whole = hello("discord.com");
        let now = Instant::now();
        for len in 0..whole.len() {
            assert_eq!(engine.process(true, &whole[..len], now), Verdict::Pass);
        }
        let nameless = Tcp::default().bytes(&client_hello("", 0));
        let upload = Tcp { local_port: LOCAL_PORT + 1, ..Default::default() }.bytes(&[0x17; 900]);
        assert_eq!(engine.process(true, &nameless, now), Verdict::Pass);
        assert_eq!(engine.process(true, &upload, now), Verdict::Pass);
        Ok(())
    }
}
