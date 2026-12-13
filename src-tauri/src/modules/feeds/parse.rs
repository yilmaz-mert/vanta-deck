//! Feed documents (RSS, Atom, JSON Feed) → plain items. Pure.
//!
//! Only text and vetted `https` addresses come out: summaries go through
//! `core::markup`, links and image addresses must be `https`.

use std::sync::LazyLock;

use regex::Regex;

use crate::core::error::{AppError, AppResult};
use crate::core::markup;

/// Longest summary kept (characters).
pub const SUMMARY_CHARS: usize = 400;
const TITLE_CHARS: usize = 200;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParsedItem {
    pub guid: String,
    pub title: String,
    pub summary: String,
    pub url: Option<String>,
    pub image_url: Option<String>,
    pub published_at: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParsedFeed {
    pub title: String,
    pub items: Vec<ParsedItem>,
}

static IMG_SRC: LazyLock<Option<Regex>> =
    LazyLock::new(|| Regex::new(r#"(?is)<img\b[^>]*?\ssrc\s*=\s*["']([^"']+)["']"#).ok());

pub fn parse(bytes: &[u8]) -> AppResult<ParsedFeed> {
    let feed = feed_rs::parser::parse(bytes)
        .map_err(|_| AppError::InvalidInput("Bu adres bir RSS, Atom ya da JSON Feed değil".into()))?;
    let title = feed.title.as_ref().map(|t| one_line(&t.content, TITLE_CHARS)).unwrap_or_default();
    let items = feed.entries.iter().filter_map(item).collect();
    Ok(ParsedFeed { title, items })
}

fn item(entry: &feed_rs::model::Entry) -> Option<ParsedItem> {
    let summary_html = entry.summary.as_ref().map(|t| t.content.as_str());
    let content_html = entry.content.as_ref().and_then(|c| c.body.as_deref());
    let url = entry.links.iter().map(|l| l.href.trim()).find(|href| https(href)).map(str::to_owned);
    let summary = text_of(summary_html.or(content_html).unwrap_or_default());
    let title = entry.title.as_ref().map(|t| one_line(&t.content, TITLE_CHARS)).unwrap_or_default();
    let title = if title.is_empty() { summary.chars().take(80).collect() } else { title };
    if title.is_empty() {
        return None;
    }
    let guid = if entry.id.trim().is_empty() { url.clone()? } else { entry.id.clone() };
    let image_url = image_of(entry, [summary_html, content_html]);
    let published_at = entry.published.as_ref().or(entry.updated.as_ref()).map(|t| t.timestamp().as_second());
    Some(ParsedItem { guid, title, summary, url, image_url, published_at })
}

/// A plain-text summary: tags and entities gone, lines joined, capped.
fn text_of(html: &str) -> String {
    let text = markup::clean_body(html).join(" ");
    cap(&text, SUMMARY_CHARS)
}

fn one_line(text: &str, max: usize) -> String {
    let decoded = markup::decode_entities(text);
    cap(&decoded.split_whitespace().collect::<Vec<_>>().join(" "), max)
}

fn cap(text: &str, max: usize) -> String {
    if text.chars().count() <= max {
        return text.to_owned();
    }
    let mut short: String = text.chars().take(max).collect();
    short.push('…');
    short
}

fn https(address: &str) -> bool {
    address.len() <= 2_048 && address.starts_with("https://")
}

/// Media thumbnail, then an image media content, then the first `<img>`.
fn image_of(entry: &feed_rs::model::Entry, html: [Option<&str>; 2]) -> Option<String> {
    let thumbnail = entry.media.iter().flat_map(|m| &m.thumbnails).map(|t| t.image.uri.trim());
    let content = entry
        .media
        .iter()
        .flat_map(|m| &m.content)
        .filter(|c| c.content_type.as_ref().is_none_or(|t| t.ty().as_str() == "image"))
        .filter_map(|c| c.url.as_ref().map(|u| u.as_str()));
    let embedded = html.into_iter().flatten().filter_map(|h| {
        let re = IMG_SRC.as_ref()?;
        re.captures(h).and_then(|c| c.get(1)).map(|m| m.as_str().trim())
    });
    thumbnail.chain(content).chain(embedded).find(|a| https(a)).map(str::to_owned)
}

/// Keeps only the `keep` newest items (undated ones count as newest), so a
/// source that serves its whole archive does not re-add pruned items on every
/// refresh.
pub fn newest_first(items: &mut Vec<ParsedItem>, keep: usize) {
    if items.len() > keep {
        items.sort_by_key(|i| std::cmp::Reverse(i.published_at.unwrap_or(i64::MAX)));
        items.truncate(keep);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_newest_items_survive_a_cap() {
        let item = |guid: &str, at: Option<i64>| ParsedItem { guid: guid.into(), title: guid.into(), summary: String::new(), url: None, image_url: None, published_at: at };
        let mut items = vec![item("old", Some(1)), item("new", Some(9)), item("undated", None), item("mid", Some(5))];
        newest_first(&mut items, 3);
        assert_eq!(items.iter().map(|i| i.guid.as_str()).collect::<Vec<_>>(), ["undated", "new", "mid"]);
        newest_first(&mut items, 10);
        assert_eq!(items.len(), 3);
    }

    const RSS: &str = r#"<?xml version="1.0"?><rss version="2.0" xmlns:media="http://search.yahoo.com/mrss/"><channel>
<title>Game &amp; News</title>
<item><guid>a1</guid><title>Hades II  &amp; patch</title><link>https://news.test/a1</link>
<description>&lt;p&gt;Big &lt;b&gt;update&lt;/b&gt; &lt;img src="https://img.test/a.jpg"&gt;&lt;/p&gt;&lt;script&gt;x()&lt;/script&gt;</description>
<pubDate>Sat, 12 Dec 2026 10:00:00 GMT</pubDate></item>
<item><guid>a2</guid><title>Plain</title><link>http://insecure.test/a2</link>
<media:thumbnail url="https://img.test/t.png"/></item>
<item><title></title><description></description></item>
</channel></rss>"#;

    const ATOM: &str = r#"<?xml version="1.0"?><feed xmlns="http://www.w3.org/2005/Atom"><title>Atom Feed</title><id>urn:x</id>
<updated>2026-12-12T10:00:00Z</updated>
<entry><id>tag:x,1</id><title>First</title><link href="https://a.test/1"/><updated>2026-12-12T09:00:00Z</updated><summary>Short</summary></entry></feed>"#;

    const JSON: &str = r#"{"version":"https://jsonfeed.org/version/1.1","title":"Json Feed","items":[
{"id":"j1","title":"Json item","url":"https://j.test/1","content_text":"Hello there","date_published":"2026-12-12T08:00:00Z","image":"https://j.test/i.png"}]}"#;

    #[test]
    fn rss_items_become_clean_text_with_vetted_links() -> AppResult<()> {
        let feed = parse(RSS.as_bytes())?;
        assert_eq!(feed.title, "Game & News");
        assert_eq!(feed.items.len(), 2, "an item with no title or text is dropped");
        let first = &feed.items[0];
        assert_eq!((first.guid.as_str(), first.title.as_str()), ("a1", "Hades II & patch"));
        assert_eq!(first.summary, "Big update");
        assert_eq!(first.url.as_deref(), Some("https://news.test/a1"));
        assert_eq!(first.image_url.as_deref(), Some("https://img.test/a.jpg"));
        assert_eq!(first.published_at, Some(1_797_069_600));
        let second = &feed.items[1];
        assert_eq!(second.url, None, "http links are not kept");
        assert_eq!(second.image_url.as_deref(), Some("https://img.test/t.png"));
        Ok(())
    }

    #[test]
    fn atom_and_json_feed_parse_too() -> AppResult<()> {
        let atom = parse(ATOM.as_bytes())?;
        assert_eq!((atom.title.as_str(), atom.items[0].title.as_str()), ("Atom Feed", "First"));
        assert!(atom.items[0].published_at.is_some());
        let json = parse(JSON.as_bytes())?;
        assert_eq!(json.items[0].summary, "Hello there");
        assert_eq!(json.items[0].image_url.as_deref(), Some("https://j.test/i.png"));
        Ok(())
    }

    #[test]
    fn a_web_page_is_not_a_feed() {
        assert!(matches!(parse(b"<html><body>hi</body></html>"), Err(AppError::InvalidInput(_))));
        assert!(parse(b"").is_err());
    }

    #[test]
    fn long_summaries_are_capped() -> AppResult<()> {
        let body = "word ".repeat(500);
        let xml = format!("<rss version=\"2.0\"><channel><title>t</title><item><guid>1</guid><title>x</title><description>{body}</description></item></channel></rss>");
        let feed = parse(xml.as_bytes())?;
        assert_eq!(feed.items[0].summary.chars().count(), SUMMARY_CHARS + 1);
        Ok(())
    }
}
