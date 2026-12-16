//! What to do to a connection that should be bypassed: which of the
//! techniques in [`crate::packet::transform`] run, and how.

use std::ops::Range;
use std::time::Duration;

use serde::{Deserialize, Serialize};

use crate::packet::http::HostHeader;
use crate::packet::transform::{self, FakeDrop, TransformedPacket};
use crate::packet::{TcpPacket, UdpPacket};

/// A fake with more hops than this could reach a server near the user, which
/// would then read the fake instead of the real data.
const MAX_FAKE_TTL: u8 = 10;
const MAX_FAKE_DELAY_MS: u8 = 20;
const MAX_VOICE_REPEATS: u8 = 6;

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields, default)]
pub struct Strategy {
    pub tls_split: Option<TlsSplit>,
    pub tls_fake: Option<TlsFake>,
    pub http: Option<HttpHostMix>,
    pub quic_drop_mode: QuicDropMode,
    pub discord_udp_voice: Option<DiscordUdpVoice>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct TlsSplit {
    /// Bytes from the start of the ClientHello; missing = the middle of the
    /// server name.
    #[serde(default)]
    pub split_offset: Option<u16>,
    /// `TlsDisorder`: send the second part first.
    #[serde(default)]
    pub disorder: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct TlsFake {
    #[serde(default)]
    pub fake_ttl: Option<u8>,
    #[serde(default)]
    pub bad_checksum: bool,
    /// Pause between the fake and the real data.
    #[serde(default)]
    pub delay_ms: u8,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct HttpHostMix {
    #[serde(default)]
    pub mix_host: bool,
    #[serde(default)]
    pub split_offset: Option<u16>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct DiscordUdpVoice {
    pub fake_ttl: u8,
    pub repeats: u8,
}

impl DiscordUdpVoice {
    pub const USUAL: Self = Self { fake_ttl: 3, repeats: 2 };
}

/// The server name inside a QUIC Initial is encrypted, so there is no "only
/// these domains" mode to offer.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum QuicDropMode {
    #[default]
    None,
    /// Every QUIC handshake to UDP 443 is dropped; browsers fall back to TCP.
    #[serde(rename = "all_443")]
    All443,
}

/// Where the server name lies in the packet at hand. A ClientHello may span
/// two TCP segments, and the name may begin in the one already sent.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NamePlace {
    pub visible: Range<usize>,
    /// `None`: the middle was in the segment before.
    pub middle: Option<usize>,
    pub starts_hello: bool,
}

impl Strategy {
    pub fn validate(&self) -> Result<(), String> {
        if let Some(fake) = &self.tls_fake {
            match fake.fake_ttl {
                Some(ttl) => check("fakeTtl", ttl, 1, MAX_FAKE_TTL)?,
                None if !fake.bad_checksum => {
                    return Err("tlsFake için fakeTtl ya da badChecksum gerekli; yoksa sahte paket sunucuya ulaşır".into());
                }
                None => {}
            }
            check("delayMs", fake.delay_ms, 0, MAX_FAKE_DELAY_MS)?;
        }
        if let Some(voice) = &self.discord_udp_voice {
            check("discordUdpVoice.fakeTtl", voice.fake_ttl, 1, MAX_FAKE_TTL)?;
            check("discordUdpVoice.repeats", voice.repeats, 1, MAX_VOICE_REPEATS)?;
        }
        let offsets = [self.tls_split.as_ref().and_then(|s| s.split_offset), self.http.as_ref().and_then(|h| h.split_offset)];
        if offsets.contains(&Some(0)) {
            return Err("splitOffset en az 1 olmalı".into());
        }
        Ok(())
    }

    /// `None`: this strategy leaves the packet as it is.
    pub fn tls(&self, packet: &TcpPacket, name: &NamePlace) -> Option<Vec<TransformedPacket>> {
        let real = self.tls_split.as_ref().and_then(|split| {
            let cut = match split.split_offset {
                Some(offset) if name.starts_hello => usize::from(offset),
                _ => name.middle?,
            };
            if split.disorder { transform::tls_disorder(packet, cut) } else { transform::tls_split(packet, cut) }
        });
        let Some(fake) = &self.tls_fake else {
            return real;
        };
        let mut real = match real {
            Some(real) => real,
            None => transform::unchanged(packet)?,
        };
        if let Some(first) = real.first_mut() {
            first.delay = Duration::from_millis(fake.delay_ms.into());
        }
        let drop = FakeDrop { ttl: fake.fake_ttl, bad_checksum: fake.bad_checksum };
        let mut packets = transform::tls_fake(packet, name.visible.clone(), drop)?;
        packets.append(&mut real);
        Some(packets)
    }

    pub fn http(&self, packet: &TcpPacket, header: &HostHeader) -> Option<Vec<TransformedPacket>> {
        let http = self.http.as_ref()?;
        transform::http_host_mix(packet, header.name.clone(), http.mix_host, http.split_offset.map(usize::from))
    }

    pub fn voice(&self, packet: &UdpPacket) -> Option<Vec<TransformedPacket>> {
        let voice = self.discord_udp_voice.as_ref()?;
        transform::discord_udp_voice(packet, voice.fake_ttl, voice.repeats)
    }
}

fn check(name: &str, value: u8, min: u8, max: u8) -> Result<(), String> {
    if (min..=max).contains(&value) { Ok(()) } else { Err(format!("{name} {min}–{max} arasında olmalı ({value})")) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::packet::testing::{SEQ, Tcp, TestResult, client_hello, tcp};
    use crate::packet::transform::PacketKind::{Fake, Segment};

    fn kinds_and_offsets(packets: &[TransformedPacket]) -> Result<Vec<(transform::PacketKind, u32)>, String> {
        packets.iter().map(|packet| Ok((packet.kind, tcp(&packet.bytes)?.tcp.sequence_number - SEQ))).collect()
    }

    fn place() -> NamePlace {
        NamePlace { visible: 100..111, middle: Some(105), starts_hello: true }
    }

    #[test]
    fn the_fake_goes_first_then_the_parts_in_the_chosen_order() -> TestResult {
        let captured = Tcp::default().bytes(&client_hello("discord.com", 0));
        let packet = tcp(&captured)?;
        let mut strategy = Strategy {
            tls_split: Some(TlsSplit { split_offset: None, disorder: false }),
            tls_fake: Some(TlsFake { fake_ttl: Some(5), bad_checksum: false, delay_ms: 3 }),
            ..Default::default()
        };
        let sent = strategy.tls(&packet, &place()).ok_or("nothing")?;
        assert_eq!(kinds_and_offsets(&sent)?, [(Fake, 0), (Segment, 0), (Segment, 105)]);
        let delays: Vec<_> = sent.iter().map(|packet| packet.delay.as_millis()).collect();
        assert_eq!(delays, [0, 3, 0]);

        strategy.tls_split = Some(TlsSplit { split_offset: Some(2), disorder: true });
        let sent = strategy.tls(&packet, &place()).ok_or("nothing")?;
        assert_eq!(kinds_and_offsets(&sent)?, [(Fake, 0), (Segment, 2), (Segment, 0)]);
        Ok(())
    }

    #[test]
    fn a_name_that_was_already_cut_in_half_still_gets_its_fake() -> TestResult {
        let captured = Tcp::default().bytes(b"cord.com and the rest of the hello");
        let packet = tcp(&captured)?;
        let name = NamePlace { visible: 0..8, middle: None, starts_hello: false };
        let split = TlsSplit { split_offset: Some(2), disorder: false };
        let mut strategy = Strategy { tls_split: Some(split), ..Default::default() };
        assert_eq!(strategy.tls(&packet, &name), None);
        strategy.tls_fake = Some(TlsFake { fake_ttl: None, bad_checksum: true, delay_ms: 0 });
        let sent = strategy.tls(&packet, &name).ok_or("nothing")?;
        assert_eq!(kinds_and_offsets(&sent)?, [(Fake, 0), (Segment, 0)]);
        assert_eq!(sent[1].bytes, captured);
        Ok(())
    }

    #[test]
    fn a_fake_that_could_reach_the_server_is_not_a_valid_strategy() {
        let fake = |fake_ttl, bad_checksum| Strategy {
            tls_fake: Some(TlsFake { fake_ttl, bad_checksum, delay_ms: 0 }),
            ..Default::default()
        };
        assert!(fake(None, false).validate().is_err());
        assert!(fake(Some(64), false).validate().is_err());
        assert!(fake(Some(0), true).validate().is_err());
        assert!(fake(Some(5), false).validate().is_ok());
        assert!(fake(None, true).validate().is_ok());
    }
}
