//! Feed documents (RSS, Atom, JSON Feed) → plain items. Pure.
//!
//! Only text and vetted `https` addresses come out: summaries go through
//! `core::markup`, links and image addresses must be `https`.

use std::sync::LazyLock;

use regex::Regex;
use reqwest::Url;

use super::details;
use super::model::MetaPair;
use crate::core::error::{AppError, AppResult};
use crate::core::{magnet, markup};

/// Longest summary kept (characters).
pub const SUMMARY_CHARS: usize = 400;
const TITLE_CHARS: usize = 200;
const MAX_TAGS: usize = 6;
const TAG_CHARS: usize = 30;
/// Pictures this small (declared width or height) are icons or trackers.
const MIN_PICTURE_SIDE: u32 = 33;
/// Address fragments of tracking pixels, emoji and avatars.
const NOT_A_COVER: [&str; 10] =
    ["/pixel.", "pixel.gif", "/spacer.", "/emoji/", "gravatar.com", "feedburner", "/avatar.", "/avatars/", "blank.gif", "/1x1."];
/// Cover addresses kept per item: the first that downloads wins.
pub const MAX_IMAGE_CANDIDATES: usize = 3;
const PICTURE_EXTENSIONS: [&str; 5] = [".jpg", ".jpeg", ".png", ".webp", ".gif"];
const TORRENT_MIME: &str = "application/x-bittorrent";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParsedItem {
    pub guid: String,
    pub title: String,
    pub summary: String,
    pub url: Option<String>,
    /// The first cover candidate (what a stored item keeps).
    pub image_url: Option<String>,
    /// Up to [`MAX_IMAGE_CANDIDATES`] valid `https` covers, best first.
    pub image_candidates: Vec<String>,
    pub published_at: Option<i64>,
    pub meta: Vec<MetaPair>,
    /// A validated, normalized `magnet:` link found in the item itself.
    pub magnet: Option<String>,
    /// An `https` `.torrent` enclosure and the size the source announced.
    pub enclosure_url: Option<String>,
    pub enclosure_bytes: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParsedFeed {
    pub title: String,
    pub items: Vec<ParsedItem>,
}

static IMG_TAG: LazyLock<Option<Regex>> = LazyLock::new(|| Regex::new(r"(?is)<img\b[^>]*>").ok());
static IMG_SRC: LazyLock<Option<Regex>> =
    LazyLock::new(|| Regex::new(r#"(?is)\ssrc\s*=\s*["']([^"']+)["']"#).ok());
/// Lazy-loading pages put a placeholder in `src` and the real picture here.
static IMG_LAZY_SRC: LazyLock<Option<Regex>> =
    LazyLock::new(|| Regex::new(r#"(?is)\sdata-(?:lazy-)?src\s*=\s*["']([^"']+)["']"#).ok());
static IMG_SIDE: LazyLock<Option<Regex>> = LazyLock::new(|| Regex::new(r#"(?is)\b(?:width|height)\s*=\s*["']?(\d+)"#).ok());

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
    // The richer of the two bodies carries the details block and the cover.
    let body = [summary_html, content_html].into_iter().flatten().max_by_key(|h| h.len()).unwrap_or_default();
    let lines: Vec<String> = markup::clean_body(body).iter().map(|l| magnet::strip(l)).collect();
    let (mut meta, prose) = details::meta_of(&lines);
    add_tags(&mut meta, entry);
    let summary = cap(&details::without_download_noise(&prose).join(" "), SUMMARY_CHARS);
    let title = entry.title.as_ref().map(|t| one_line(&t.content, TITLE_CHARS)).unwrap_or_default();
    let title = if title.is_empty() { summary.chars().take(80).collect() } else { title };
    if title.is_empty() {
        return None;
    }
    let guid = if entry.id.trim().is_empty() { url.clone()? } else { entry.id.clone() };
    let base = url.as_deref().and_then(|u| Url::parse(u).ok());
    let image_candidates = image_candidates(entry, base.as_ref(), [summary_html, content_html]);
    let image_url = image_candidates.first().cloned();
    let published_at = entry.published.as_ref().or(entry.updated.as_ref()).map(|t| t.timestamp().as_second());
    let (enclosure_url, enclosure_bytes) = torrent_enclosure(entry).unzip();
    let link_texts = entry.links.iter().map(|l| l.href.as_str());
    let media_texts = entry.media.iter().flat_map(|m| &m.content).filter_map(|c| c.url.as_ref().map(|u| u.as_str()));
    let magnet = magnet::find(link_texts.chain(media_texts).chain([summary_html, content_html].into_iter().flatten()));
    Some(ParsedItem {
        guid,
        title,
        summary,
        url,
        image_url,
        image_candidates,
        published_at,
        meta,
        magnet,
        enclosure_url,
        enclosure_bytes: enclosure_bytes.flatten(),
    })
}

/// Source categories / JSON Feed tags as the "Tür" detail, unless the
/// item already says its genre.
fn add_tags(meta: &mut Vec<MetaPair>, entry: &feed_rs::model::Entry) {
    if meta.len() >= details::MAX_PAIRS || meta.iter().any(|p| p.key == "Tür") {
        return;
    }
    let tags: Vec<String> = entry
        .categories
        .iter()
        .map(|c| one_line(c.label.as_deref().unwrap_or(&c.term), TAG_CHARS))
        .filter(|t| !t.is_empty() && !t.contains("://") && !t.to_lowercase().starts_with("uncategori"))
        .take(MAX_TAGS)
        .collect();
    if !tags.is_empty() {
        meta.push(MetaPair { key: "Tür".into(), value: tags.join(", ") });
    }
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

/// An `https` `.torrent` enclosure (by MIME type or file name) and its size.
/// Audio, video and other enclosures are not downloads for the torrent client.
fn torrent_enclosure(entry: &feed_rs::model::Entry) -> Option<(String, Option<u64>)> {
    let from_media = entry
        .media
        .iter()
        .flat_map(|m| &m.content)
        .filter_map(|c| Some((c.url.as_ref()?.as_str(), c.content_type.as_ref().map(|t| t.to_string()), c.size)));
    let from_links = entry.links.iter().map(|l| (l.href.as_str(), l.media_type.clone(), l.length));
    from_media
        .chain(from_links)
        .find(|(url, mime, _)| https(url) && is_torrent(url, mime.as_deref()))
        .map(|(url, _, bytes)| (url.to_owned(), bytes))
}

fn is_torrent(url: &str, mime: Option<&str>) -> bool {
    mime.is_some_and(|m| m.eq_ignore_ascii_case(TORRENT_MIME))
        || url.split(['?', '#']).next().is_some_and(|path| path.to_ascii_lowercase().ends_with(".torrent"))
}

/// The covers, best first: media thumbnail, then an image enclosure, then the
/// usable `<img>`s of the item's own text; at most [`MAX_IMAGE_CANDIDATES`]
/// distinct ones. Relative addresses resolve against the item's link; `http`
/// ones are upgraded; icons, emoji and tracking pixels are skipped.
fn image_candidates(entry: &feed_rs::model::Entry, base: Option<&Url>, html: [Option<&str>; 2]) -> Vec<String> {
    let thumbnails = entry.media.iter().flat_map(|m| &m.thumbnails).map(|t| t.image.uri.trim());
    let media = entry
        .media
        .iter()
        .flat_map(|m| &m.content)
        .filter(|c| match &c.content_type {
            Some(t) => t.ty().as_str() == "image",
            None => c.url.as_ref().is_some_and(|u| has_picture_extension(u.as_str())),
        })
        .filter_map(|c| c.url.as_ref().map(|u| u.as_str()));
    let links = entry
        .links
        .iter()
        .filter(|l| l.media_type.as_deref().is_some_and(|t| t.to_ascii_lowercase().starts_with("image/")))
        .map(|l| l.href.as_str());
    let embedded = html.into_iter().flatten().flat_map(embedded_pictures);
    let mut found: Vec<String> = Vec::new();
    let all = thumbnails.map(str::to_owned).chain(media.map(str::to_owned)).chain(links.map(str::to_owned)).chain(embedded);
    for address in all {
        if found.len() == MAX_IMAGE_CANDIDATES {
            break;
        }
        if let Some(url) = usable_picture(&address, base)
            && !found.contains(&url)
        {
            found.push(url);
        }
    }
    found
}

fn has_picture_extension(address: &str) -> bool {
    let path = address.split(['?', '#']).next().unwrap_or_default().to_ascii_lowercase();
    PICTURE_EXTENSIONS.iter().any(|e| path.ends_with(e))
}

/// `src` of every `<img>` whose declared size is not tiny.
fn embedded_pictures(html: &str) -> Vec<String> {
    let (Some(tag), Some(src), Some(lazy), Some(side)) = (IMG_TAG.as_ref(), IMG_SRC.as_ref(), IMG_LAZY_SRC.as_ref(), IMG_SIDE.as_ref())
    else {
        return Vec::new();
    };
    tag.find_iter(html)
        .filter(|t| {
            side.captures_iter(t.as_str()).all(|c| c.get(1).and_then(|n| n.as_str().parse::<u32>().ok()).is_none_or(|n| n >= MIN_PICTURE_SIDE))
        })
        .filter_map(|t| {
            let found = lazy.captures(t.as_str()).or_else(|| src.captures(t.as_str()))?;
            found.get(1).map(|m| m.as_str().trim().to_owned())
        })
        .collect()
}

/// The absolute `https` address of a picture worth showing, or `None`.
fn usable_picture(address: &str, base: Option<&Url>) -> Option<String> {
    let address = address.replace("&amp;", "&");
    let mut url = match Url::parse(address.trim()) {
        Ok(url) => url,
        Err(_) => base?.join(address.trim()).ok()?,
    };
    if url.scheme() == "http" && url.port().is_none() {
        url.set_scheme("https").ok()?;
    }
    let url = url.to_string();
    let lower = url.to_ascii_lowercase();
    (https(&url) && !NOT_A_COVER.iter().any(|junk| lower.contains(junk))).then_some(url)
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
        let item = |guid: &str, at: Option<i64>| ParsedItem {
            guid: guid.into(),
            title: guid.into(),
            summary: String::new(),
            url: None,
            image_url: None,
            image_candidates: Vec::new(),
            published_at: at,
            meta: Vec::new(),
            magnet: None,
            enclosure_url: None,
            enclosure_bytes: None,
        };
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

    fn rss_with(description: &str, extra: &str) -> String {
        let escaped = description.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;");
        format!(
            "<rss version=\"2.0\" xmlns:media=\"http://search.yahoo.com/mrss/\"><channel><title>t</title><item><guid>1</guid><title>Some Game</title><link>https://n.test/post/1</link><description>{escaped}</description>{extra}</item></channel></rss>"
        )
    }

    const HASH: &str = "0123456789abcdef0123456789abcdef01234567";

    #[test]
    fn details_separated_by_br_tags_stay_on_their_own_lines() -> AppResult<()> {
        for br in ["<br>", "<br/>", "<br />", "<BR>"] {
            let html = format!("<p><b>Genres/Tags:</b> Action, RPG{br}<b>Original Size:</b> 5.4 GB{br}<b>Version:</b> 1.2.3{br}<b>Languages:</b> EN, TR</p><p>A short blurb.</p>");
            let feed = parse(rss_with(&html, "").as_bytes())?;
            let item = &feed.items[0];
            let got: Vec<(&str, &str)> = item.meta.iter().map(|p| (p.key.as_str(), p.value.as_str())).collect();
            assert_eq!(got, [("Tür", "Action, RPG"), ("Boyut", "5.4 GB"), ("Sürüm", "1.2.3"), ("Dil", "EN, TR")], "{br}");
            assert_eq!(item.summary, "A short blurb.", "{br}");
        }
        Ok(())
    }

    #[test]
    fn details_in_list_items_and_table_rows_are_found_too() -> AppResult<()> {
        let html = "<ul><li>Genre: Puzzle</li><li>Size: 1 GB</li></ul><table><tr><td>Version: 2</td></tr></table>";
        let feed = parse(rss_with(html, "").as_bytes())?;
        let keys: Vec<&str> = feed.items[0].meta.iter().map(|p| p.key.as_str()).collect();
        assert_eq!(keys, ["Tür", "Boyut", "Sürüm"]);
        Ok(())
    }

    #[test]
    fn a_release_post_keeps_clean_chips_and_loses_the_mirror_dump() -> AppResult<()> {
        let html = "<p>Genres: Action, RPG</p><p>Original Size: 4.2 GB</p><p>Filehoster: Rapidgator, Nitroflare</p>\
            <p>An atmospheric dungeon crawler.</p><p>Download Mirrors (Direct Links)</p>\
            <p>Click to show direct links</p><p>Game.part1.rar</p><p>Game.part2.rar</p>";
        let item = &parse(rss_with(html, "").as_bytes())?.items[0];
        assert_eq!(item.summary, "An atmospheric dungeon crawler.");
        let keys: Vec<&str> = item.meta.iter().map(|p| p.key.as_str()).collect();
        assert_eq!(keys, ["Tür", "Boyut"]);
        let junk = "<p>Filehoster: Rapidgator</p><p>Download Mirrors (Direct Links)</p><p>Game.part1.rar</p>";
        let bare = &parse(rss_with(junk, "").as_bytes())?.items[0];
        assert!(bare.summary.is_empty() && bare.meta.is_empty(), "{:?} {:?}", bare.summary, bare.meta);
        Ok(())
    }

    #[test]
    fn a_magnet_in_the_text_never_reaches_the_summary_or_details() -> AppResult<()> {
        let html = format!("<p>Great game</p><p>Download: magnet:?xt=urn:btih:{HASH}&dn=Game</p>");
        let item = &parse(rss_with(&html, "").as_bytes())?.items[0];
        assert!(!item.summary.contains("magnet"), "{}", item.summary);
        assert!(item.meta.iter().all(|p| !p.value.contains("magnet")));
        assert!(item.magnet.is_some());
        Ok(())
    }

    #[test]
    fn junk_categories_and_a_full_details_block_do_not_add_tags() -> AppResult<()> {
        let junk = parse(rss_with("t", "<category>Uncategorized</category><category>http://schemas.google.com/blogger/2008/kind#post</category>").as_bytes())?;
        assert!(junk.items[0].meta.is_empty());
        let block: String = (0..10).map(|n| format!("<p>Version: {n}</p><p>Label{}: v</p>", "x".repeat(n))).collect();
        let full = parse(rss_with(&block, "<category>Action</category>").as_bytes())?;
        assert!(full.items[0].meta.len() <= details::MAX_PAIRS);
        Ok(())
    }

    #[test]
    fn a_lazy_loaded_cover_beats_its_placeholder_and_game_names_are_not_junk() -> AppResult<()> {
        let lazy = parse(rss_with(r#"<img src="https://t.test/placeholder.png" data-src="https://t.test/real.jpg">"#, "").as_bytes())?;
        assert_eq!(lazy.items[0].image_url.as_deref(), Some("https://t.test/real.jpg"));
        let name = parse(rss_with(r#"<img src="https://t.test/Pixel-Dungeon-801x1200.jpg">"#, "").as_bytes())?;
        assert_eq!(name.items[0].image_url.as_deref(), Some("https://t.test/Pixel-Dungeon-801x1200.jpg"));
        Ok(())
    }

    #[test]
    fn categories_become_a_tags_detail() -> AppResult<()> {
        let feed = parse(rss_with("Plain text", "<category>Action</category><category>Indie</category>").as_bytes())?;
        assert_eq!(feed.items[0].meta, [MetaPair { key: "Tür".into(), value: "Action, Indie".into() }]);
        Ok(())
    }

    #[test]
    fn the_cover_resolves_relative_addresses_and_skips_icons() -> AppResult<()> {
        let html = r#"<img src="https://t.test/pixel.gif" width="1" height="1"><img src="/emoji/smile.png"><img src="/img/small.png" width="16"><img src="//cdn.test/cover.jpg?x=1&amp;y=2"><img src="https://later.test/b.jpg">"#;
        let feed = parse(rss_with(html, "").as_bytes())?;
        assert_eq!(feed.items[0].image_url.as_deref(), Some("https://cdn.test/cover.jpg?x=1&y=2"));
        let relative = parse(rss_with(r#"<img src="/img/cover.png">"#, "").as_bytes())?;
        assert_eq!(relative.items[0].image_url.as_deref(), Some("https://n.test/img/cover.png"));
        let upgraded = parse(rss_with(r#"<img src="http://old.test/c.jpg">"#, "").as_bytes())?;
        assert_eq!(upgraded.items[0].image_url.as_deref(), Some("https://old.test/c.jpg"));
        Ok(())
    }

    #[test]
    fn up_to_three_distinct_https_covers_are_offered_best_first() -> AppResult<()> {
        let html = r#"<img src="https://c.test/1.jpg"><img src="https://c.test/1.jpg"><img src="http://c.test/2.jpg"><img src="ftp://c.test/x.jpg"><img src="https://c.test/3.jpg"><img src="https://c.test/4.jpg">"#;
        let feed = parse(rss_with(html, "").as_bytes())?;
        let item = &feed.items[0];
        assert_eq!(item.image_candidates, ["https://c.test/1.jpg", "https://c.test/2.jpg", "https://c.test/3.jpg"], "no duplicate, no ftp, at most three");
        assert_eq!(item.image_url.as_deref(), Some("https://c.test/1.jpg"), "a stored item keeps the first");
        let none = parse(rss_with("t", "").as_bytes())?;
        assert!(none.items[0].image_candidates.is_empty());
        Ok(())
    }

    #[test]
    fn an_image_enclosure_is_a_cover_but_a_torrent_enclosure_is_not() -> AppResult<()> {
        let image = parse(rss_with("t", r#"<enclosure url="https://e.test/c.jpg" length="10" type="image/jpeg"/>"#).as_bytes())?;
        assert_eq!(image.items[0].image_url.as_deref(), Some("https://e.test/c.jpg"));
        assert_eq!(image.items[0].enclosure_url, None);
        let torrent = parse(rss_with("t", r#"<enclosure url="https://e.test/a.torrent" length="1234" type="application/x-bittorrent"/>"#).as_bytes())?;
        assert_eq!(torrent.items[0].image_url, None);
        Ok(())
    }

    #[test]
    fn torrent_enclosures_are_recognised_but_audio_is_not() -> AppResult<()> {
        let torrent = parse(rss_with("t", r#"<enclosure url="https://e.test/a.torrent" length="1234" type="application/x-bittorrent"/>"#).as_bytes())?;
        assert_eq!(torrent.items[0].enclosure_url.as_deref(), Some("https://e.test/a.torrent"));
        assert_eq!(torrent.items[0].enclosure_bytes, Some(1234));
        let by_name = parse(rss_with("t", r#"<enclosure url="https://e.test/dl?id=1.torrent" length="0" type="application/octet-stream"/>"#).as_bytes())?;
        assert_eq!(by_name.items[0].enclosure_url, None, "a query string is not a file name");
        let plain = parse(rss_with("t", r#"<enclosure url="https://e.test/b.torrent" length="1" type="application/octet-stream"/>"#).as_bytes())?;
        assert_eq!(plain.items[0].enclosure_url.as_deref(), Some("https://e.test/b.torrent"));
        let audio = parse(rss_with("t", r#"<enclosure url="https://e.test/ep1.mp3" length="99" type="audio/mpeg"/>"#).as_bytes())?;
        assert_eq!((audio.items[0].enclosure_url.clone(), audio.items[0].magnet.clone()), (None, None));
        let insecure = parse(rss_with("t", r#"<enclosure url="http://e.test/a.torrent" length="1" type="application/x-bittorrent"/>"#).as_bytes())?;
        assert_eq!(insecure.items[0].enclosure_url, None);
        Ok(())
    }

    #[test]
    fn a_magnet_in_the_item_text_is_found_and_normalized() -> AppResult<()> {
        let html = format!(r#"<p>Get it <a href="magnet:?xt=urn:btih:{HASH}&amp;dn=Game&amp;tr=udp%3A%2F%2Ft.test%3A80">here</a></p>"#);
        let feed = parse(rss_with(&html, "").as_bytes())?;
        assert_eq!(
            feed.items[0].magnet.as_deref(),
            Some(format!("magnet:?xt=urn:btih:{HASH}&dn=Game&tr=udp%3A%2F%2Ft.test%3A80").as_str())
        );
        let none = parse(rss_with(r#"<a href="magnet:?xt=urn:btih:nope">x</a>"#, "").as_bytes())?;
        assert_eq!(none.items[0].magnet, None);
        Ok(())
    }

    #[test]
    fn json_feed_attachments_tags_and_image_map_to_the_same_fields() -> AppResult<()> {
        let json = r#"{"version":"https://jsonfeed.org/version/1.1","title":"J","items":[
{"id":"j1","title":"Item","url":"https://j.test/1","content_html":"<p>Version: 3</p><p>Size: 2 GB</p>","tags":["Action","RPG"],"image":"https://j.test/b.png",
"attachments":[{"url":"https://j.test/a.torrent","mime_type":"application/x-bittorrent","size_in_bytes":4096}]}]}"#;
        let item = &parse(json.as_bytes())?.items[0];
        assert_eq!(item.image_url.as_deref(), Some("https://j.test/b.png"));
        assert_eq!((item.enclosure_url.as_deref(), item.enclosure_bytes), (Some("https://j.test/a.torrent"), Some(4096)));
        let keys: Vec<&str> = item.meta.iter().map(|p| p.key.as_str()).collect();
        assert_eq!(keys, ["Sürüm", "Boyut", "Tür"]);
        Ok(())
    }
}
