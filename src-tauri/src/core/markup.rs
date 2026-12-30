//! Remote BBCode / HTML (Steam announcements) → plain text lines.
//!
//! # Interface
//! - [`clean_body`] — readable lines; the result is text, never markup to be
//!   rendered.
//! - [`decode_entities`] — for single-line fields such as titles.

use std::sync::LazyLock;

use regex::Regex;

pub const MAX_LINES: usize = 60;
pub const MAX_LINE_CHARS: usize = 1_000;

type Pattern = LazyLock<Option<Regex>>;

/// Elements dropped together with their content.
static EMBEDS: Pattern = LazyLock::new(|| {
    Regex::new(concat!(
        r"(?is)<script\b.*?(?:</script>|$)|<style\b.*?(?:</style>|$)",
        r"|\[img\b[^\]]*\][^\[]*(?:\[/img\])?|\[previewyoutube\b[^\]]*\][^\[]*(?:\[/previewyoutube\])?",
        r"|\[video\b[^\]]*\][^\[]*(?:\[/video\])?|\{STEAM_CLAN[A-Z_]*IMAGE\}\S*",
    ))
    .ok()
});
static BULLETS: Pattern = LazyLock::new(|| Regex::new(r"(?i)\[\*\]|<li\b[^>]*>").ok());
static BREAKS: Pattern = LazyLock::new(|| {
    Regex::new(r"(?i)\[/?(?:p|h[1-6]|list|olist|tr|quote|code)\b[^\]]*\]|<(?:br|/p|/div|/li|/h[1-6]|/tr|/ul|/ol)\b[^>]*>")
        .ok()
});
/// Remaining known tags; other bracketed text (`[PS5]`) stays.
static TAGS: Pattern = LazyLock::new(|| {
    Regex::new(concat!(
        r"(?i)\[/?(?:\*|b|i|u|s|strike|url|table|th|td|spoiler|noparse|hr|dynamiclink|carousel|expand|color|size|center)",
        r"(?:[= ][^\]\n]*)?\]|<[!/]?[a-z][^<>]*>",
    ))
    .ok()
});
/// A tag cut in half by Steam's length limit.
static CUT_TAG: Pattern = LazyLock::new(|| Regex::new(r"(?i)(?:\[/?[a-z*][^\]\n]*|<[!/]?[a-z][^<>\n]*)$").ok());

fn replace(pattern: &Pattern, text: String, with: &str) -> String {
    match pattern.as_ref() {
        Some(re) => re.replace_all(&text, with).into_owned(),
        None => text,
    }
}

static NUMERIC_ENTITY: Pattern = LazyLock::new(|| Regex::new(r"&#(x[0-9a-fA-F]{1,6}|[0-9]{1,7});").ok());

pub fn decode_entities(text: &str) -> String {
    let text = match NUMERIC_ENTITY.as_ref() {
        Some(re) => re.replace_all(text, |found: &regex::Captures<'_>| {
            let code = &found[1];
            let value = match code.strip_prefix('x') {
                Some(hex) => u32::from_str_radix(hex, 16).ok(),
                None => code.parse().ok(),
            };
            // A control character written as an entity is dropped: callers may use
            // those as private markers.
            value
                .and_then(char::from_u32)
                .map_or_else(|| found[0].to_owned(), |c| if c.is_control() && !c.is_whitespace() { String::new() } else { c.into() })
        }),
        None => text.into(),
    };
    text.replace("&nbsp;", " ")
        .replace("&ndash;", "–")
        .replace("&mdash;", "—")
        .replace("&lsquo;", "‘")
        .replace("&rsquo;", "’")
        .replace("&ldquo;", "“")
        .replace("&rdquo;", "”")
        .replace("&hellip;", "…")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&apos;", "'")
        .replace("&amp;", "&")
}

fn capped(line: String) -> String {
    if line.chars().count() <= MAX_LINE_CHARS {
        return line;
    }
    let mut short: String = line.chars().take(MAX_LINE_CHARS).collect();
    short.push('…');
    short
}

/// Steam news markup as readable lines. The result is text, never markup to
/// be rendered.
pub fn clean_body(raw: &str) -> Vec<String> {
    // `\[` is Steam's literal bracket; park it where no tag pattern sees it.
    let mut text = raw.replace("\\[", "\u{1}");
    text = replace(&EMBEDS, text, " ");
    text = replace(&BULLETS, text, "\n• ");
    text = replace(&BREAKS, text, "\n");
    text = replace(&TAGS, text, "");
    text = replace(&CUT_TAG, text, "…");
    let text = decode_entities(&text).replace('\u{1}', "[");

    let mut lines = Vec::new();
    let mut bullet = false;
    for line in text.lines() {
        let line = line.split_whitespace().collect::<Vec<_>>().join(" ");
        if line == "•" {
            bullet = true;
        } else if !line.is_empty() {
            let line = if std::mem::take(&mut bullet) && !line.starts_with('•') { format!("• {line}") } else { line };
            if lines.len() == MAX_LINES {
                lines.push("…".to_owned());
                break;
            }
            lines.push(capped(line));
        }
    }
    lines
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bbcode_and_html_become_plain_lines() {
        let raw = "[h1]Patch 7[/h1][img]{STEAM_CLAN_IMAGE}/1/a.png[/img]\n[p]Hello [b]world[/b] &amp; friends[/p]\
                   [list][*]Fixed [url=https://x.test/a]a crash[/url][*] Faster loads[/list]<br><p>Bye</p>";
        assert_eq!(clean_body(raw), ["Patch 7", "Hello world & friends", "• Fixed a crash", "• Faster loads", "Bye"]);
    }

    #[test]
    fn steams_current_markup_keeps_its_structure() {
        let raw = r#"[p][img src="{STEAM_CLAN_IMAGE}/1/a.jpg"][/img]
[/p][h2]🔧 [b]Fixes[/b][/h2][list][*][p]Fixed a crash.[/p][/*][/list][p][url="https://x.test/k" style="pill"]Known Issues[/url][/p]"#;
        assert_eq!(clean_body(raw), ["🔧 Fixes", "• Fixed a crash.", "Known Issues"]);
    }

    #[test]
    fn long_notes_are_cut_and_say_so() {
        let lines = clean_body(&"line\n".repeat(MAX_LINES + 5));
        assert_eq!((lines.len(), lines.last().map(String::as_str)), (MAX_LINES + 1, Some("…")));
        assert!(clean_body(&"a".repeat(MAX_LINE_CHARS + 1))[0].ends_with('…'));
    }

    #[test]
    fn scripts_are_dropped_and_cut_tags_trimmed() {
        assert_eq!(clean_body("A<script>alert(1)</script> <img src=x onerror=alert(2)>B"), ["A B"]);
        assert_eq!(clean_body("Read more [url=https://steamcommunity.com/games/1"), ["Read more …"]);
        assert_eq!(clean_body("See <a href=\"https://x"), ["See …"]);
    }

    #[test]
    fn literal_angle_brackets_and_numeric_entities_are_text() {
        assert_eq!(clean_body("when HP <half it heals\nnext line"), ["when HP <half it heals", "next line"]);
        assert_eq!(clean_body("Doc&#8217;s gadget &#x2014; new"), ["Doc’s gadget — new"]);
    }

    #[test]
    fn bracketed_words_that_are_not_tags_survive() {
        assert_eq!(clean_body(r"\[ GAMEPLAY ] [PS5] 2 < 3"), ["[ GAMEPLAY ] [PS5] 2 < 3"]);
    }
}
