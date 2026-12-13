//! `magnet:` links: finding, validating and normalizing them. Pure.
//!
//! # Interface
//! - [`find`] — the first valid magnet in some texts (feed HTML, link targets).
//! - [`parse`] — one magnet the user pasted, or an error saying why not.
//! - [`strip`] — a text with every magnet removed (summaries never show one).
//!
//! A normalized magnet keeps only the info hash (`xt=urn:btih:`, 40 hex or 32
//! base32 characters), a short name (`dn`) and up to 10 `http(s)`/`udp`
//! trackers (`tr`), so what is stored and handed to the torrent client is
//! small and predictable. Used by `feeds` and `torrent`.

use std::sync::LazyLock;

use regex::Regex;

use super::error::{AppError, AppResult};

const MAX_MAGNET_BYTES: usize = 2_048;
const MAX_TRACKERS: usize = 10;
const MAX_TRACKER_BYTES: usize = 300;
const MAX_NAME_BYTES: usize = 300;

static MAGNET: LazyLock<Option<Regex>> = LazyLock::new(|| Regex::new(r#"(?i)magnet:\?[^\s"'<>]+"#).ok());

/// `text` without any `magnet:` link.
pub fn strip(text: &str) -> String {
    match MAGNET.as_ref() {
        Some(found) => found.replace_all(text, "").into_owned(),
        None => text.to_owned(),
    }
}

/// One magnet link as the user pasted it.
pub fn parse(raw: &str) -> AppResult<String> {
    let raw = raw.trim();
    if !raw.get(..8).is_some_and(|p| p.eq_ignore_ascii_case("magnet:?")) {
        return Err(AppError::InvalidInput("Bu bir magnet bağlantısı değil (magnet:? ile başlamalı)".into()));
    }
    clean(raw).ok_or_else(|| AppError::InvalidInput("Magnet bağlantısında geçerli bir bilgi özeti (btih) yok".into()))
}

/// The first valid magnet link in `texts` (HTML, plain text or link targets),
/// normalized: only the info hash, a short name and a few tracker addresses
/// survive, so what is stored and later handed to the torrent client is small
/// and predictable.
pub fn find<'a>(texts: impl IntoIterator<Item = &'a str>) -> Option<String> {
    let found = MAGNET.as_ref()?;
    texts.into_iter().find_map(|text| {
        let text = text.replace("&amp;", "&");
        found.find_iter(&text).find_map(|m| clean(m.as_str()))
    })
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

/// 40 hex digits, or 32 base32 characters (kept in lowercase).
fn info_hash(hash: &str) -> Option<String> {
    let hex = hash.len() == 40 && hash.chars().all(|c| c.is_ascii_hexdigit());
    let base32 = hash.len() == 32 && hash.chars().all(|c| matches!(c, 'a'..='z' | '2'..='7'));
    (hex || base32).then(|| hash.to_owned())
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
    fn a_valid_magnet_is_normalized() {
        let html = format!(
            r#"<a href="magnet:?xt=urn:btih:{HASH}&amp;dn=Some%20Game&amp;tr=udp%3A%2F%2Ft.test%3A80&amp;tr=ftp://bad.test&amp;x.pe=1.2.3.4:5">get</a>"#
        );
        assert_eq!(
            find([html.as_str()]).as_deref(),
            Some(format!("magnet:?xt=urn:btih:{HASH}&dn=Some%20Game&tr=udp%3A%2F%2Ft.test%3A80").as_str())
        );
    }

    #[test]
    fn broken_or_oversized_magnets_are_ignored() {
        assert_eq!(find(["magnet:?xt=urn:btih:xyz"]), None);
        assert_eq!(find(["magnet:?dn=No+hash"]), None);
        assert_eq!(find(["magnet:?xt=urn:sha1:0123456789abcdef0123456789abcdef01234567"]), None);
        let huge = format!("magnet:?xt=urn:btih:{HASH}&dn={}", "a".repeat(3_000));
        assert_eq!(find([huge.as_str()]), None);
        // Base32 hashes are accepted.
        let base32 = "magnet:?xt=urn:btih:abcdefghijklmnopqrstuvwxyz234567";
        assert!(find([base32]).is_some());
        // The first text with a good magnet wins.
        assert!(find(["nothing", &format!("magnet:?xt=urn:btih:{HASH}")]).is_some());
    }

    #[test]
    fn strip_removes_every_magnet() {
        let line = format!("Download: magnet:?xt=urn:btih:{HASH}&dn=Game and more");
        assert_eq!(strip(&line), "Download:  and more");
        assert_eq!(strip("plain text"), "plain text");
    }

    #[test]
    fn a_pasted_magnet_is_checked_and_normalized() -> AppResult<()> {
        assert_eq!(parse(&format!("  MAGNET:?xt=urn:btih:{HASH}&dn=X&foo=bar  "))?, format!("magnet:?xt=urn:btih:{HASH}&dn=X"));
        assert!(matches!(parse("https://example.com/a.torrent"), Err(AppError::InvalidInput(_))));
        assert!(matches!(parse("magnet:?dn=only-a-name"), Err(AppError::InvalidInput(_))));
        assert!(matches!(parse(""), Err(AppError::InvalidInput(_))));
        Ok(())
    }
}
