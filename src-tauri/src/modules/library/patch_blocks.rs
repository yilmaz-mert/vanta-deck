//! Steam news markup → a small set of structural blocks.
//!
//! # Interface
//! - [`parse`] — headings, paragraphs, bullet lists, images, YouTube videos
//!   and stand-alone links. Text is plain text, image URLs are `https` on a
//!   Steam image host, links are `https`. Nothing is markup to be rendered.

use std::sync::LazyLock;

use regex::{Captures, Regex};
use reqwest::Url;
use serde::{Deserialize, Serialize};

use super::news::https_url;
use crate::core::markup::{clean_body, decode_entities};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum PatchBlock {
    Heading { text: String },
    Paragraph { text: String },
    BulletList { items: Vec<String> },
    Image { url: String },
    #[serde(rename = "youtube")]
    YouTube { video_id: String, thumbnail_url: String, watch_url: String },
    Link { text: String, url: String },
}

/// What `{STEAM_CLAN_IMAGE}` and `{STEAM_CLAN_LOC_IMAGE}` stand for.
const CLAN_IMAGES: &str = "https://clan.fastly.steamstatic.com/images";
/// The only hosts an image may come from. Keep in step with the CSP `img-src`
/// in `tauri.conf.json`.
const IMAGE_HOSTS: &[&str] = &[
    "clan.fastly.steamstatic.com",
    "clan.akamai.steamstatic.com",
    "shared.fastly.steamstatic.com",
    "steamcdn-a.akamaihd.net",
    "img.youtube.com",
];
const MAX_MEDIA: usize = 8;

// Private markers that ride through `clean_body` as ordinary characters. Any
// of them already in the input is turned into a space first.
const MEDIA: char = '\u{2}';
const HEADING: char = '\u{3}';
const LINK_START: char = '\u{4}';
const LINK_LABEL: char = '\u{5}';
const LINK_END: char = '\u{6}';
const HEADING_END: char = '\u{7}';
/// Includes `clean_body`'s own placeholder for a literal `[`.
const MARKERS: [char; 7] = ['\u{1}', MEDIA, HEADING, LINK_START, LINK_LABEL, LINK_END, HEADING_END];

type Pattern = LazyLock<Option<Regex>>;

/// `[img src="…"][/img]`, `[img]…[/img]` and `[previewyoutube=ID;…]`.
static EMBED: Pattern = LazyLock::new(|| {
    Regex::new(concat!(
        r#"(?is)\[img\b(?:[^\]]*?\bsrc\s*=\s*"(?P<src>[^"]*)")?[^\]]*\](?P<body>[^\[]*)(?:\[/img\])?"#,
        r#"|\[previewyoutube\s*=\s*"?(?P<video>[^;"\]]*)[^\]]*\](?:[^\[]*\[/previewyoutube\])?"#,
    ))
    .ok()
});
static HEADING_OPEN: Pattern = LazyLock::new(|| Regex::new(r"(?i)\[h[1-6]\b[^\]]*\]|<h[1-6]\b[^>]*>").ok());
static HEADING_CLOSE: Pattern = LazyLock::new(|| Regex::new(r"(?i)\[/h[1-6]\]|</h[1-6]>").ok());
static URL_OPEN: Pattern = LazyLock::new(|| Regex::new(r#"(?i)\[url\s*=\s*"?([^"\]\s]+)"?[^\]]*\]"#).ok());
static URL_CLOSE: Pattern = LazyLock::new(|| Regex::new(r"(?i)\[/url\]").ok());

fn replace_with(pattern: &Pattern, text: String, with: impl FnMut(&Captures<'_>) -> String) -> String {
    match pattern.as_ref() {
        Some(re) => re.replace_all(&text, with).into_owned(),
        None => text,
    }
}

/// `raw` as an image URL this app may show.
fn image_url(raw: &str) -> Option<String> {
    let raw = decode_entities(raw.trim())
        .replace("{STEAM_CLAN_IMAGE}", CLAN_IMAGES)
        .replace("{STEAM_CLAN_LOC_IMAGE}", CLAN_IMAGES);
    let url = Url::parse(&raw).ok()?;
    let trusted = url.scheme() == "https"
        && url.username().is_empty()
        && url.password().is_none()
        && url.port().is_none()
        && url.host_str().is_some_and(|host| IMAGE_HOSTS.contains(&host));
    trusted.then(|| url.into())
}

fn video(id: &str) -> Option<PatchBlock> {
    let id = id.trim();
    let valid = id.len() == 11 && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-');
    valid.then(|| PatchBlock::YouTube {
        video_id: id.to_owned(),
        thumbnail_url: format!("https://img.youtube.com/vi/{id}/hqdefault.jpg"),
        watch_url: format!("https://www.youtube.com/watch?v={id}"),
    })
}

/// A line that is one whole link and nothing else.
fn lone_link(line: &str, links: &[String]) -> Option<PatchBlock> {
    let inner = line.strip_prefix(LINK_START)?.strip_suffix(LINK_END)?;
    let (index, label) = inner.split_once(LINK_LABEL)?;
    if label.contains(LINK_START) {
        return None;
    }
    let url = https_url(links.get(index.parse::<usize>().ok()?)?)?;
    let text = label.trim().to_owned();
    (!text.is_empty()).then_some(PatchBlock::Link { text, url })
}

/// The line without its markers (and without the index inside a link marker).
fn plain(line: &str) -> String {
    let mut text = String::with_capacity(line.len());
    let mut in_index = false;
    for ch in line.chars() {
        match ch {
            LINK_START => in_index = true,
            LINK_LABEL => in_index = false,
            MEDIA | HEADING | HEADING_END | LINK_END => {}
            c if !in_index => text.push(c),
            _ => {}
        }
    }
    text.trim().to_owned()
}

pub fn parse(raw: &str) -> Vec<PatchBlock> {
    let mut media: Vec<PatchBlock> = Vec::new();
    let mut links: Vec<String> = Vec::new();

    // `\[` is a literal bracket: hide it from the patterns here, as `clean_body` does.
    let mut text = raw.replace(MARKERS, " ").replace("\\[", "\u{1}");
    text = replace_with(&EMBED, text, |found| {
        let block = match found.name("video") {
            Some(id) => video(id.as_str()),
            None => found
                .name("src")
                .or_else(|| found.name("body"))
                .and_then(|src| image_url(src.as_str()))
                .map(|url| PatchBlock::Image { url }),
        };
        match block {
            Some(block) if media.len() < MAX_MEDIA => {
                media.push(block);
                format!("\n{MEDIA}{}\n", media.len() - 1)
            }
            _ => "\n".to_owned(),
        }
    });
    text = replace_with(&HEADING_OPEN, text, |_| format!("\n{HEADING}"));
    text = replace_with(&HEADING_CLOSE, text, |_| format!("\n{HEADING_END}\n"));
    text = replace_with(&URL_OPEN, text, |found| {
        links.push(decode_entities(&found[1]));
        format!("{LINK_START}{}{LINK_LABEL}", links.len() - 1)
    });
    text = replace_with(&URL_CLOSE, text, |_| LINK_END.to_string());

    let mut blocks = Vec::new();
    let mut heading = false;
    for line in clean_body(&text) {
        let (bullet, body) = match line.strip_prefix("• ") {
            Some(rest) => (true, rest),
            None => (false, line.as_str()),
        };
        if let Some(index) = body.strip_prefix(MEDIA) {
            if let Some(block) = index.trim().parse::<usize>().ok().and_then(|i| media.get(i)) {
                blocks.push(block.clone());
            }
            continue;
        }
        if body.starts_with(HEADING_END) {
            heading = false;
            continue;
        }
        heading |= body.starts_with(HEADING);
        let text = plain(body);
        if text.is_empty() {
            continue;
        }
        if std::mem::take(&mut heading) {
            blocks.push(PatchBlock::Heading { text });
        } else if bullet {
            match blocks.last_mut() {
                Some(PatchBlock::BulletList { items }) => items.push(text),
                _ => blocks.push(PatchBlock::BulletList { items: vec![text] }),
            }
        } else if let Some(link) = lone_link(body, &links) {
            blocks.push(link);
        } else {
            blocks.push(PatchBlock::Paragraph { text });
        }
    }
    blocks
}

#[cfg(test)]
mod tests {
    use super::*;

    fn heading(text: &str) -> PatchBlock {
        PatchBlock::Heading { text: text.into() }
    }

    fn paragraph(text: &str) -> PatchBlock {
        PatchBlock::Paragraph { text: text.into() }
    }

    fn bullets(items: &[&str]) -> PatchBlock {
        PatchBlock::BulletList { items: items.iter().map(|s| (*s).to_owned()).collect() }
    }

    fn image(url: &str) -> PatchBlock {
        PatchBlock::Image { url: url.into() }
    }

    #[test]
    fn steams_current_markup_becomes_blocks() {
        let raw = r#"[p][img src="{STEAM_CLAN_IMAGE}/1/a.jpg"][/img]
[/p][h2]🔧 [b]Fixes[/b][/h2][list][*][p]Fixed a crash.[/p][/*][*][p]Faster [url=https://x.test/a]loads[/url].[/p][/*][/list][p]Thanks &amp; bye[/p][p][url="https://x.test/k?a=1&amp;b=2" style="pill"]Known Issues[/url][/p]"#;
        assert_eq!(
            parse(raw),
            [
                image("https://clan.fastly.steamstatic.com/images/1/a.jpg"),
                heading("🔧 Fixes"),
                bullets(&["Fixed a crash.", "Faster loads."]),
                paragraph("Thanks & bye"),
                PatchBlock::Link { text: "Known Issues".into(), url: "https://x.test/k?a=1&b=2".into() },
            ]
        );
    }

    #[test]
    fn the_older_image_form_and_html_headings_work() {
        let raw = "<h3>Notes</h3>[img]{STEAM_CLAN_LOC_IMAGE}/2/b.png[/img]after";
        assert_eq!(
            parse(raw),
            [heading("Notes"), image("https://clan.fastly.steamstatic.com/images/2/b.png"), paragraph("after")]
        );
    }

    #[test]
    fn only_trusted_https_image_hosts_survive() {
        for host in [
            "clan.fastly.steamstatic.com",
            "clan.akamai.steamstatic.com",
            "shared.fastly.steamstatic.com",
            "steamcdn-a.akamaihd.net",
            "img.youtube.com",
        ] {
            let url = format!("https://{host}/a.png");
            assert_eq!(parse(&format!("[img]{url}[/img]")), [image(&url)], "{host}");
        }
        for bad in [
            "https://evil.test/a.png",
            "https://clan.fastly.steamstatic.com.evil.test/a.png",
            "https://user@clan.fastly.steamstatic.com/a.png",
            "https://clan.fastly.steamstatic.com:8443/a.png",
            "http://clan.fastly.steamstatic.com/a.png",
            "data:image/png;base64,AAAA",
        ] {
            assert_eq!(parse(&format!("[img]{bad}[/img]x")), [paragraph("x")], "{bad}");
        }
    }

    #[test]
    fn youtube_previews_become_video_blocks() {
        let video = PatchBlock::YouTube {
            video_id: "dQw4w9WgXcQ".into(),
            thumbnail_url: "https://img.youtube.com/vi/dQw4w9WgXcQ/hqdefault.jpg".into(),
            watch_url: "https://www.youtube.com/watch?v=dQw4w9WgXcQ".into(),
        };
        assert_eq!(parse("[previewyoutube=dQw4w9WgXcQ;full][/previewyoutube]"), std::slice::from_ref(&video));
        assert_eq!(parse(r#"[previewyoutube="dQw4w9WgXcQ;leftthumb"][/previewyoutube]"#), [video]);
        assert_eq!(parse("[previewyoutube=../../x;full][/previewyoutube]a"), [paragraph("a")]);
    }

    #[test]
    fn entities_cannot_forge_markers() {
        let raw = "[img]https://img.youtube.com/a.png[/img]\n&#2;0\n&#4;0&#5;x&#6;";
        assert_eq!(parse(raw), [image("https://img.youtube.com/a.png"), paragraph("0"), paragraph("0x")]);
    }

    #[test]
    fn a_heading_ends_where_it_is_closed() {
        assert_eq!(parse("[h2][/h2][p]Body[/p]"), [paragraph("Body")]);
        let pictured = "[h2][img]https://img.youtube.com/a.png[/img][/h2][p]Body[/p]";
        assert_eq!(parse(pictured), [image("https://img.youtube.com/a.png"), paragraph("Body")]);
        assert_eq!(parse("[h1][p]Title[/p][/h1]Body"), [heading("Title"), paragraph("Body")]);
    }

    #[test]
    fn escaped_brackets_are_text_not_tags() {
        assert_eq!(parse(r"\[img] notes [b]x[/b]"), [paragraph("[img] notes x")]);
        assert_eq!(parse(r"\[url=x] stays"), [paragraph("[url=x] stays")]);
    }

    #[test]
    fn markers_cannot_be_forged_and_long_notes_are_cut() {
        assert_eq!(parse("\u{2}0 \u{3}t \u{4}0\u{5}x\u{6}"), [paragraph("0 t 0 x")]);
        let blocks = parse(&"line\n".repeat(crate::core::markup::MAX_LINES + 5));
        assert_eq!(blocks.len(), crate::core::markup::MAX_LINES + 1);
        assert_eq!(blocks.last(), Some(&paragraph("…")));
    }
}
