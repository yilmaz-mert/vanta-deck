//! Finds the `Host:` header of a plain HTTP request.

use std::ops::Range;

const METHODS: [&[u8]; 4] = [b"GET ", b"POST ", b"HEAD ", b"CONNECT "];
const NAME: &[u8] = b"host:";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HostHeader {
    /// Without the port.
    pub host: String,
    /// The four letters `Host` in the payload.
    pub name: Range<usize>,
}

pub fn parse_host(payload: &[u8]) -> Option<HostHeader> {
    if !METHODS.iter().any(|method| payload.starts_with(method)) {
        return None;
    }
    let mut line_start = line_end(payload, 0)? + 2;
    loop {
        let end = line_end(payload, line_start)?;
        let line = payload.get(line_start..end)?;
        if line.is_empty() {
            return None; // end of the headers
        }
        if let Some((name, value)) = line.split_at_checked(NAME.len())
            && name.eq_ignore_ascii_case(NAME)
        {
            let value = std::str::from_utf8(value).ok()?.trim();
            let host = value.rsplit_once(':').map_or(value, |(host, _port)| host);
            return (!host.is_empty() && host.is_ascii())
                .then(|| HostHeader { host: host.to_owned(), name: line_start..line_start + NAME.len() - 1 });
        }
        line_start = end + 2;
    }
}

fn line_end(payload: &[u8], from: usize) -> Option<usize> {
    payload.get(from..)?.windows(2).position(|pair| pair == b"\r\n").map(|at| from + at)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_host_is_found_in_any_spelling_and_without_its_port() {
        for (request, host) in [
            ("GET / HTTP/1.1\r\nHost: discord.com\r\n\r\n", "discord.com"),
            ("POST /x HTTP/1.1\r\nAccept: */*\r\nhOST:discord.com:80\r\n\r\n", "discord.com"),
            ("HEAD / HTTP/1.1\r\nHost:  a.b  \r\n\r\n", "a.b"),
            ("CONNECT x:80 HTTP/1.1\r\nHost: x\r\n\r\n", "x"),
        ] {
            let found = parse_host(request.as_bytes());
            assert_eq!(found.as_ref().map(|found| found.host.as_str()), Some(host), "{request}");
            let name = found.map(|found| request[found.name].to_ascii_lowercase());
            assert_eq!(name.as_deref(), Some("host"));
        }
    }

    #[test]
    fn requests_without_a_complete_host_line_have_none() {
        for request in [
            "",
            "GET / HTTP/1.1",
            "GET / HTTP/1.1\r\n\r\n",
            "GET / HTTP/1.1\r\nHost: cut-o",
            "GET / HTTP/1.1\r\nX-Host: a.b\r\n\r\nHost: body\r\n",
            "GET / HTTP/1.1\r\nHost:\r\n\r\n",
            "PUT / HTTP/1.1\r\nHost: a.b\r\n\r\n",
        ] {
            assert_eq!(parse_host(request.as_bytes()), None, "{request:?}");
        }
    }
}
