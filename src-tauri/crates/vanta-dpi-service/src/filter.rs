//! The kernel-side filter. Whatever it does not match never leaves the kernel:
//! no copy, no wait. It is therefore as narrow as the strategy allows, and is
//! put together from fixed text and flags only, never from the config's words.
//!
//! What stays out on purpose: loopback, packets another WFP driver injected
//! (`impostor`: two such drivers would pass a packet back and forth for ever),
//! downloads (of inbound TLS only resets and the server's first answer are
//! read), application data that starts a segment, and every UDP port except
//! the exact packets named below.

use crate::config::Policy;
use crate::strategy::QuicDropMode;

pub const TLS_PORT: u16 = 443;
pub const HTTP_PORT: u16 = 80;

const QUIC_MIN_INITIAL: usize = 1200; // RFC 9000 §14.1
const VOICE_MIN_PORT: u16 = 50_000;
const VOICE_DISCOVERY_LEN: usize = 74;

/// Outbound TLS except segments that begin with an application data record.
/// The rest of a ClientHello begins with arbitrary bytes, so this is as narrow
/// as a stateless filter can be.
const TLS_OUT: &str =
    "(tcp.DstPort == 443 and tcp.PayloadLength > 0 and (tcp.Payload[0] != 0x17 or tcp.Payload16[1b] != 0x0303))";
/// `GET `, `POST`, `HEAD`, `CONN`.
const HTTP_OUT: &str = "(tcp.DstPort == 80 and (tcp.Payload32[0] == 0x47455420 or tcp.Payload32[0] == 0x504F5354 \
                        or tcp.Payload32[0] == 0x48454144 or tcp.Payload32[0] == 0x434F4E4E))";
/// A reset, an alert or a ServerHello.
const TLS_IN: &str = "(tcp.SrcPort == 443 and (tcp.Rst or tcp.Payload16[0] == 0x1503 \
                      or (tcp.Payload16[0] == 0x1603 and tcp.Payload[5] == 2)))";
/// QUIC v1 and v2 Initial packets.
const QUIC_OUT: &str = "(udp.DstPort == 443 and udp.PayloadLength >= 1200 and \
                        ((udp.Payload[0] >= 0xC0 and udp.Payload[0] <= 0xCF and udp.Payload32[1b] == 1) \
                        or (udp.Payload[0] >= 0xD0 and udp.Payload[0] <= 0xDF and udp.Payload32[1b] == 0x6B3343CF)))";
/// Discord's IP discovery request: 74 bytes, type 1, length 70.
const VOICE_OUT: &str = "(udp.DstPort >= 50000 and udp.PayloadLength == 74 and udp.Payload32[0] == 0x00010046)";

pub fn filter_for(policy: &Policy) -> String {
    let mut outbound = vec![TLS_OUT];
    if policy.strategy.http.is_some() {
        outbound.push(HTTP_OUT);
    }
    if policy.strategy.quic_drop_mode == QuicDropMode::All443 {
        outbound.push(QUIC_OUT);
    }
    if policy.strategy.discord_udp_voice.is_some() {
        outbound.push(VOICE_OUT);
    }
    let outbound = format!("(outbound and ({}))", outbound.join(" or "));
    let directions = if policy.auto_learn { format!("({outbound} or (inbound and {TLS_IN}))") } else { outbound };
    format!("!loopback and !impostor and {directions}")
}

/// The engine asks again what the filter already decided: it must not depend
/// on who captured the packet.
pub fn is_quic_initial(port: u16, payload: &[u8]) -> bool {
    port == TLS_PORT
        && payload.len() >= QUIC_MIN_INITIAL
        && matches!(payload, [0xC0..=0xCF, 0, 0, 0, 1, ..] | [0xD0..=0xDF, 0x6B, 0x33, 0x43, 0xCF, ..])
}

pub fn is_voice_discovery(port: u16, payload: &[u8]) -> bool {
    port >= VOICE_MIN_PORT && payload.len() == VOICE_DISCOVERY_LEN && payload.starts_with(&[0, 1, 0, 70])
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Config;
    use crate::error::DpiResult;

    fn filter(json: &str) -> DpiResult<String> {
        Ok(filter_for(&Config::parse(json.as_bytes())?.policy()?))
    }

    #[test]
    fn udp_is_captured_only_when_a_udp_technique_is_on() -> DpiResult<()> {
        for json in ["{}", r#"{"profile":"turkey_minimal"}"#, r#"{"profile":"turkey_disorder"}"#] {
            assert!(!filter(json)?.contains("udp"), "{json}");
        }
        let quic = filter(r#"{"quicDropMode":"all_443"}"#)?;
        assert!(quic.contains(QUIC_OUT) && !quic.contains(VOICE_OUT));
        let voice = filter(r#"{"profile":"turkey_fake_ttl_low"}"#)?;
        assert!(voice.contains(VOICE_OUT) && !voice.contains(QUIC_OUT));
        Ok(())
    }

    #[test]
    fn loopback_and_other_drivers_packets_are_always_left_out() -> DpiResult<()> {
        assert!(filter("{}")?.starts_with("!loopback and !impostor and ("));
        Ok(())
    }

    #[test]
    fn nothing_inbound_is_captured_without_the_detector_and_no_http_without_its_technique() -> DpiResult<()> {
        assert!(filter("{}")?.contains("inbound and"));
        let quiet = filter(r#"{"autoLearn":false,"profile":"turkey_minimal"}"#)?;
        assert!(!quiet.contains("inbound") && !quiet.contains("DstPort == 80"));
        Ok(())
    }

    #[test]
    fn game_traffic_is_neither_quic_nor_voice() {
        let mut initial = vec![0u8; 1200];
        initial[..5].copy_from_slice(&[0xC3, 0, 0, 0, 1]);
        assert!(is_quic_initial(443, &initial));
        assert!(!is_quic_initial(27_015, &initial));
        assert!(!is_quic_initial(443, &initial[..1199]));
        initial[0] = 0x43; // short header: an established connection
        assert!(!is_quic_initial(443, &initial));

        let mut discovery = [0u8; 74];
        discovery[..4].copy_from_slice(&[0, 1, 0, 70]);
        assert!(is_voice_discovery(50_004, &discovery));
        assert!(!is_voice_discovery(27_015, &discovery));
        assert!(!is_voice_discovery(50_004, &discovery[..73]));
        assert!(!is_voice_discovery(50_004, &[0u8; 74]));
    }
}
