//! Reading and rebuilding captured packets (they start at the IP header).
//! Anything unusual — fragments, IPv6 extension headers, a length that does
//! not add up — parses to `None`, and the caller sends the original on.

pub mod http;
pub mod tls;
pub mod transform;

use std::net::IpAddr;

use etherparse::{IpNumber, Ipv4Header, Ipv6Header, TcpHeader, UdpHeader};

#[derive(Debug, Clone)]
pub enum Ip {
    V4(Ipv4Header),
    V6(Ipv6Header),
}

impl Ip {
    pub fn source(&self) -> IpAddr {
        match self {
            Self::V4(header) => IpAddr::from(header.source),
            Self::V6(header) => IpAddr::from(header.source),
        }
    }

    pub fn destination(&self) -> IpAddr {
        match self {
            Self::V4(header) => IpAddr::from(header.destination),
            Self::V6(header) => IpAddr::from(header.destination),
        }
    }

    fn header_len(&self) -> usize {
        match self {
            Self::V4(header) => header.header_len(),
            Self::V6(header) => header.header_len(),
        }
    }

    /// The IP header for a packet of `body_len` bytes after it, with the hop
    /// limit replaced when asked; lengths and the IPv4 checksum are right.
    fn for_body(&self, body_len: usize, ttl: Option<u8>) -> Option<(Self, Vec<u8>)> {
        match self {
            Self::V4(header) => {
                let mut header = header.clone();
                header.set_payload_len(body_len).ok()?;
                header.time_to_live = ttl.unwrap_or(header.time_to_live);
                header.header_checksum = header.calc_header_checksum();
                let bytes = header.to_bytes().to_vec();
                Some((Self::V4(header), bytes))
            }
            Self::V6(header) => {
                let mut header = header.clone();
                header.set_payload_length(body_len).ok()?;
                header.hop_limit = ttl.unwrap_or(header.hop_limit);
                let bytes = header.to_bytes().to_vec();
                Some((Self::V6(header), bytes))
            }
        }
    }
}

#[derive(Debug, Clone)]
pub struct TcpPacket<'a> {
    pub ip: Ip,
    pub tcp: TcpHeader,
    pub payload: &'a [u8],
}

#[derive(Debug, Clone)]
pub struct UdpPacket<'a> {
    pub ip: Ip,
    pub udp: UdpHeader,
    pub payload: &'a [u8],
}

#[derive(Debug, Clone)]
pub enum Packet<'a> {
    Tcp(TcpPacket<'a>),
    Udp(UdpPacket<'a>),
}

pub fn parse(bytes: &[u8]) -> Option<Packet<'_>> {
    let (ip, protocol, body) = match bytes.first()? >> 4 {
        4 => {
            let (header, _) = Ipv4Header::from_slice(bytes).ok()?;
            if header.is_fragmenting_payload() {
                return None;
            }
            let body = bytes.get(header.header_len()..usize::from(header.total_len))?;
            let protocol = header.protocol;
            (Ip::V4(header), protocol, body)
        }
        6 => {
            let (header, rest) = Ipv6Header::from_slice(bytes).ok()?;
            let body = rest.get(..usize::from(header.payload_length))?;
            let protocol = header.next_header;
            (Ip::V6(header), protocol, body)
        }
        _ => return None,
    };
    match protocol {
        IpNumber::TCP => {
            let (tcp, payload) = TcpHeader::from_slice(body).ok()?;
            Some(Packet::Tcp(TcpPacket { ip, tcp, payload }))
        }
        IpNumber::UDP => {
            let (udp, payload) = UdpHeader::from_slice(body).ok()?;
            (usize::from(udp.length) == body.len()).then_some(Packet::Udp(UdpPacket { ip, udp, payload }))
        }
        _ => None,
    }
}

/// What differs from the captured packet when one is built from it.
#[derive(Debug, Clone, Copy, Default)]
pub struct Edit {
    /// Where this payload starts, counted from the captured packet's `seq`.
    pub seq_offset: u32,
    /// More data of the same captured packet follows: PSH and FIN belong to
    /// the last piece only.
    pub more_follows: bool,
    pub ttl: Option<u8>,
    /// A TCP checksum no receiver accepts.
    pub bad_checksum: bool,
}

impl TcpPacket<'_> {
    pub fn header_len(&self) -> usize {
        self.ip.header_len() + self.tcp.header_len()
    }

    /// `None` only when the payload cannot fit in one IP packet.
    pub fn build(&self, payload: &[u8], edit: Edit) -> Option<Vec<u8>> {
        let mut tcp = self.tcp.clone();
        tcp.sequence_number = tcp.sequence_number.wrapping_add(edit.seq_offset);
        if edit.more_follows {
            tcp.psh = false;
            tcp.fin = false;
        }
        let (ip, mut bytes) = self.ip.for_body(tcp.header_len() + payload.len(), edit.ttl)?;
        tcp.checksum = match &ip {
            Ip::V4(header) => tcp.calc_checksum_ipv4(header, payload).ok()?,
            Ip::V6(header) => tcp.calc_checksum_ipv6(header, payload).ok()?,
        };
        if edit.bad_checksum {
            // Not `+ 1`: 0xFFFF and 0x0000 are the same one's-complement value.
            tcp.checksum ^= 0x5555;
        }
        bytes.extend_from_slice(&tcp.to_bytes());
        bytes.extend_from_slice(payload);
        Some(bytes)
    }
}

impl UdpPacket<'_> {
    pub fn build(&self, payload: &[u8], ttl: Option<u8>) -> Option<Vec<u8>> {
        let length = UdpHeader::LEN + payload.len();
        let (ip, mut bytes) = self.ip.for_body(length, ttl)?;
        let mut udp = self.udp.clone();
        udp.length = u16::try_from(length).ok()?;
        udp.checksum = match &ip {
            Ip::V4(header) => udp.calc_checksum_ipv4(header, payload).ok()?,
            Ip::V6(header) => udp.calc_checksum_ipv6(header, payload).ok()?,
        };
        bytes.extend_from_slice(&udp.to_bytes());
        bytes.extend_from_slice(payload);
        Some(bytes)
    }
}

/// Addresses no ISP sits in front of: never bypassed, never learned.
pub fn is_local_address(address: IpAddr) -> bool {
    match address {
        IpAddr::V4(v4) => {
            let [a, b, ..] = v4.octets();
            v4.is_private()
                || v4.is_loopback()
                || v4.is_link_local()
                || v4.is_unspecified()
                || v4.is_broadcast()
                || v4.is_multicast()
                || (a == 100 && (64..128).contains(&b)) // carrier-grade NAT, also Tailscale
        }
        IpAddr::V6(v6) => match v6.to_ipv4_mapped() {
            Some(v4) => is_local_address(IpAddr::V4(v4)),
            None => {
                v6.is_loopback()
                    || v6.is_unspecified()
                    || v6.is_multicast()
                    || v6.is_unique_local()
                    || v6.is_unicast_link_local()
            }
        },
    }
}

#[cfg(test)]
pub(crate) mod testing {
    //! Synthetic packets, and the checks every built packet has to pass.

    use super::*;

    pub const LOCAL_PORT: u16 = 51_234;
    pub const SEQ: u32 = 1_000_000;

    pub type TestResult = Result<(), Box<dyn std::error::Error>>;

    /// A ClientHello laid out as browsers send it. `padding` bytes of key
    /// share come *before* the server name, as Chrome's shuffled order may
    /// put them.
    pub fn client_hello(host: &str, padding: usize) -> Vec<u8> {
        let mut extensions = Vec::new();
        let mut extension = |kind: u16, data: &[u8]| {
            extensions.extend_from_slice(&kind.to_be_bytes());
            extensions.extend_from_slice(&(data.len() as u16).to_be_bytes());
            extensions.extend_from_slice(data);
        };
        if padding > 0 {
            extension(0x0033, &vec![0xAB; padding]);
        }
        if !host.is_empty() {
            let mut name = ((host.len() + 3) as u16).to_be_bytes().to_vec();
            name.push(0);
            name.extend_from_slice(&(host.len() as u16).to_be_bytes());
            name.extend_from_slice(host.as_bytes());
            extension(0x0000, &name);
        }
        extension(0x002B, &[2, 3, 4]);

        let mut body = vec![3, 3];
        body.extend_from_slice(&[0x11; 32]);
        body.push(32);
        body.extend_from_slice(&[0x22; 32]);
        body.extend_from_slice(&[0, 4, 0x13, 0x01, 0x13, 0x02, 1, 0]);
        body.extend_from_slice(&(extensions.len() as u16).to_be_bytes());
        body.extend_from_slice(&extensions);

        let mut record = vec![0x16, 3, 1];
        record.extend_from_slice(&((body.len() + 4) as u16).to_be_bytes());
        record.push(1);
        record.extend_from_slice(&(body.len() as u32).to_be_bytes()[1..]);
        record.extend_from_slice(&body);
        record
    }

    fn ip(v6: bool, outbound: bool, protocol: IpNumber) -> Ip {
        if v6 {
            let (mut local, mut remote) = ([0u8; 16], [0u8; 16]);
            local[..2].copy_from_slice(&[0x2a, 0x02]);
            remote[..2].copy_from_slice(&[0x26, 0x06]);
            remote[15] = 1;
            let (source, destination) = if outbound { (local, remote) } else { (remote, local) };
            Ip::V6(Ipv6Header { next_header: protocol, hop_limit: 64, source, destination, ..Default::default() })
        } else {
            let (local, remote) = ([192, 168, 1, 20], [162, 159, 128, 233]);
            let (source, destination) = if outbound { (local, remote) } else { (remote, local) };
            Ip::V4(Ipv4Header {
                protocol,
                time_to_live: 128,
                dont_fragment: true,
                identification: 0x4242,
                source,
                destination,
                ..Default::default()
            })
        }
    }

    pub struct Tcp {
        pub v6: bool,
        pub outbound: bool,
        pub port: u16,
        pub local_port: u16,
        pub seq: u32,
        pub rst: bool,
    }

    impl Default for Tcp {
        fn default() -> Self {
            Self { v6: false, outbound: true, port: 443, local_port: LOCAL_PORT, seq: SEQ, rst: false }
        }
    }

    impl Tcp {
        pub fn bytes(&self, payload: &[u8]) -> Vec<u8> {
            let (source, destination) =
                if self.outbound { (self.local_port, self.port) } else { (self.port, self.local_port) };
            let mut tcp = TcpHeader::new(source, destination, self.seq, 64_000);
            tcp.ack = true;
            tcp.acknowledgment_number = 77;
            tcp.psh = !payload.is_empty();
            tcp.rst = self.rst;
            // Timestamps: options have to survive a rebuild.
            let _ = tcp.set_options_raw(&[1, 1, 8, 10, 0, 0, 0, 1, 0, 0, 0, 2]);
            let packet = TcpPacket { ip: ip(self.v6, self.outbound, IpNumber::TCP), tcp, payload };
            packet.build(payload, Edit::default()).unwrap_or_default()
        }
    }

    pub fn udp_bytes(v6: bool, port: u16, payload: &[u8]) -> Vec<u8> {
        let udp = UdpHeader { source_port: LOCAL_PORT, destination_port: port, length: 0, checksum: 0 };
        UdpPacket { ip: ip(v6, true, IpNumber::UDP), udp, payload }.build(payload, None).unwrap_or_default()
    }

    pub fn tcp(bytes: &[u8]) -> Result<TcpPacket<'_>, String> {
        match parse(bytes) {
            Some(Packet::Tcp(packet)) => Ok(packet),
            other => Err(format!("not a TCP packet: {other:?}")),
        }
    }

    pub fn udp(bytes: &[u8]) -> Result<UdpPacket<'_>, String> {
        match parse(bytes) {
            Some(Packet::Udp(packet)) => Ok(packet),
            other => Err(format!("not a UDP packet: {other:?}")),
        }
    }

    /// RFC 1071 written out here, so the checksums are not checked by the
    /// library that computed them. A correct sum folds to 0xFFFF.
    fn ones_complement(parts: &[&[u8]]) -> u32 {
        let all: Vec<u8> = parts.concat();
        let word = |pair: &[u8]| (u32::from(pair[0]) << 8) | u32::from(*pair.get(1).unwrap_or(&0));
        let mut sum: u32 = all.chunks(2).map(word).sum();
        while sum > 0xFFFF {
            sum = (sum & 0xFFFF) + (sum >> 16);
        }
        sum
    }

    /// IP lengths add up and every checksum is right — the TCP/UDP one only
    /// when it is meant to be.
    pub fn assert_wire_valid(bytes: &[u8], transport_checksum_valid: bool) {
        let (addresses, body, protocol) = if bytes[0] >> 4 == 4 {
            let header_len = usize::from(bytes[0] & 15) * 4;
            assert_eq!(usize::from(u16::from_be_bytes([bytes[2], bytes[3]])), bytes.len(), "IPv4 total length");
            assert_eq!(ones_complement(&[&bytes[..header_len]]), 0xFFFF, "IPv4 header checksum");
            (&bytes[12..20], &bytes[header_len..], bytes[9])
        } else {
            assert_eq!(usize::from(u16::from_be_bytes([bytes[4], bytes[5]])), bytes.len() - 40, "IPv6 payload length");
            (&bytes[8..40], &bytes[40..], bytes[6])
        };
        let length = (body.len() as u32).to_be_bytes();
        let sum = ones_complement(&[addresses, &length, &[0, 0, 0, protocol], body]);
        assert_eq!(sum == 0xFFFF, transport_checksum_valid, "TCP/UDP checksum");
    }
}

#[cfg(test)]
mod tests {
    use super::testing::*;
    use super::*;

    #[test]
    fn a_rebuilt_packet_is_byte_for_byte_the_captured_one() -> TestResult {
        for v6 in [false, true] {
            let original = Tcp { v6, ..Default::default() }.bytes(b"hello");
            assert_wire_valid(&original, true);
            let packet = tcp(&original)?;
            assert_eq!(packet.build(packet.payload, Edit::default()).as_deref(), Some(&original[..]));

            let original = udp_bytes(v6, 50_001, b"voice!!");
            assert_wire_valid(&original, true);
            let packet = udp(&original)?;
            assert_eq!(packet.build(packet.payload, None).as_deref(), Some(&original[..]));
        }
        Ok(())
    }

    #[test]
    fn damaged_packets_are_refused_at_every_length() {
        for v6 in [false, true] {
            let whole = Tcp { v6, ..Default::default() }.bytes(&client_hello("discord.com", 0));
            for len in 0..whole.len() {
                assert!(parse(&whole[..len]).is_none(), "{len} bytes");
            }
        }
        assert!(parse(&[0x00; 60]).is_none());
        assert!(parse(&[0xFF; 60]).is_none());
    }

    #[test]
    fn fragments_are_left_alone() {
        let mut bytes = Tcp::default().bytes(b"x");
        bytes[6] |= 0x20; // more fragments
        assert!(parse(&bytes).is_none());
    }

    #[test]
    fn bytes_after_the_ip_length_are_not_payload() -> TestResult {
        let mut bytes = Tcp::default().bytes(b"abc");
        bytes.extend_from_slice(&[0; 6]);
        assert_eq!(tcp(&bytes)?.payload, b"abc");
        Ok(())
    }

    #[test]
    fn local_addresses_are_recognised() -> TestResult {
        let local = ["192.168.1.1", "10.0.0.1", "127.0.0.1", "169.254.1.1", "100.64.0.1", "::1", "fe80::1", "fd00::1", "::ffff:10.0.0.1"];
        for address in local {
            assert!(is_local_address(address.parse()?), "{address}");
        }
        for address in ["162.159.128.233", "100.128.0.1", "2606:4700::1"] {
            assert!(!is_local_address(address.parse()?), "{address}");
        }
        Ok(())
    }
}
