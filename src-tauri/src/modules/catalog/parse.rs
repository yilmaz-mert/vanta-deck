//! Hydra-style game catalogs (JSON) → plain entries. Pure.
//!
//! The shape (as Hydra Launcher's download sources publish it):
//! `{ "name": string, "downloads": [{ "title", "fileSize", "uris": [..], "uploadDate" }] }`.
//! A row that is not an object, has no title, or has no usable link
//! (a valid `magnet:?xt=urn:btih:` or an `https://` address) is skipped and
//! counted; a document without a `downloads` list is not a catalog.

use serde::Deserialize;
use serde_json::Value;

use crate::core::error::{AppError, AppResult};
use crate::core::{magnet, net};

/// Rows kept from one source; the rest are counted as skipped.
pub const MAX_ENTRIES: usize = 100_000;
const MAX_TITLE_CHARS: usize = 300;
const MAX_NAME_CHARS: usize = 80;
pub const MAX_SIZE_CHARS: usize = 40;
const MAX_DATE_CHARS: usize = 40;
/// `https` links kept per row (mirrors, hosters).
pub const MAX_DIRECT_LINKS: usize = 8;
const MAX_LINK_CHARS: usize = 2_048;

#[derive(Debug, Clone, PartialEq)]
pub struct ParsedCatalog {
    /// The catalog's own name; empty when it has none.
    pub name: String,
    pub entries: Vec<ParsedEntry>,
    /// Rows left out (malformed, no title, no link, past [`MAX_ENTRIES`]).
    pub skipped: usize,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ParsedEntry {
    pub title: String,
    /// The size as the catalog wrote it (`"6.98 GB"`).
    pub file_size: Option<String>,
    /// That size in bytes, for sorting; `None` when it does not read as one.
    pub file_size_bytes: Option<u64>,
    /// The first valid magnet, normalized (`core::magnet`).
    pub magnet: Option<String>,
    /// The other links: `https` only, at most [`MAX_DIRECT_LINKS`].
    pub direct_uris: Vec<String>,
    pub upload_date: Option<String>,
    /// `upload_date` as Unix seconds (UTC).
    pub upload_ts: Option<i64>,
}

#[derive(Deserialize)]
struct RawCatalog {
    #[serde(default)]
    name: Option<Value>,
    #[serde(default)]
    downloads: Option<Vec<Row>>,
}

/// Any JSON value: a bad row must not sink the whole document.
#[derive(Deserialize)]
#[serde(untagged)]
enum Row {
    Entry(RawEntry),
    Other(serde::de::IgnoredAny),
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawEntry {
    #[serde(default)]
    title: Option<Value>,
    #[serde(default)]
    file_size: Option<Value>,
    #[serde(default)]
    uris: Option<Value>,
    #[serde(default)]
    upload_date: Option<Value>,
}

/// Reads a catalog document.
pub fn parse(bytes: &[u8]) -> AppResult<ParsedCatalog> {
    let raw: RawCatalog = serde_json::from_slice(bytes)
        .map_err(|_| AppError::InvalidInput("Bu adres geçerli bir JSON katalog döndürmedi".into()))?;
    let Some(rows) = raw.downloads else {
        return Err(AppError::InvalidInput("Bu JSON bir oyun kataloğu değil (\"downloads\" listesi yok)".into()));
    };
    let name = raw.name.as_ref().and_then(Value::as_str).map(|n| clip(&one_line(n), MAX_NAME_CHARS)).unwrap_or_default();
    let mut entries = Vec::new();
    let mut skipped = 0;
    for row in rows {
        match row {
            Row::Entry(entry) if entries.len() < MAX_ENTRIES => match read_entry(entry) {
                Some(entry) => entries.push(entry),
                None => skipped += 1,
            },
            _ => skipped += 1,
        }
    }
    Ok(ParsedCatalog { name, entries, skipped })
}

fn read_entry(raw: RawEntry) -> Option<ParsedEntry> {
    let title = title_of(raw.title.as_ref()?.as_str()?)?;
    let (magnet, direct_uris) = links(raw.uris.as_ref());
    if magnet.is_none() && direct_uris.is_empty() {
        return None;
    }
    let (file_size, file_size_bytes) = match &raw.file_size {
        Some(Value::String(text)) => {
            let text = clip(&one_line(text), MAX_SIZE_CHARS);
            let bytes = size_bytes(&text);
            ((!text.is_empty()).then_some(text), bytes)
        }
        Some(Value::Number(n)) => (None, n.as_u64()),
        _ => (None, None),
    };
    let (upload_date, upload_ts) = match &raw.upload_date {
        Some(Value::String(text)) => {
            let text = clip(text.trim(), MAX_DATE_CHARS);
            let ts = timestamp(&text);
            ((!text.is_empty()).then_some(text), ts)
        }
        Some(Value::Number(n)) => (None, n.as_i64().map(|t| if t > 100_000_000_000 { t / 1000 } else { t })),
        _ => (None, None),
    };
    Some(ParsedEntry { title, file_size, file_size_bytes, magnet, direct_uris, upload_date, upload_ts })
}

/// A title as it is stored; `None` when there is nothing to read in it.
pub fn title_of(text: &str) -> Option<String> {
    Some(clip(&one_line(text), MAX_TITLE_CHARS)).filter(|title| title.chars().any(char::is_alphanumeric))
}

/// The first valid magnet, and the `https` links (deduplicated, bounded).
fn links(uris: Option<&Value>) -> (Option<String>, Vec<String>) {
    let mut magnet_link = None;
    let mut direct: Vec<String> = Vec::new();
    let texts: Vec<&str> = match uris {
        Some(Value::Array(list)) => list.iter().filter_map(Value::as_str).collect(),
        Some(Value::String(one)) => vec![one.as_str()],
        _ => Vec::new(),
    };
    for text in texts {
        let text = text.trim();
        if text.len() > MAX_LINK_CHARS {
            continue;
        }
        if is_btih_magnet(text) {
            if magnet_link.is_none() {
                magnet_link = magnet::parse(text).ok();
            }
        } else if direct.len() < MAX_DIRECT_LINKS
            && let Ok(url) = net::parse_https_url(text)
        {
            let url = url.to_string();
            if !direct.contains(&url) {
                direct.push(url);
            }
        }
    }
    (magnet_link, direct)
}

/// `magnet:?xt=urn:btih:…` (the BitTorrent info-hash form only).
fn is_btih_magnet(text: &str) -> bool {
    text.get(..20).is_some_and(|p| p.eq_ignore_ascii_case("magnet:?xt=urn:btih:"))
}

pub fn one_line(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn clip(text: &str, max: usize) -> String {
    text.chars().take(max).collect()
}

/// `"6.98 GB"`, `"850 MB"`, `"1,2 TB"`, `"700KB"` → bytes (binary units, as
/// torrent clients count). `None` when no size reads out of the text.
pub fn size_bytes(text: &str) -> Option<u64> {
    let lower = text.to_ascii_lowercase();
    let start = lower.find(|c: char| c.is_ascii_digit())?;
    let rest = &lower[start..];
    let number_len = rest.find(|c: char| !(c.is_ascii_digit() || c == '.' || c == ',')).unwrap_or(rest.len());
    let (number, unit) = rest.split_at(number_len);
    let number = decimal(number)?;
    let unit = unit.trim_start();
    let unit: String = unit.chars().take_while(char::is_ascii_alphabetic).collect();
    let power = match unit.as_str() {
        "b" | "bytes" | "byte" => 0,
        "k" | "kb" | "kib" => 1,
        "m" | "mb" | "mib" => 2,
        "g" | "gb" | "gib" => 3,
        "t" | "tb" | "tib" => 4,
        _ => return None,
    };
    let bytes = number * 1024_f64.powi(power);
    (0.0..9.0e18).contains(&bytes).then(|| bytes.round() as u64)
}

/// `"1.5"`, `"1,5"` (decimal comma), `"1,234"` (thousands) → a number.
fn decimal(text: &str) -> Option<f64> {
    let text = text.trim_end_matches(['.', ',']);
    let normalized = match (text.find('.'), text.rfind(',')) {
        (Some(_), Some(_)) => text.replace(',', ""),
        (None, Some(comma)) if text.len() - comma - 1 == 3 => text.replace(',', ""),
        (None, Some(_)) => text.replace(',', "."),
        _ => text.to_owned(),
    };
    normalized.parse().ok()
}

/// An ISO-8601 date (`2024-05-12`, `2024-05-12T10:22:33.000Z`,
/// `2024-05-12 10:22:33+03:00`) as Unix seconds; `None` for anything else.
pub fn timestamp(text: &str) -> Option<i64> {
    let text = text.trim();
    let bytes = text.as_bytes();
    if bytes.len() < 10 || bytes[4] != b'-' || bytes[7] != b'-' {
        return None;
    }
    // `get` everywhere: a stray multi-byte character must end in `None`, not a panic.
    let year: i64 = digits(text.get(..4)?)?;
    let month: u32 = digits(text.get(5..7)?)?;
    let day: u32 = digits(text.get(8..10)?)?;
    if !(1970..=2200).contains(&year) || !(1..=12).contains(&month) || day == 0 || day > days_in_month(year, month) {
        return None;
    }
    let mut seconds = days_from_civil(year, month, day) * 86_400;
    let rest = text.get(10..)?;
    if rest.is_empty() {
        return Some(seconds);
    }
    let rest = rest.strip_prefix(['T', 't', ' '])?;
    if rest.get(2..3)? != ":" {
        return None;
    }
    let hour: i64 = digits(rest.get(..2)?)?;
    let minute: i64 = digits(rest.get(3..5)?)?;
    let mut tail = rest.get(5..)?;
    let mut second = 0;
    if let Some(after) = tail.strip_prefix(':') {
        second = digits(after.get(..2)?)?;
        tail = after.get(2..)?;
        if let Some(fraction) = tail.strip_prefix('.') {
            tail = fraction.trim_start_matches(|c: char| c.is_ascii_digit());
        }
    }
    if hour > 23 || minute > 59 || second > 60 {
        return None;
    }
    seconds += hour * 3600 + minute * 60 + second;
    let offset = match tail {
        "" | "Z" | "z" => 0,
        zone => {
            let sign = match zone.as_bytes().first()? {
                b'+' => 1,
                b'-' => -1,
                _ => return None,
            };
            let zone = zone.get(1..)?.replace(':', "");
            if zone.len() != 4 && zone.len() != 2 {
                return None;
            }
            let hours: i64 = digits(zone.get(..2)?)?;
            let minutes: i64 = if zone.len() == 4 { digits(zone.get(2..)?)? } else { 0 };
            if hours > 14 || minutes > 59 {
                return None;
            }
            sign * (hours * 3600 + minutes * 60)
        }
    };
    Some(seconds - offset)
}

fn digits<T: std::str::FromStr>(text: &str) -> Option<T> {
    if text.is_empty() || !text.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    text.parse().ok()
}

fn days_in_month(year: i64, month: u32) -> u32 {
    match month {
        2 if (year % 4 == 0 && year % 100 != 0) || year % 400 == 0 => 29,
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    }
}

/// Days since 1970-01-01 (Howard Hinnant's civil-from-days inverse).
fn days_from_civil(year: i64, month: u32, day: u32) -> i64 {
    let y = if month <= 2 { year - 1 } else { year };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let m = i64::from(month);
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + i64::from(day) - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

#[cfg(test)]
mod tests {
    use super::*;

    const HASH: &str = "0123456789abcdef0123456789abcdef01234567";

    fn magnet_of(name: &str) -> String {
        format!("magnet:?xt=urn:btih:{HASH}&dn={name}")
    }

    #[test]
    fn a_valid_catalog_reads_every_row() -> AppResult<()> {
        let doc = serde_json::json!({
            "name": "  Example   Repacks ",
            "downloads": [
                { "title": "Game One (v1.2, MULTi10) [Repack]", "fileSize": "6.98 GB", "uris": [magnet_of("one")], "uploadDate": "2024-05-12T10:22:33.000Z" },
                { "title": "Game Two", "fileSize": "850 MB", "uris": ["https://files.example.com/two"], "uploadDate": "2024-05-12" }
            ]
        });
        let parsed = parse(doc.to_string().as_bytes())?;
        assert_eq!(parsed.name, "Example Repacks");
        assert_eq!(parsed.skipped, 0);
        assert_eq!(parsed.entries.len(), 2);
        let one = &parsed.entries[0];
        assert_eq!(one.file_size.as_deref(), Some("6.98 GB"));
        assert_eq!(one.file_size_bytes, Some(7_494_717_932));
        assert!(one.magnet.as_deref().is_some_and(|m| m.contains(HASH)));
        assert_eq!(one.upload_ts, Some(1_715_509_353));
        let two = &parsed.entries[1];
        assert_eq!((two.magnet.as_deref(), two.direct_uris.as_slice()), (None, ["https://files.example.com/two".to_owned()].as_slice()));
        assert_eq!(two.upload_ts, Some(1_715_472_000));
        Ok(())
    }

    #[test]
    fn broken_and_linkless_rows_are_skipped_not_fatal() -> AppResult<()> {
        let doc = serde_json::json!({
            "downloads": [
                "not an object",
                42,
                { "fileSize": "1 GB", "uris": [magnet_of("x")] },
                { "title": "   ", "uris": [magnet_of("x")] },
                { "title": 7, "uris": [magnet_of("x")] },
                { "title": "No links", "uris": [] },
                { "title": "Only http and junk", "uris": ["http://plain.example.com/a", "ftp://x/y", "javascript:alert(1)", "https://127.0.0.1/x"] },
                { "title": "Bad magnet", "uris": ["magnet:?xt=urn:btih:nothex", "magnet:?dn=no-hash"] },
                { "title": "Keeps", "uris": [magnet_of("k")], "fileSize": null, "uploadDate": "yesterday" }
            ]
        });
        let parsed = parse(doc.to_string().as_bytes())?;
        assert_eq!(parsed.entries.len(), 1);
        assert_eq!(parsed.skipped, 8);
        let kept = &parsed.entries[0];
        assert_eq!(kept.title, "Keeps");
        assert_eq!((kept.file_size.as_deref(), kept.upload_date.as_deref(), kept.upload_ts), (None, Some("yesterday"), None));
        assert_eq!(parsed.name, "", "no name in the document");
        Ok(())
    }

    #[test]
    fn the_magnet_is_picked_out_of_many_links() -> AppResult<()> {
        let doc = serde_json::json!({ "downloads": [{
            "title": "Mixed",
            "uris": [
                "https://mirror-a.example.com/file",
                "magnet:?dn=first-without-btih",
                magnet_of("real"),
                "MAGNET:?XT=URN:BTIH:fedcba9876543210fedcba9876543210fedcba98",
                "https://mirror-a.example.com/file",
                "https://mirror-b.example.com/file"
            ]
        }]});
        let parsed = parse(doc.to_string().as_bytes())?;
        let entry = &parsed.entries[0];
        assert!(entry.magnet.as_deref().is_some_and(|m| m.contains(HASH)), "the first btih magnet wins: {:?}", entry.magnet);
        assert_eq!(entry.direct_uris, ["https://mirror-a.example.com/file", "https://mirror-b.example.com/file"], "deduplicated, magnets left out");
        Ok(())
    }

    #[test]
    fn documents_that_are_not_catalogs_are_refused() {
        assert!(parse(b"<rss></rss>").is_err());
        assert!(parse(br#"{"name":"x"}"#).is_err(), "no downloads list");
        assert!(parse(br#"[{"title":"x"}]"#).is_err());
        assert!(parse(br#"{"downloads":[]}"#).is_ok_and(|p| p.entries.is_empty()));
    }

    #[test]
    fn sizes_read_in_binary_units() {
        assert_eq!(size_bytes("850 MB"), Some(891_289_600));
        assert_eq!(size_bytes("1.2 TB"), Some(1_319_413_953_331));
        assert_eq!(size_bytes("1,2 GB"), Some(1_288_490_189));
        assert_eq!(size_bytes("700KB"), Some(716_800));
        assert_eq!(size_bytes("1,234 MB"), Some(1_293_942_784), "thousands separator");
        assert_eq!(size_bytes("from 47.4 GiB"), Some(50_895_362_458));
        assert_eq!(size_bytes("12 B"), Some(12));
        assert_eq!(size_bytes("N/A"), None);
        assert_eq!(size_bytes("6.98 parsecs"), None);
        assert_eq!(size_bytes(""), None);
    }

    #[test]
    fn iso_dates_become_unix_seconds() {
        assert_eq!(timestamp("1970-01-01"), Some(0));
        assert_eq!(timestamp("2024-02-29T00:00:00Z"), Some(1_709_164_800));
        assert_eq!(timestamp("2024-05-12T13:22:33+03:00"), Some(1_715_509_353));
        assert_eq!(timestamp("2024-05-12T10:22:33.123456Z"), Some(1_715_509_353));
        assert_eq!(timestamp("2024-05-12 10:22"), Some(1_715_509_320));
        assert_eq!(timestamp("2024-05-12T05:22:33-0500"), Some(1_715_509_353));
        for bad in ["2023-02-29", "2024-13-01", "12/05/2024", "2024-05-12T25:00:00Z", "2024-05-12Tnoon", "2024-05-12T10:22:33 PST", ""] {
            assert_eq!(timestamp(bad), None, "{bad}");
        }
    }
}
