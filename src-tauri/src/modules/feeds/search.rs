//! Searching one source's own site through its RSS search address
//! (`https://site/?s={query}&feed=rss2`). Pure: address checks, query
//! encoding and turning a parsed answer into cards. Nothing here touches the
//! network or the database; results are never stored.

use std::collections::HashMap;

use reqwest::Url;

use super::filter::Matcher;
use super::model::{DownloadKind, FeedItem};
use super::parse::{ParsedFeed, ParsedItem};
use crate::core::title::normalize_title;
use crate::core::error::{AppError, AppResult};
use crate::core::net;

pub const PLACEHOLDER: &str = "{query}";
pub const MAX_TEMPLATE_CHARS: usize = 300;
pub const MAX_QUERY_CHARS: usize = 100;
/// Cards one search returns, over all sources.
pub const MAX_RESULTS: usize = 20;
/// A phrase search that finds fewer downloadable items than this is topped up
/// with the plain (unquoted) search.
pub const MIN_PHRASE_HITS: usize = 3;

/// The address a source may be searched at: `https`, containing `{query}`,
/// on exactly the host (and port) of the source itself. `None` for blank.
pub fn validated_template(feed_url: &str, raw: &str) -> AppResult<Option<String>> {
    let raw = raw.trim();
    if raw.is_empty() {
        return Ok(None);
    }
    let bad = |message: &str| AppError::InvalidInput(message.into());
    if raw.chars().count() > MAX_TEMPLATE_CHARS {
        return Err(bad("Arama adresi çok uzun"));
    }
    if !raw.contains(PLACEHOLDER) {
        return Err(bad("Arama adresi {query} içermeli (ör. https://site.com/?s={query}&feed=rss2)"));
    }
    let feed = net::parse_https_url(feed_url)?;
    // Two different words: if the host moved with the word, `{query}` sits in the host.
    let a = expand_with(raw, "aaa")?;
    let b = expand_with(raw, "bbb")?;
    let same_site = |u: &Url| u.host_str().map(str::to_ascii_lowercase) == feed.host_str().map(str::to_ascii_lowercase)
        && u.port_or_known_default() == feed.port_or_known_default();
    if !same_site(&a) || !same_site(&b) || a.host_str() != b.host_str() {
        return Err(bad("Arama adresi, kaynağın kendi alan adında olmalı"));
    }
    Ok(Some(raw.to_owned()))
}

fn expand_with(template: &str, encoded: &str) -> AppResult<Url> {
    net::parse_https_url(&template.replace(PLACEHOLDER, encoded))
}

/// The search address with `query` (UTF-8, percent-encoded) in place of `{query}`.
pub fn expand(template: &str, query: &str) -> AppResult<Url> {
    expand_with(template, &encode(query))
}

/// Percent-encodes every byte but the unreserved ones (RFC 3986): safe in a
/// path segment and in a query alike.
pub fn encode(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for byte in text.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'.' | b'_' | b'~') {
            out.push(char::from(byte));
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

/// The search words the page sent, tidied, or an error when there are none.
pub fn clean_query(raw: &str) -> AppResult<String> {
    let query = raw.split_whitespace().collect::<Vec<_>>().join(" ");
    if query.is_empty() {
        return Err(AppError::InvalidInput("Aranacak bir şey yazın".into()));
    }
    if query.chars().count() > MAX_QUERY_CHARS {
        return Err(AppError::InvalidInput(format!("Arama en fazla {MAX_QUERY_CHARS} karakter olabilir")));
    }
    Ok(query)
}

/// What a result keeps in Rust so only its id crosses IPC.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Remote {
    pub title: String,
    pub magnet: Option<String>,
    pub torrent_url: Option<String>,
    pub page_url: Option<String>,
    /// The cover address: fetched into the search cache, never sent to the webview.
    pub image_url: Option<String>,
}

/// The latest search's results. Ids are negative and never reused, so a card
/// from an older search cannot fire the download of a newer one.
#[derive(Debug, Default)]
pub struct RemoteResults {
    last_id: i64,
    by_id: HashMap<i64, Remote>,
}

impl RemoteResults {
    /// Forgets the previous results and numbers `found`.
    pub fn replace(&mut self, found: Vec<(FeedItem, Remote)>) -> Vec<FeedItem> {
        self.by_id.clear();
        found
            .into_iter()
            .map(|(mut item, remote)| {
                self.last_id -= 1;
                item.id = self.last_id;
                self.by_id.insert(self.last_id, remote);
                item
            })
            .collect()
    }

    pub fn get(&self, id: i64) -> AppResult<&Remote> {
        self.by_id.get(&id).ok_or_else(|| AppError::Conflict("Bu sonuç artık geçerli değil; aramayı yenileyin".into()))
    }
}

/// Cards for the downloadable, not hidden items of one source's answer.
/// Same rules as the stored list: hiding rules apply silently.
pub fn cards(parsed: ParsedFeed, feed_id: i64, feed_title: &str, matcher: &Matcher) -> Vec<(FeedItem, Remote)> {
    parsed
        .items
        .into_iter()
        .filter(|i| (i.magnet.is_some() || i.enclosure_url.is_some()) && !matcher.is_blocked(&i.title))
        .map(|i| card(i, feed_id, feed_title, matcher))
        .collect()
}

fn card(i: ParsedItem, feed_id: i64, feed_title: &str, matcher: &Matcher) -> (FeedItem, Remote) {
    let m = matcher.mentions(&i.title, &i.summary);
    let download = if i.magnet.is_some() { DownloadKind::Magnet } else { DownloadKind::TorrentFile };
    let item = FeedItem {
        id: 0,
        feed_id,
        feed_title: feed_title.to_owned(),
        title: i.title.clone(),
        summary: i.summary,
        has_link: i.url.is_some(),
        meta: i.meta,
        download: Some(download),
        download_bytes: i.enclosure_bytes,
        image_path: None,
        published_at: i.published_at,
        read: true,
        matches: m.games.into_iter().chain(m.keywords).collect(),
    };
    (item, Remote { title: i.title, magnet: i.magnet, torrent_url: i.enclosure_url, page_url: i.url, image_url: i.image_url })
}

/// The phrase form of a multi-word search (`"hollow knight"`), unless the
/// user already quoted something or typed a single word. Plain CMS searches
/// return the newest ten posts that mention the words anywhere in the body;
/// the phrase form keeps the post that is actually about them in that ten.
pub fn quoted(query: &str) -> Option<String> {
    (query.split_whitespace().count() > 1 && !query.contains('"')).then(|| format!("\"{query}\""))
}

/// How many of `items` can be downloaded.
pub fn downloadable(items: &[ParsedItem]) -> usize {
    items.iter().filter(|i| i.magnet.is_some() || i.enclosure_url.is_some()).count()
}

/// `first` followed by those of `more` it does not already have (same page
/// link, or same guid when there is no link).
pub fn merge_unique(mut first: Vec<ParsedItem>, more: Vec<ParsedItem>) -> Vec<ParsedItem> {
    let key = |i: &ParsedItem| i.url.clone().unwrap_or_else(|| i.guid.clone());
    let mut seen: std::collections::HashSet<String> = first.iter().map(key).collect();
    for item in more {
        if seen.insert(key(&item)) {
            first.push(item);
        }
    }
    first
}

/// 4 the title has the whole phrase · 3 it has every word · 2 some word ·
/// 1 only the summary or details do · 0 none (the site matched something we
/// cannot see).
pub fn relevance(item: &FeedItem, query: &str) -> u8 {
    let phrase = normalize_title(query);
    let words: Vec<&str> = phrase.split_whitespace().collect();
    if words.is_empty() {
        return 0;
    }
    let title = format!(" {} ", normalize_title(&item.title));
    if title.contains(&format!(" {phrase} ")) {
        return 4;
    }
    if words.iter().all(|w| title.contains(w)) {
        return 3;
    }
    if words.iter().any(|w| title.contains(w)) {
        return 2;
    }
    let details = item.meta.iter().map(|p| p.value.as_str()).collect::<Vec<_>>().join(" ");
    let rest = normalize_title(&format!("{} {details}", item.summary));
    u8::from(words.iter().any(|w| rest.contains(w)))
}

/// Best match first, newest first among equals (undated last), at most
/// [`MAX_RESULTS`]. The server's own order (newest posts that merely mention
/// the words) is not a ranking.
pub fn ranked(mut found: Vec<(FeedItem, Remote)>, query: &str) -> Vec<(FeedItem, Remote)> {
    found.sort_by_key(|(item, _)| (std::cmp::Reverse(relevance(item, query)), std::cmp::Reverse(item.published_at.unwrap_or(i64::MIN))));
    found.truncate(MAX_RESULTS);
    found
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::modules::feeds::parse;

    const FEED: &str = "https://games.example.com/feed/";
    const HASH: &str = "0123456789abcdef0123456789abcdef01234567";

    #[test]
    fn a_search_address_must_be_https_have_the_placeholder_and_stay_on_the_site() -> AppResult<()> {
        let ok = "https://games.example.com/?s={query}&feed=rss2";
        assert_eq!(validated_template(FEED, ok)?.as_deref(), Some(ok));
        assert_eq!(validated_template(FEED, "   ")?, None, "blank means no search");
        assert!(validated_template(FEED, "https://GAMES.example.com/search/{query}/feed")?.is_some());
        for refused in [
            "http://games.example.com/?s={query}",
            "https://games.example.com/?s=fixed",
            "https://other.example.com/?s={query}",
            "https://games.example.com.evil.test/?s={query}",
            "https://{query}.example.com/?s=1",
            "https://games.example.com:8443/?s={query}",
            "https://user:pw@games.example.com/?s={query}",
            "https://127.0.0.1/?s={query}",
            "ftp://games.example.com/{query}",
        ] {
            assert!(validated_template(FEED, refused).is_err(), "{refused}");
        }
        assert!(validated_template(FEED, &format!("https://games.example.com/?s={{query}}{}", "x".repeat(300))).is_err());
        Ok(())
    }

    #[test]
    fn the_query_is_utf8_percent_encoded_into_the_address() -> AppResult<()> {
        assert_eq!(encode("elden ring"), "elden%20ring");
        assert_eq!(encode("Şahin & Ö/1?=#"), "%C5%9Eahin%20%26%20%C3%96%2F1%3F%3D%23");
        let url = expand("https://games.example.com/?s={query}&feed=rss2", "a&feed=evil#x")?;
        assert_eq!(url.as_str(), "https://games.example.com/?s=a%26feed%3Devil%23x&feed=rss2");
        assert_eq!(url.host_str(), Some("games.example.com"), "the query can never change the host");
        assert!(clean_query("  \n ").is_err());
        assert_eq!(clean_query("  hollow   knight ")?, "hollow knight");
        assert!(clean_query(&"x".repeat(101)).is_err());
        Ok(())
    }

    fn synthetic_answer() -> String {
        format!(
            r#"<?xml version="1.0"?><rss version="2.0" xmlns:media="http://search.yahoo.com/mrss/"><channel><title>Search</title>
<item><title>Alpha Quest v1.2</title><link>https://games.example.com/alpha</link><pubDate>Mon, 01 Jun 2026 10:00:00 +0000</pubDate>
<description><![CDATA[<p>Genres: RPG</p><p>Original Size: 4 GB</p><p>Filehoster: Rapidgator</p><p>A tale.</p><p>Download Mirrors (Direct Links)</p><p>a.part1.rar</p><p><a href="magnet:?xt=urn:btih:{HASH}&amp;dn=Alpha">m</a></p>]]></description></item>
<item><title>Beta News (no download)</title><link>https://games.example.com/beta</link><description>Just news</description></item>
<item><title>Gamma CAM-Rip</title><link>https://games.example.com/gamma</link><enclosure url="https://games.example.com/g.torrent" length="1000" type="application/x-bittorrent"/></item>
<item><title>Delta Torrent</title><link>https://games.example.com/delta</link><pubDate>Tue, 02 Jun 2026 10:00:00 +0000</pubDate><enclosure url="https://games.example.com/d.torrent" length="2048" type="application/x-bittorrent"/></item>
</channel></rss>"#
        )
    }

    #[test]
    fn a_synthetic_answer_becomes_clean_downloadable_cards_that_keep_addresses_in_rust() -> AppResult<()> {
        let parsed = parse::parse(synthetic_answer().as_bytes())?;
        let matcher = Matcher::new(&[], &[], &["cam rip".to_owned()]);
        let found = ranked(cards(parsed, 7, "Games", &matcher), "alpha quest");
        let titles: Vec<&str> = found.iter().map(|(i, _)| i.title.as_str()).collect();
        assert_eq!(titles, ["Alpha Quest v1.2", "Delta Torrent"], "no download / hidden title: dropped; best match first");

        let (alpha, remote) = &found[0];
        assert_eq!(alpha.download, Some(DownloadKind::Magnet));
        assert_eq!(alpha.summary, "A tale.", "mirror dump cut");
        let keys: Vec<&str> = alpha.meta.iter().map(|p| p.key.as_str()).collect();
        assert_eq!(keys, ["Tür", "Boyut"], "hoster line is no chip");
        assert!(remote.magnet.as_deref().is_some_and(|m| m.contains(HASH)));
        assert_eq!(found[1].0.download, Some(DownloadKind::TorrentFile));
        assert_eq!(found[1].0.download_bytes, Some(2048));

        // Only ids and kinds are serialized for the webview.
        let json = serde_json::to_string(&found[0].0).map_err(|e| AppError::InvalidInput(e.to_string()))?;
        assert!(!json.contains("magnet:") && !json.contains(HASH) && !json.contains(".torrent"), "{json}");
        Ok(())
    }

    fn post(guid: &str, title: &str, body: &str, day: u32) -> String {
        format!(
            r#"<item><title>{title}</title><link>https://games.example.com/{guid}</link><guid>{guid}</guid><pubDate>Mon, {day:02} Jun 2026 10:00:00 +0000</pubDate>
<enclosure url="https://games.example.com/{guid}.torrent" length="10" type="application/x-bittorrent"/><description>{body}</description></item>"#
        )
    }

    fn answer(items: &[String]) -> String {
        format!(r#"<?xml version="1.0"?><rss version="2.0"><channel><title>S</title>{}</channel></rss>"#, items.concat())
    }

    #[test]
    fn a_multi_word_search_is_sent_as_a_phrase_first_unless_quoted_already() {
        assert_eq!(quoted("hollow knight").as_deref(), Some("\"hollow knight\""));
        assert_eq!(quoted("hades"), None, "one word needs no phrase");
        assert_eq!(quoted("\"hollow knight\""), None, "the user already quoted");
        assert_eq!(quoted("hollow \"knight\" silksong"), None);
        let url = expand("https://games.example.com/?s={query}", "\"hollow knight\"").map(|u| u.to_string());
        assert_eq!(url.as_deref().ok(), Some("https://games.example.com/?s=%22hollow%20knight%22"));
    }

    #[test]
    fn the_plain_search_tops_up_a_thin_phrase_search_without_duplicates() -> AppResult<()> {
        // The phrase answer: the one real post. The plain answer: ten newer posts that only
        // mention the words in their text, plus the real post again.
        let phrase = parse::parse(answer(&[post("real", "Hollow Knight Silksong", "x", 1)]).as_bytes())?.items;
        assert!(downloadable(&phrase) < MIN_PHRASE_HITS, "a thin phrase answer asks for the plain search");
        let mut noisy: Vec<String> = (2..=11).map(|d| post(&format!("n{d}"), &format!("Other Game {d}"), "mentions hollow knight once", d)).collect();
        noisy.push(post("real", "Hollow Knight Silksong", "x", 1));
        let plain = parse::parse(answer(&noisy).as_bytes())?.items;
        let merged = merge_unique(phrase, plain);
        assert_eq!(merged.len(), 11, "the repeated post is kept once");

        let matcher = Matcher::new(&[], &[], &[]);
        let found = ranked(cards(ParsedFeed { title: "S".into(), items: merged }, 1, "S", &matcher), "hollow knight");
        assert_eq!(found[0].0.title, "Hollow Knight Silksong", "the real title outranks newer posts that only mention it");
        assert_eq!(found.len(), MAX_RESULTS.min(11));
        Ok(())
    }

    #[test]
    fn relevance_orders_phrase_then_all_words_then_some_then_text_only() -> AppResult<()> {
        let items = [
            post("a", "Knight of Hollow Lands", "x", 9),
            post("b", "Hollow Knight: Silksong", "x", 1),
            post("c", "Another Game", "a hollow knight appears", 8),
            post("d", "Hollow Caves", "x", 7),
            post("e", "Unrelated", "nothing here", 10),
            post("f", "Hollow Knight Complete Edition", "x", 5),
        ];
        let matcher = Matcher::new(&[], &[], &[]);
        let parsed = parse::parse(answer(&items).as_bytes())?;
        let found = ranked(cards(parsed, 1, "S", &matcher), "Hollow Knight");
        let order: Vec<&str> = found.iter().map(|(i, _)| i.title.as_str()).collect();
        assert_eq!(
            order,
            [
                "Hollow Knight Complete Edition", // phrase, newer of the two phrase titles (day 5 > day 1)
                "Hollow Knight: Silksong",
                "Knight of Hollow Lands", // every word, no phrase
                "Hollow Caves",           // some word
                "Another Game",           // only the summary
                "Unrelated",              // nothing visible
            ]
        );
        let scores: Vec<u8> = found.iter().map(|(i, _)| relevance(i, "Hollow Knight")).collect();
        assert_eq!(scores, [4, 4, 3, 2, 1, 0]);
        Ok(())
    }

    #[test]
    fn results_get_fresh_negative_ids_and_older_ones_expire() -> AppResult<()> {
        let parsed = parse::parse(synthetic_answer().as_bytes())?;
        let matcher = Matcher::new(&[], &[], &[]);
        let mut store = RemoteResults::default();
        let first = store.replace(cards(parsed.clone(), 1, "G", &matcher));
        assert!(first.iter().all(|i| i.id < 0));
        let old = first[0].id;
        assert!(store.get(old).is_ok());
        let second = store.replace(cards(parsed, 1, "G", &matcher));
        assert!(second.iter().all(|s| first.iter().all(|f| f.id != s.id)), "ids are never reused");
        assert!(matches!(store.get(old), Err(AppError::Conflict(_))), "an older search's card is stale");
        assert!(store.get(second[0].id).is_ok());
        Ok(())
    }
}
