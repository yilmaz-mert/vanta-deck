//! Finds the server name in a TLS ClientHello. Reads only through
//! bounds-checked access: whatever bytes arrive, the answer is a value.

use std::ops::Range;

const RECORD_HEADER: usize = 5;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ClientHello {
    /// The name as sent (ASCII), and its bytes' place in the payload.
    Sni { host: String, range: Range<usize> },
    /// A ClientHello so far, but the payload ends before the server name:
    /// with post-quantum key shares it is larger than one TCP segment.
    Partial,
    /// A whole ClientHello that names no (usable) host.
    NoSni,
    /// Something else, or damaged.
    NotHello,
}

/// Why reading stopped.
enum Stop {
    /// The payload ended although the record goes on.
    Truncated,
    Malformed,
}

struct Reader<'a> {
    bytes: &'a [u8],
    at: usize,
    /// First position that no longer belongs to the enclosing structure.
    end: usize,
}

impl<'a> Reader<'a> {
    /// The end of a block of `len` bytes that starts here.
    fn block_end(&self, len: usize) -> Result<usize, Stop> {
        self.at.checked_add(len).filter(|end| *end <= self.end).ok_or(Stop::Malformed)
    }

    fn take(&mut self, len: usize) -> Result<&'a [u8], Stop> {
        let end = self.block_end(len)?;
        let taken = self.bytes.get(self.at..end).ok_or(Stop::Truncated)?;
        self.at = end;
        Ok(taken)
    }

    /// A big-endian number of `width` bytes.
    fn number(&mut self, width: usize) -> Result<usize, Stop> {
        Ok(self.take(width)?.iter().fold(0, |value, byte| (value << 8) | usize::from(*byte)))
    }

    /// Skips a block and the length in front of it. Landing past the end of a
    /// truncated payload is found by the next read.
    fn skip_block(&mut self, width: usize) -> Result<(), Stop> {
        let len = self.number(width)?;
        self.at = self.block_end(len)?;
        Ok(())
    }

    /// Reads a length and stays within that block from now on.
    fn enter_block(&mut self, width: usize) -> Result<(), Stop> {
        let len = self.number(width)?;
        self.end = self.block_end(len)?;
        Ok(())
    }
}

pub fn parse_client_hello(payload: &[u8]) -> ClientHello {
    match find_sni(payload) {
        Ok(Some((host, range))) => ClientHello::Sni { host, range },
        Ok(None) => ClientHello::NoSni,
        Err(Stop::Truncated) => ClientHello::Partial,
        Err(Stop::Malformed) => ClientHello::NotHello,
    }
}

fn find_sni(payload: &[u8]) -> Result<Option<(String, Range<usize>)>, Stop> {
    // Content type, version and message type must all be there: fewer bytes
    // are not worth waiting for.
    let &[0x16, 0x03, 0x01..=0x03, len_high, len_low, 0x01, ..] = payload else {
        return Err(Stop::Malformed);
    };
    let record_end = RECORD_HEADER + usize::from(u16::from_be_bytes([len_high, len_low]));
    let mut reader = Reader { bytes: payload, at: RECORD_HEADER + 1, end: record_end };
    // One ClientHello over several TLS *records* is refused here: browsers do not send it.
    reader.enter_block(3)?;
    reader.take(2 + 32)?; // version, random
    reader.skip_block(1)?; // session id
    reader.skip_block(2)?; // cipher suites
    reader.skip_block(1)?; // compression methods
    if reader.at == reader.end {
        return Ok(None);
    }
    reader.enter_block(2)?; // extensions
    while reader.at < reader.end {
        if reader.number(2)? != 0 {
            reader.skip_block(2)?;
            continue;
        }
        reader.enter_block(2)?; // server_name
        reader.enter_block(2)?; // the list; browsers send exactly one name
        if reader.number(1)? != 0 {
            return Ok(None);
        }
        let name_len = reader.number(2)?;
        let start = reader.at;
        let name = reader.take(name_len)?;
        let host = std::str::from_utf8(name).ok().filter(|host| !host.is_empty() && host.is_ascii());
        return Ok(host.map(|host| (host.to_owned(), start..start + name_len)));
    }
    Ok(None)
}

/// The server spoke TLS back: a ServerHello, or an alert. Either way the
/// connection was not swallowed on the way.
pub fn is_server_reply(payload: &[u8]) -> bool {
    matches!(payload, [0x16, 0x03, _, _, _, 0x02, ..] | [0x15, 0x03, ..])
}

#[cfg(test)]
mod tests {
    use super::super::testing::{TestResult, client_hello};
    use super::*;

    #[test]
    fn the_server_name_and_its_place_are_found() -> TestResult {
        for host in ["discord.com", "gateway.discord.gg", "a.b"] {
            for padding in [0, 40, 1216] {
                let payload = client_hello(host, padding);
                let ClientHello::Sni { host: found, range } = parse_client_hello(&payload) else {
                    return Err(format!("no SNI in a hello for {host}").into());
                };
                assert_eq!(found, host);
                assert_eq!(&payload[range], host.as_bytes());
            }
        }
        Ok(())
    }

    #[test]
    fn a_hello_cut_short_asks_for_more_and_a_short_prefix_is_nothing() -> TestResult {
        let payload = client_hello("discord.com", 100);
        let ClientHello::Sni { range, .. } = parse_client_hello(&payload) else {
            return Err("no SNI".into());
        };
        for len in 0..payload.len() {
            let expected = match len {
                0..6 => ClientHello::NotHello,
                _ if len < range.end => ClientHello::Partial,
                _ => ClientHello::Sni { host: "discord.com".into(), range: range.clone() },
            };
            assert_eq!(parse_client_hello(&payload[..len]), expected, "{len} bytes");
        }
        Ok(())
    }

    #[test]
    fn a_hello_without_a_name_has_none() {
        assert_eq!(parse_client_hello(&client_hello("", 0)), ClientHello::NoSni);
    }

    #[test]
    fn other_traffic_is_not_a_hello() {
        let others: [&[u8]; 4] =
            [b"GET / HTTP/1.1\r\n", &[0x17, 3, 3, 0, 5, 1, 2, 3], &[0x16, 3, 3, 0, 4, 2, 0, 0, 0], &[0x16, 2, 0, 0, 9, 1]];
        for payload in others {
            assert_eq!(parse_client_hello(payload), ClientHello::NotHello);
        }
    }

    #[test]
    fn no_damaged_byte_makes_it_panic_or_point_outside_the_payload() {
        let whole = client_hello("discord.com", 20);
        for at in 0..whole.len() {
            for value in [0x00, 0x01, 0x7F, 0xFF] {
                let mut payload = whole.clone();
                payload[at] = value;
                if let ClientHello::Sni { range, .. } = parse_client_hello(&payload) {
                    assert!(range.end <= payload.len());
                }
            }
        }
    }

    #[test]
    fn server_replies_are_told_from_data() {
        assert!(is_server_reply(&[0x16, 3, 3, 0, 90, 2, 0]));
        assert!(is_server_reply(&[0x15, 3, 3, 0, 2, 2, 40]));
        assert!(!is_server_reply(&[0x17, 3, 3, 0, 90, 2, 0]));
        assert!(!is_server_reply(&[0x16, 3, 3]));
    }
}
