//! `magnet:` links: validating and normalizing them. Pure.
//!
//! # Interface
//! - [`parse`] — one magnet (pasted by the user or listed in a catalog),
//!   normalized, or an error saying why not.
//! - [`parse_listed`] — the same for a link a catalog brought: trackers
//!   inside the user's own network are left out.
//!
//! - [`name_of`] — the name it gives its torrent.
//!
//! A normalized magnet keeps only the info hash (`xt=urn:btih:`, 40 hex
//! digits in lower case; a base32 hash is turned into them), a short name
//! (`dn`) and up to 10 `http(s)`/`udp` trackers (`tr`), so what is stored and
//! handed to the torrent client is small and predictable. Used by `catalog`
//! and `torrent`.

use std::net::IpAddr;

use reqwest::Url;

use super::error::{AppError, AppResult};
use super::{markup, net};

pub const MAX_MAGNET_BYTES: usize = 2_048;
const MAX_TRACKERS: usize = 10;
const MAX_TRACKER_BYTES: usize = 300;
const MAX_NAME_BYTES: usize = 300;

/// One magnet link, normalized.
pub fn parse(raw: &str) -> AppResult<String> {
    let raw = raw.trim();
    if !raw.get(..8).is_some_and(|p| p.eq_ignore_ascii_case("magnet:?")) {
        return Err(AppError::InvalidInput("Bu bir magnet bağlantısı değil (magnet:? ile başlamalı)".into()));
    }
    clean(raw).ok_or_else(|| AppError::InvalidInput("Magnet bağlantısında geçerli bir bilgi özeti (btih) yok".into()))
}

/// [`parse`] for a link somebody else wrote (a catalog): the torrent client
/// asks its trackers by itself, so none of them may name this computer or a
/// device in the user's network. A tracker the user pasted may.
pub fn parse_listed(raw: &str) -> AppResult<String> {
    let magnet = parse(raw)?;
    let kept: Vec<&str> = magnet.split('&').filter(|part| part.strip_prefix("tr=").is_none_or(names_public_host)).collect();
    Ok(kept.join("&"))
}

/// The name a link gives its torrent. Some catalogs copy it from a page with its `&amp;`s.
pub fn name_of(magnet: &str) -> Option<String> {
    let url = Url::parse(magnet).ok()?;
    url.query_pairs().find(|(key, _)| key == "dn").map(|(_, name)| markup::decode_entities(&name)).filter(|name| !name.trim().is_empty())
}

/// Whether tracker `value` names a public address, or a name that is not one
/// of this computer or the local network. What the name resolves to is not
/// looked up here.
fn names_public_host(value: &str) -> bool {
    let link = Url::parse(&format!("magnet:?tr={value}")).ok();
    let tracker = link.as_ref().and_then(|link| link.query_pairs().next()).map(|(_, tracker)| tracker.into_owned());
    // The host as the torrent client finds it: where it ends depends on the scheme.
    let Some(tracker) = tracker.and_then(|tracker| Url::parse(&tracker).ok()) else { return false };
    let Some(host) = tracker.host_str() else { return false };
    // Then read as one of `http` whatever the scheme: only then are the other
    // spellings of an IPv4 address (`0x7f.1`, `2130706433`) turned into the usual one.
    let Ok(url) = Url::parse(&format!("http://{host}")) else { return false };
    let Some(host) = url.host_str() else { return false };
    match host.trim_start_matches('[').trim_end_matches(']').parse::<IpAddr>() {
        Ok(ip) => net::is_public_ip(ip),
        Err(_) => {
            let name = host.trim_end_matches('.');
            name.contains('.') && ![".localhost", ".local"].iter().any(|end| name.ends_with(end))
        }
    }
}

fn clean(raw: &str) -> Option<String> {
    let raw = raw.trim_end_matches(['.', ',', ';', ')', ']']);
    if raw.len() > MAX_MAGNET_BYTES || raw.chars().any(char::is_control) {
        return None;
    }
    let query = raw.get("magnet:?".len()..)?;
    let (mut hash, mut name, mut trackers) = (None, None, Vec::new());
    for part in query.split('&') {
        let Some((key, value)) = part.split_once('=') else { continue };
        match key.to_ascii_lowercase().as_str() {
            "xt" if hash.is_none() => hash = value.to_ascii_lowercase().strip_prefix("urn:btih:").and_then(info_hash),
            "dn" if name.is_none() && value.len() <= MAX_NAME_BYTES => name = Some(value.to_owned()),
            "tr" if trackers.len() < MAX_TRACKERS && value.len() <= MAX_TRACKER_BYTES && tracker_scheme(value) => {
                trackers.push(value.to_owned());
            }
            _ => {}
        }
    }
    let mut magnet = format!("magnet:?xt=urn:btih:{}", hash?);
    if let Some(name) = name {
        magnet.push_str("&dn=");
        magnet.push_str(&name);
    }
    for tracker in trackers {
        magnet.push_str("&tr=");
        magnet.push_str(&tracker);
    }
    Some(magnet)
}

/// 40 hex digits as they are, or 32 base32 characters turned into those 40:
/// the torrent client reads base32 only in upper case, and what is stored is
/// then the hash it hands back itself.
fn info_hash(hash: &str) -> Option<String> {
    if hash.len() == 40 && hash.chars().all(|c| c.is_ascii_hexdigit()) {
        return Some(hash.to_owned());
    }
    (hash.len() == 32).then(|| from_base32(hash)).flatten()
}

/// Four characters of five bits are five hex digits. Lower case (the caller
/// has lowered it); anything outside the alphabet is no hash.
fn from_base32(hash: &str) -> Option<String> {
    let digits = hash.bytes().map(|b| match b {
        b'a'..=b'z' => Some(u32::from(b - b'a')),
        b'2'..=b'7' => Some(u32::from(b - b'2') + 26),
        _ => None,
    });
    let digits = digits.collect::<Option<Vec<u32>>>()?;
    Some(digits.chunks(4).map(|four| format!("{:05x}", four.iter().fold(0, |n, d| n << 5 | d))).collect())
}

fn tracker_scheme(value: &str) -> bool {
    let lower = value.to_ascii_lowercase();
    ["http://", "https://", "udp://"].iter().any(|s| lower.starts_with(s)) || ["http%3a", "https%3a", "udp%3a"].iter().any(|s| lower.starts_with(s))
}

#[cfg(test)]
mod tests {
    use super::*;

    const HASH: &str = "0123456789abcdef0123456789abcdef01234567";

    #[test]
    fn a_valid_magnet_is_normalized() -> AppResult<()> {
        let raw = format!("magnet:?xt=urn:btih:{HASH}&dn=Some%20Game&tr=udp%3A%2F%2Ft.test%3A80&tr=ftp://bad.test&x.pe=1.2.3.4:5");
        assert_eq!(parse(&raw)?, format!("magnet:?xt=urn:btih:{HASH}&dn=Some%20Game&tr=udp%3A%2F%2Ft.test%3A80"));
        Ok(())
    }

    #[test]
    fn broken_or_oversized_magnets_are_refused() {
        assert!(parse("magnet:?xt=urn:btih:xyz").is_err());
        assert!(parse("magnet:?xt=urn:sha1:0123456789abcdef0123456789abcdef01234567").is_err());
        assert!(parse(&format!("magnet:?xt=urn:btih:{HASH}&dn={}", "a".repeat(3_000))).is_err());
        assert!(parse("magnet:?xt=urn:btih:0123456789abcdef0123456789abcdef").is_err(), "32 hex digits are neither a hex nor a base32 hash");
        assert!(parse("magnet:?xt=urn:btih:abcdefgh1jklmnopqrstuvwxyz234567").is_err(), "1 and 8 are outside the base32 alphabet");
    }

    /// The torrent client reads base32 only in upper case, and the links of
    /// some catalogs carry no other kind.
    #[test]
    fn a_base32_hash_becomes_the_same_hash_in_hex() -> AppResult<()> {
        for (given, hex) in [
            ("abcdefghijklmnopqrstuvwxyz234567", "00443214c74254b635cf84653a56d7c675be77df"),
            ("GP3EESZBZLFNQUK4CTFJFMSNJNE3SZUZ", "33f6424b21cacad8515c14ca92b24d4b49b96699"),
            ("hmf3gifqk4owpibnadfnbyp4kqrqbeof", "3b0bb320b0571d67a02d00cad0e1fc54230091c5"),
        ] {
            assert_eq!(parse(&format!("magnet:?xt=urn:btih:{given}"))?, format!("magnet:?xt=urn:btih:{hex}"), "{given}");
        }
        Ok(())
    }

    #[test]
    fn a_pasted_magnet_is_checked_and_normalized() -> AppResult<()> {
        assert_eq!(parse(&format!("  MAGNET:?xt=urn:btih:{HASH}&dn=X&foo=bar  "))?, format!("magnet:?xt=urn:btih:{HASH}&dn=X"));
        assert!(matches!(parse("https://example.com/a.torrent"), Err(AppError::InvalidInput(_))));
        assert!(matches!(parse("magnet:?dn=only-a-name"), Err(AppError::InvalidInput(_))));
        assert!(matches!(parse(""), Err(AppError::InvalidInput(_))));
        Ok(())
    }

    #[test]
    fn a_listed_magnet_asks_no_tracker_inside_the_users_network() -> AppResult<()> {
        let plain = format!("magnet:?xt=urn:btih:{HASH}&dn=X");
        for tracker in [
            "http%3A%2F%2F192.168.1.1%2Fsome%2Fpath%3Fa%3Db",
            "http://127.0.0.1:8080/announce",
            "udp%3A%2F%2F10.0.0.5%3A6969",
            "udp://169.254.1.1:80",
            "http://[::1]/announce",
            "udp%3A%2F%2F%5Bfe80%3A%3A1%5D%3A80",
            "http://user@192.168.1.1/x",
            // Other spellings of 127.0.0.1.
            "udp://0x7f.1:80",
            "http%3A2130706433",
            "http%3A%2F%5C127.0.0.1%2Fx",
            "http://localhost./announce",
            "udp://app.localhost:80",
            "http://router/reboot",
            "http://nas.local:9000/x",
            "http%3A%2F%2F",
            // For `udp` a backslash belongs to the user name: these lead to 127.0.0.1.
            "udp%3A%2F%2Fevil.com%5C%40127.0.0.1%3A53",
            "udp%3A%2F%2Fevil.com%5C%400x7f.1%3A53",
            "udp%3A%2F%2Fevil.com%5C%40NAS.LOCAL%3A53",
        ] {
            let raw = format!("{plain}&tr={tracker}");
            assert_eq!(parse_listed(&raw)?, plain, "{tracker}");
        }
        let public = "&tr=udp%3A%2F%2Ftracker.test.org%3A1337%2Fannounce&tr=https://1.1.1.1/announce?passkey=ab&tr=udp://[2606:4700::1]:80";
        assert_eq!(parse_listed(&format!("{plain}&tr=http://10.0.0.1/x{public}"))?, format!("{plain}{public}"), "the others stay as they are");
        let own = format!("{plain}&tr=http://192.168.1.10:9000/announce");
        assert_eq!(parse(&own)?, own, "a pasted link keeps the user's own tracker");
        assert!(parse_listed("magnet:?dn=only-a-name").is_err());
        Ok(())
    }
}
