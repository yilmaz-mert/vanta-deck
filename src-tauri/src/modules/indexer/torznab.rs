//! Torznab answers (RSS with `torznab:attr`) → plain values. Pure.
//!
//! Only what a result row and its download need is kept. A result offers a
//! magnet (from `magneturl`, a `magnet:` link or `infohash`) and/or an
//! `http(s)` download link; one with neither is dropped. Magnets go through
//! `core::magnet::parse`. `quick-xml` expands no external entities.

use quick_xml::Reader;
use quick_xml::XmlVersion;
use quick_xml::events::{BytesStart, Event};

use crate::core::error::{AppError, AppResult};
use crate::core::magnet;

pub const MAX_RESULTS: usize = 100;
const MAX_TITLE_CHARS: usize = 300;
const MAX_NAME_CHARS: usize = 60;
const MAX_CATEGORIES: usize = 100;
const MAX_ERROR_CHARS: usize = 200;

/// One search result, as the indexer described it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Found {
    pub title: String,
    pub size: Option<u64>,
    pub seeders: Option<u32>,
    pub peers: Option<u32>,
    pub published_at: Option<i64>,
    pub category: Option<u32>,
    pub indexer: Option<String>,
    /// A checked, normalized magnet.
    pub magnet: Option<String>,
    /// An `http(s)` `.torrent` link (usually on the indexer, with its key).
    pub link: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Caps {
    pub server: Option<String>,
    /// Top-level categories `(id, name)`.
    pub categories: Vec<(u32, String)>,
}

/// Text is not trimmed by the reader: it would also eat the spaces around an
/// entity (`Game &amp; Tools`). Field text is trimmed once it is complete.
fn reader(xml: &str) -> Reader<&[u8]> {
    Reader::from_str(xml)
}

fn unreadable() -> AppError {
    AppError::Remote("İndeksleyicinin yanıtı okunamadı (Torznab değil ya da bozuk)".into())
}

fn attr(e: &BytesStart, name: &str) -> Option<String> {
    e.attributes()
        .flatten()
        .find(|a| a.key.as_ref() == name)
        .and_then(|a| a.normalized_value(XmlVersion::Implicit1_0).ok())
        .map(|v| v.trim().to_owned())
        .filter(|v| !v.is_empty())
}

fn short(text: &str, max: usize) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(max).collect()
}

/// `<error code="100" description="…"/>`: the indexer refused the request.
fn error_of(e: &BytesStart) -> AppError {
    if attr(e, "code").as_deref() == Some("100") {
        return AppError::Remote("İndeksleyici API anahtarını reddetti".into());
    }
    let what = attr(e, "description").map(|d| short(&d, MAX_ERROR_CHARS)).unwrap_or_default();
    AppError::Remote(format!("İndeksleyici hata verdi: {what}").trim_end_matches([':', ' ']).to_owned())
}

pub fn parse_caps(xml: &str) -> AppResult<Caps> {
    let mut reader = reader(xml);
    let mut caps = Caps::default();
    let mut saw_caps = false;
    loop {
        match reader.read_event().map_err(|_| unreadable())? {
            Event::Eof => break,
            Event::Start(e) | Event::Empty(e) => match e.local_name().as_ref() {
                "error" => return Err(error_of(&e)),
                "caps" => saw_caps = true,
                "server" => caps.server = attr(&e, "title").map(|t| short(&t, MAX_NAME_CHARS)),
                "category" if caps.categories.len() < MAX_CATEGORIES => {
                    if let (Some(id), Some(name)) = (attr(&e, "id").and_then(|i| i.parse().ok()), attr(&e, "name")) {
                        caps.categories.push((id, short(&name, MAX_NAME_CHARS)));
                    }
                }
                _ => {}
            },
            _ => {}
        }
    }
    if saw_caps { Ok(caps) } else { Err(unreadable()) }
}

/// An `<item>` while it is read.
#[derive(Default)]
struct Draft {
    title: String,
    link: Option<String>,
    pub_date: Option<String>,
    size: Option<String>,
    indexer: Option<String>,
    category: Option<String>,
    enclosure: Option<String>,
    enclosure_len: Option<String>,
    magnet_url: Option<String>,
    info_hash: Option<String>,
    seeders: Option<String>,
    peers: Option<String>,
    attr_size: Option<String>,
    attr_category: Option<String>,
}

impl Draft {
    fn tag(&mut self, e: &BytesStart) {
        match e.local_name().as_ref() {
            "enclosure" => {
                self.enclosure = attr(e, "url");
                self.enclosure_len = attr(e, "length");
            }
            "attr" => {
                let value = attr(e, "value");
                let slot = match attr(e, "name").as_deref() {
                    Some("magneturl") => &mut self.magnet_url,
                    Some("infohash") => &mut self.info_hash,
                    Some("seeders") => &mut self.seeders,
                    Some("peers") => &mut self.peers,
                    Some("size") => &mut self.attr_size,
                    // The first category is the most specific one indexers send.
                    Some("category") if self.attr_category.is_none() => &mut self.attr_category,
                    _ => return,
                };
                *slot = value;
            }
            _ => {}
        }
    }

    fn text(&mut self, field: &str, text: String) {
        let slot = match field {
            "title" => {
                self.title = text;
                return;
            }
            "link" => &mut self.link,
            "pubDate" => &mut self.pub_date,
            "size" => &mut self.size,
            "jackettindexer" | "prowlarrindexer" => &mut self.indexer,
            "category" if self.category.is_none() => &mut self.category,
            _ => return,
        };
        *slot = Some(text);
    }

    fn finish(self) -> Option<Found> {
        let title = short(&self.title, MAX_TITLE_CHARS);
        if title.is_empty() {
            return None;
        }
        let is_magnet = |s: &&String| s.get(..7).is_some_and(|p| p.eq_ignore_ascii_case("magnet:"));
        let from_hash = self
            .info_hash
            .as_deref()
            .filter(|h| h.len() == 40 && h.bytes().all(|b| b.is_ascii_hexdigit()))
            .map(|h| format!("magnet:?xt=urn:btih:{h}"));
        let magnet = [self.magnet_url.as_ref(), self.link.as_ref(), self.enclosure.as_ref()]
            .into_iter()
            .flatten()
            .filter(is_magnet)
            .chain(from_hash.as_ref())
            .find_map(|m| magnet::parse(m).ok());
        let is_http = |s: &&String| {
            let lower = s.to_ascii_lowercase();
            lower.starts_with("https://") || lower.starts_with("http://")
        };
        let link = [self.enclosure.as_ref(), self.link.as_ref()].into_iter().flatten().find(is_http).cloned();
        if magnet.is_none() && link.is_none() {
            return None;
        }
        fn number<T: std::str::FromStr>(s: &Option<String>) -> Option<T> {
            s.as_deref().and_then(|v| v.trim().parse().ok())
        }
        Some(Found {
            title,
            size: number(&self.attr_size).or(number(&self.enclosure_len)).or(number(&self.size)),
            seeders: number(&self.seeders),
            peers: number(&self.peers),
            published_at: self
                .pub_date
                .as_deref()
                .and_then(|d| chrono::DateTime::parse_from_rfc2822(d.trim()).ok())
                .map(|d| d.timestamp()),
            category: number(&self.attr_category).or(number(&self.category)),
            indexer: self.indexer.map(|i| short(&i, MAX_NAME_CHARS)).filter(|i| !i.is_empty()),
            magnet,
            link,
        })
    }
}

pub fn parse_search(xml: &str) -> AppResult<Vec<Found>> {
    let mut reader = reader(xml);
    let mut found = Vec::new();
    let mut item: Option<Draft> = None;
    let mut field: Option<String> = None;
    let mut text = String::new();
    let mut saw_rss = false;
    loop {
        match reader.read_event().map_err(|_| unreadable())? {
            Event::Eof => break,
            Event::Empty(e) => match (e.local_name().as_ref(), item.as_mut()) {
                ("error", _) => return Err(error_of(&e)),
                (_, Some(draft)) => draft.tag(&e),
                _ => {}
            },
            Event::Start(e) => {
                let name = e.local_name().as_ref().to_owned();
                match (name.as_str(), item.as_mut()) {
                    ("error", _) => return Err(error_of(&e)),
                    ("rss" | "channel", _) => saw_rss = true,
                    ("item", None) => item = Some(Draft::default()),
                    (_, Some(draft)) => {
                        draft.tag(&e);
                        field = Some(name);
                        text.clear();
                    }
                    _ => {}
                }
            }
            Event::Text(t) if field.is_some() => text.push_str(&t.xml10_content()),
            Event::CData(c) if field.is_some() => text.push_str(&c.into_inner()),
            Event::GeneralRef(r) if field.is_some() => {
                if let Ok(resolved) = quick_xml::escape::unescape(&format!("&{};", r.xml10_content())) {
                    text.push_str(&resolved);
                }
            }
            Event::End(e) => {
                let name = e.local_name();
                if name.as_ref() == "item" {
                    field = None;
                    if let Some(result) = item.take().and_then(Draft::finish) {
                        found.push(result);
                        if found.len() == MAX_RESULTS {
                            break;
                        }
                    }
                } else if field.as_deref() == Some(name.as_ref()) {
                    if let Some(draft) = item.as_mut() {
                        draft.text(name.as_ref(), text.trim().to_owned());
                    }
                    field = None;
                }
            }
            _ => {}
        }
    }
    if saw_rss { Ok(found) } else { Err(unreadable()) }
}

#[cfg(test)]
mod tests {
    use super::*;

    const HASH: &str = "0123456789abcdef0123456789abcdef01234567";

    fn search(items: &str) -> String {
        format!(
            r#"<?xml version="1.0" encoding="UTF-8"?>
<rss version="2.0" xmlns:torznab="http://torznab.com/schemas/2015/feed"><channel><title>Synthetic</title>{items}</channel></rss>"#
        )
    }

    #[test]
    fn caps_give_the_server_and_top_level_categories() -> AppResult<()> {
        let caps = parse_caps(
            r#"<caps><server title="Test Indexer" version="1"/><searching><search available="yes"/></searching>
            <categories><category id="2000" name="Movies"><subcat id="2010" name="Foreign"/></category><category id="4000" name="PC"/></categories></caps>"#,
        )?;
        assert_eq!(caps.server.as_deref(), Some("Test Indexer"));
        assert_eq!(caps.categories, [(2000, "Movies".to_owned()), (4000, "PC".to_owned())]);
        Ok(())
    }

    #[test]
    fn a_result_keeps_its_numbers_and_prefers_a_magnet() -> AppResult<()> {
        let xml = search(&format!(
            r#"<item><title>Synthetic  Game &amp; Tools v1.0</title><guid>1</guid>
            <link>http://localhost:9696/1/download?id=1&amp;apikey=K</link>
            <pubDate>Sat, 12 Dec 2026 10:00:00 +0000</pubDate><size>999</size>
            <enclosure url="http://localhost:9696/1/download?id=1&amp;apikey=K" length="1234" type="application/x-bittorrent"/>
            <prowlarrindexer id="3">Synthetic Tracker</prowlarrindexer>
            <torznab:attr name="category" value="4000"/><torznab:attr name="category" value="100010"/>
            <torznab:attr name="seeders" value="42"/><torznab:attr name="peers" value="50"/>
            <torznab:attr name="magneturl" value="magnet:?xt=urn:btih:{HASH}&amp;dn=x"/></item>"#
        ));
        let found = parse_search(&xml)?;
        assert_eq!(found.len(), 1);
        let r = &found[0];
        assert_eq!(r.title, "Synthetic Game & Tools v1.0");
        assert_eq!((r.size, r.seeders, r.peers, r.category), (Some(1234), Some(42), Some(50), Some(4000)));
        assert_eq!(r.published_at, Some(1_797_069_600));
        assert_eq!(r.indexer.as_deref(), Some("Synthetic Tracker"));
        assert!(r.magnet.as_deref().is_some_and(|m| m.starts_with("magnet:?xt=urn:btih:") && m.contains(HASH)));
        assert_eq!(r.link.as_deref(), Some("http://localhost:9696/1/download?id=1&apikey=K"));
        Ok(())
    }

    #[test]
    fn an_info_hash_alone_becomes_a_magnet_and_linkless_items_are_dropped() -> AppResult<()> {
        let xml = search(&format!(
            r#"<item><title>Only hash</title><torznab:attr name="infohash" value="{HASH}"/></item>
            <item><title>Nothing to download</title><link>ftp://x/y</link></item>
            <item><title>Bad hash</title><torznab:attr name="infohash" value="zz"/></item>
            <item><title><![CDATA[File <only>]]></title><enclosure url="https://idx.test/dl/7.torrent" length="10"/></item>
            <item><title>   </title><link>https://idx.test/dl/8</link></item>"#
        ));
        let found = parse_search(&xml)?;
        let titles: Vec<&str> = found.iter().map(|f| f.title.as_str()).collect();
        assert_eq!(titles, ["Only hash", "File <only>"]);
        assert!(found[0].magnet.is_some() && found[0].link.is_none());
        assert_eq!((found[1].magnet.as_deref(), found[1].link.as_deref()), (None, Some("https://idx.test/dl/7.torrent")));
        Ok(())
    }

    #[test]
    fn indexer_errors_and_broken_answers_are_reported() {
        let refused = parse_search(r#"<?xml version="1.0"?><error code="100" description="Incorrect user credentials"/>"#);
        assert!(matches!(refused, Err(AppError::Remote(m)) if m.contains("API anahtarını")));
        let other = parse_caps(r#"<error code="201" description="Incorrect parameter: q"/>"#);
        assert!(matches!(other, Err(AppError::Remote(m)) if m.contains("Incorrect parameter")));
        for broken in ["", "<html><body>Login</body></html>", "<rss><channel><item><title>x</item>", "plain text"] {
            assert!(parse_search(broken).is_err() || parse_search(broken).is_ok_and(|f| f.is_empty()), "{broken:?}");
        }
        assert!(parse_search("<html><body>Login</body></html>").is_err(), "not Torznab");
    }

    #[test]
    fn results_are_capped() -> AppResult<()> {
        let items: String = (0..MAX_RESULTS + 20).map(|n| format!("<item><title>R{n}</title><link>https://idx.test/{n}</link></item>")).collect();
        assert_eq!(parse_search(&search(&items))?.len(), MAX_RESULTS);
        Ok(())
    }
}
