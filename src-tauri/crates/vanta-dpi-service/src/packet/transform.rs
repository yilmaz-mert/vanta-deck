//! The bypass techniques, each a pure function: one captured packet in, the
//! packets to send instead out. `None` means the technique has nothing to do
//! here; the caller then sends the original.

use std::ops::Range;
use std::time::Duration;

use super::{Edit, TcpPacket, UdpPacket};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PacketKind {
    /// Meant for the DPI box only; the real server must never accept it.
    Fake,
    /// Real data. Together, these carry exactly the captured payload.
    Segment,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TransformedPacket {
    pub bytes: Vec<u8>,
    pub kind: PacketKind,
    /// Wait this long before sending it.
    pub delay: Duration,
}

impl TransformedPacket {
    fn new(bytes: Vec<u8>, kind: PacketKind) -> Self {
        Self { bytes, kind, delay: Duration::ZERO }
    }
}

/// How a fake is kept from the real server.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FakeDrop {
    /// Few enough hops that it dies between the ISP's DPI box and the server.
    pub ttl: Option<u8>,
    pub bad_checksum: bool,
}

/// Largest packet we build from a capture that was itself larger than a wire
/// packet (segmentation offload): the IPv6 minimum, so it fits every path.
const SAFE_PACKET: usize = 1280;
const ETHERNET_MTU: usize = 1500;

/// Cuts `payload` at `cut`, and further wherever a piece would be too large to
/// send. Pieces are `(offset, bytes)` in order.
fn pieces<'p>(packet: &TcpPacket, payload: &'p [u8], cut: Option<usize>) -> Vec<(usize, &'p [u8])> {
    let headers = packet.header_len();
    let limit = if headers + payload.len() > ETHERNET_MTU { SAFE_PACKET - headers } else { payload.len().max(1) };
    let (first, second) = payload.split_at_checked(cut.unwrap_or(0)).unwrap_or((payload, &[]));
    let mut pieces = Vec::new();
    let mut offset = 0;
    for chunk in first.chunks(limit).chain(second.chunks(limit)) {
        pieces.push((offset, chunk));
        offset += chunk.len();
    }
    pieces
}

fn segments(packet: &TcpPacket, payload: &[u8], cut: Option<usize>) -> Option<Vec<TransformedPacket>> {
    let pieces = pieces(packet, payload, cut);
    let last = pieces.len().checked_sub(1)?;
    pieces
        .into_iter()
        .enumerate()
        .map(|(index, (offset, bytes))| {
            let edit =
                Edit { seq_offset: u32::try_from(offset).ok()?, more_follows: index < last, ..Default::default() };
            Some(TransformedPacket::new(packet.build(bytes, edit)?, PacketKind::Segment))
        })
        .collect()
}

/// The captured packet itself, rebuilt: what follows a fake when there is
/// nothing to cut.
pub fn unchanged(packet: &TcpPacket) -> Option<Vec<TransformedPacket>> {
    segments(packet, packet.payload, None)
}

fn is_inside(packet: &TcpPacket, cut: usize) -> bool {
    cut > 0 && cut < packet.payload.len()
}

/// `TlsSplit`: two TCP segments instead of one, so neither holds the whole
/// server name.
pub fn tls_split(packet: &TcpPacket, cut: usize) -> Option<Vec<TransformedPacket>> {
    if !is_inside(packet, cut) {
        return None;
    }
    segments(packet, packet.payload, Some(cut))
}

/// `TlsDisorder`: the same segments, last one first. The server's TCP puts
/// them in order; a DPI box that does not reassemble never sees the name.
pub fn tls_disorder(packet: &TcpPacket, cut: usize) -> Option<Vec<TransformedPacket>> {
    let mut segments = tls_split(packet, cut)?;
    segments.reverse();
    Some(segments)
}

/// `TlsFake`: the captured bytes with a harmless host name of the same length,
/// at the same sequence number. A DPI box that keeps the first copy it sees
/// reads the wrong name; `drop` keeps the fake from the server.
pub fn tls_fake(packet: &TcpPacket, host: Range<usize>, drop: FakeDrop) -> Option<Vec<TransformedPacket>> {
    let mut payload = packet.payload.to_vec();
    mask_host(payload.get_mut(host)?);
    pieces(packet, &payload, None)
        .into_iter()
        .map(|(offset, bytes)| {
            let edit = Edit {
                seq_offset: u32::try_from(offset).ok()?,
                ttl: drop.ttl,
                bad_checksum: drop.bad_checksum,
                ..Default::default()
            };
            Some(TransformedPacket::new(packet.build(bytes, edit)?, PacketKind::Fake))
        })
        .collect()
}

/// Overwrites every label except the top-level one; dots stay, so it is still
/// a well-formed name of the same length.
fn mask_host(host: &mut [u8]) {
    let end = host.iter().rposition(|byte| *byte == b'.').unwrap_or(host.len());
    for (index, byte) in host.iter_mut().take(end).enumerate().filter(|(_, byte)| **byte != b'.') {
        *byte = if index % 2 == 0 { b'v' } else { b'0' };
    }
}

/// `HttpHostMix`: `Host` becomes `hoSt` (servers ignore the case, naive DPI
/// does not), and/or the request is cut near its start.
pub fn http_host_mix(
    packet: &TcpPacket,
    name: Range<usize>,
    mix: bool,
    cut: Option<usize>,
) -> Option<Vec<TransformedPacket>> {
    let cut = cut.filter(|cut| is_inside(packet, *cut));
    if !mix && cut.is_none() {
        return None;
    }
    let mut payload = packet.payload.to_vec();
    if mix {
        let name = payload.get_mut(name).filter(|name| name.len() == 4)?;
        name.copy_from_slice(b"hoSt");
    }
    segments(packet, &payload, cut)
}

/// `DiscordUdpVoice`: zero-filled datagrams that die on the way, then the real
/// one. The DPI box classifies the flow by the first packet it sees.
pub fn discord_udp_voice(packet: &UdpPacket, ttl: u8, repeats: u8) -> Option<Vec<TransformedPacket>> {
    let fake = TransformedPacket::new(packet.build(&[0; 64], Some(ttl))?, PacketKind::Fake);
    let mut packets = vec![fake; usize::from(repeats)];
    packets.push(TransformedPacket::new(packet.build(packet.payload, None)?, PacketKind::Segment));
    Some(packets)
}

#[cfg(test)]
mod tests {
    use super::super::Ip;
    use super::super::testing::*;
    use super::super::tls::{ClientHello, parse_client_hello};
    use super::*;

    fn sni(payload: &[u8]) -> Result<Range<usize>, String> {
        match parse_client_hello(payload) {
            ClientHello::Sni { range, .. } => Ok(range),
            other => Err(format!("no SNI: {other:?}")),
        }
    }

    /// What the server's TCP would deliver, whatever order the parts came in.
    fn reassemble(packets: &[TransformedPacket]) -> Result<Vec<u8>, String> {
        let mut parts = Vec::new();
        for packet in packets.iter().filter(|packet| packet.kind == PacketKind::Segment) {
            assert_wire_valid(&packet.bytes, true);
            let packet = tcp(&packet.bytes)?;
            parts.push((packet.tcp.sequence_number, packet.payload.to_vec()));
        }
        parts.sort_by_key(|(seq, _)| *seq);
        let mut next = SEQ;
        for (seq, payload) in &parts {
            assert_eq!(*seq, next, "a gap or an overlap");
            next += payload.len() as u32;
        }
        Ok(parts.into_iter().flat_map(|(_, payload)| payload).collect())
    }

    #[test]
    fn split_makes_two_valid_segments_with_half_a_name_each() -> TestResult {
        for v6 in [false, true] {
            let payload = client_hello("discord.com", 0);
            let range = sni(&payload)?;
            let cut = range.start + range.len() / 2;
            let captured = Tcp { v6, ..Default::default() }.bytes(&payload);
            let sent = tls_split(&tcp(&captured)?, cut).ok_or("no split")?;

            assert_eq!(sent.len(), 2);
            assert_eq!(reassemble(&sent)?, payload);
            let (first, second) = (tcp(&sent[0].bytes)?, tcp(&sent[1].bytes)?);
            assert_eq!(first.tcp.sequence_number, SEQ);
            assert_eq!(second.tcp.sequence_number, SEQ + cut as u32);
            assert!(!first.tcp.psh && second.tcp.psh);
            assert_eq!(first.tcp.options, second.tcp.options);
            for part in [first, second] {
                assert!(!part.payload.windows(11).any(|window| window == b"discord.com"));
            }
        }
        Ok(())
    }

    #[test]
    fn the_sequence_number_wraps_around() -> TestResult {
        let captured = Tcp { seq: u32::MAX - 1, ..Default::default() }.bytes(b"abcdef");
        let sent = tls_split(&tcp(&captured)?, 4).ok_or("no split")?;
        assert_eq!(tcp(&sent[1].bytes)?.tcp.sequence_number, 2);
        Ok(())
    }

    #[test]
    fn disorder_sends_the_last_part_first() -> TestResult {
        for v6 in [false, true] {
            let payload = client_hello("discord.com", 0);
            let captured = Tcp { v6, ..Default::default() }.bytes(&payload);
            let sent = tls_disorder(&tcp(&captured)?, 2).ok_or("no split")?;
            assert_eq!(tcp(&sent[0].bytes)?.tcp.sequence_number, SEQ + 2);
            assert_eq!(tcp(&sent[1].bytes)?.tcp.sequence_number, SEQ);
            assert_eq!(reassemble(&sent)?, payload);
        }
        Ok(())
    }

    #[test]
    fn a_fake_names_another_host_and_cannot_reach_the_server() -> TestResult {
        for v6 in [false, true] {
            let payload = client_hello("gateway.discord.gg", 0);
            let captured = Tcp { v6, ..Default::default() }.bytes(&payload);
            let packet = tcp(&captured)?;
            let range = sni(&payload)?;

            let low_ttl = tls_fake(&packet, range.clone(), FakeDrop { ttl: Some(5), bad_checksum: false });
            let bad_sum = tls_fake(&packet, range, FakeDrop { ttl: None, bad_checksum: true });
            for (fakes, ttl, checksum_valid) in [(low_ttl, 5, true), (bad_sum, if v6 { 64 } else { 128 }, false)] {
                let fakes = fakes.ok_or("no fake")?;
                assert_eq!(fakes.len(), 1);
                assert_eq!(fakes[0].kind, PacketKind::Fake);
                assert_wire_valid(&fakes[0].bytes, checksum_valid);
                let fake = tcp(&fakes[0].bytes)?;
                assert_eq!(fake.tcp.sequence_number, SEQ);
                let sent_ttl = match fake.ip {
                    Ip::V4(header) => header.time_to_live,
                    Ip::V6(header) => header.hop_limit,
                };
                assert_eq!(sent_ttl, ttl);
                let ClientHello::Sni { host, .. } = parse_client_hello(fake.payload) else {
                    return Err("the fake is not a ClientHello".into());
                };
                assert_eq!(host, "v0v0v0v.v0v0v0v.gg");
            }
        }
        Ok(())
    }

    #[test]
    fn a_capture_larger_than_the_wire_is_sent_in_pieces_that_fit() -> TestResult {
        let payload = client_hello("discord.com", 2500);
        let range = sni(&payload)?;
        let captured = Tcp::default().bytes(&payload);
        assert!(captured.len() > ETHERNET_MTU);
        let packet = tcp(&captured)?;
        let split = tls_split(&packet, range.start + 5).ok_or("no split")?;
        assert_eq!(reassemble(&split)?, payload);
        let fakes = tls_fake(&packet, range, FakeDrop { ttl: Some(5), bad_checksum: false }).ok_or("no fake")?;
        assert!(split.iter().chain(&fakes).all(|packet| packet.bytes.len() <= SAFE_PACKET));
        Ok(())
    }

    #[test]
    fn a_cut_outside_the_payload_is_no_split() -> TestResult {
        let captured = Tcp::default().bytes(b"abc");
        for cut in [0, 3, 4, usize::MAX] {
            assert_eq!(tls_split(&tcp(&captured)?, cut), None);
        }
        Ok(())
    }

    #[test]
    fn the_host_header_is_mixed_and_split_without_changing_its_length() -> TestResult {
        let request = b"GET / HTTP/1.1\r\nHost: discord.com\r\n\r\n";
        let mixed = b"GET / HTTP/1.1\r\nhoSt: discord.com\r\n\r\n";
        for v6 in [false, true] {
            let captured = Tcp { v6, port: 80, ..Default::default() }.bytes(request);
            let packet = tcp(&captured)?;
            let both = http_host_mix(&packet, 16..20, true, Some(2)).ok_or("nothing")?;
            assert_eq!(both.len(), 2);
            assert_eq!(tcp(&both[0].bytes)?.payload, b"GE");
            assert_eq!(reassemble(&both)?, mixed);
            assert_eq!(reassemble(&http_host_mix(&packet, 16..20, true, None).ok_or("nothing")?)?, mixed);
            assert_eq!(reassemble(&http_host_mix(&packet, 16..20, false, Some(2)).ok_or("nothing")?)?, request);
            assert_eq!(http_host_mix(&packet, 16..20, false, None), None);
        }
        Ok(())
    }

    #[test]
    fn voice_fakes_come_first_and_the_real_datagram_is_unchanged() -> TestResult {
        for v6 in [false, true] {
            let captured = udp_bytes(v6, 50_004, &[7; 74]);
            let sent = discord_udp_voice(&udp(&captured)?, 3, 2).ok_or("nothing")?;
            assert_eq!(sent.len(), 3);
            for fake in &sent[..2] {
                assert_eq!(fake.kind, PacketKind::Fake);
                assert_wire_valid(&fake.bytes, true);
                assert_eq!(udp(&fake.bytes)?.payload, [0; 64]);
            }
            assert_eq!(sent[2].bytes, captured);
        }
        Ok(())
    }
}
