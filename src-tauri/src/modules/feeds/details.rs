//! What an item says about itself, beyond its prose: `Label: value` details
//! and magnet links. Pure; no site-specific rules — only generic shapes.

use std::sync::LazyLock;

use regex::Regex;

use super::model::MetaPair;

pub const MAX_PAIRS: usize = 10;
const MAX_KEY_CHARS: usize = 24;
const MAX_VALUE_CHARS: usize = 120;
const MAX_MAGNET_BYTES: usize = 2_048;
const MAX_TRACKERS: usize = 10;
const MAX_TRACKER_BYTES: usize = 300;
const MAX_NAME_BYTES: usize = 300;
/// Unknown labels are only trusted inside a block that also has this many known ones.
const KNOWN_LABELS_NEEDED: usize = 2;

static DETAIL: LazyLock<Option<Regex>> = LazyLock::new(|| {
    Regex::new(&format!(r"^(\p{{L}}[\p{{L}} /&\-]{{1,{}}}?)\s*:\s*(\S.{{0,{}}})$", MAX_KEY_CHARS - 1, MAX_VALUE_CHARS - 1)).ok()
});
static MAGNET: LazyLock<Option<Regex>> = LazyLock::new(|| Regex::new(r#"(?i)magnet:\?[^\s"'<>]+"#).ok());

/// The label every known spelling is shown under (Turkish UI).
fn canonical(label: &str) -> Option<&'static str> {
    let key = label.trim().to_lowercase();
    Some(match key.as_str() {
        "genre" | "genres" | "genres/tags" | "tags" | "tag" | "category" | "categories" | "tür" | "türler" | "tur" => "Tür",
        "size" | "original size" | "repack size" | "file size" | "download size" | "boyut" | "boyutu" => "Boyut",
        "version" | "build" | "ver" | "sürüm" | "surum" => "Sürüm",
        "language" | "languages" | "dil" | "diller" | "interface language" => "Dil",
        "developer" | "developers" | "publisher" | "company" | "companies" | "studio" | "geliştirici" | "yayıncı" | "yapımcı" => {
            "Yapımcı"
        }
        "release date" | "released" | "date" | "tarih" | "çıkış tarihi" => "Tarih",
        _ => return None,
    })
}

/// `text` without any `magnet:` link: the address belongs to the download
/// field only and must not show up in a summary or a detail chip.
pub fn without_magnets(text: &str) -> String {
    match MAGNET.as_ref() {
        Some(found) => found.replace_all(text, "").into_owned(),
        None => text.to_owned(),
    }
}

/// Splits `lines` (already plain text, one per source line) into `Label: value`
/// details and the rest of the prose.
///
/// A line is a detail when it is short and shaped `Label: value`. A label we
/// know (Genre, Size, Version, Language…) is always accepted; an unknown one
/// ("Important: …" in a news post) only when the item also has at least two
/// known labels, i.e. it really is a details block.
pub fn meta_of(lines: &[String]) -> (Vec<MetaPair>, Vec<String>) {
    let Some(shape) = DETAIL.as_ref() else {
        return (Vec::new(), lines.to_vec());
    };
    struct Candidate {
        index: usize,
        key: String,
        known: bool,
        value: String,
    }
    let mut found = Vec::new();
    for (index, line) in lines.iter().enumerate() {
        // List bullets and similar markers in front of a label do not count.
        let text = line.trim().trim_start_matches(|c: char| !c.is_alphanumeric());
        let Some(caps) = shape.captures(text) else { continue };
        let label = caps[1].trim();
        let value = caps[2].split_whitespace().collect::<Vec<_>>().join(" ");
        let lower = value.to_ascii_lowercase();
        if value.is_empty() || value.contains("://") || value.starts_with("//") || lower.contains("magnet:") || lower.contains(".torrent") {
            continue;
        }
        let (key, known) = match canonical(label) {
            Some(name) => (name.to_owned(), true),
            None => (label.to_owned(), false),
        };
        found.push(Candidate { index, key, known, value });
    }
    let block = found.iter().filter(|c| c.known).count() >= KNOWN_LABELS_NEEDED;
    let mut pairs: Vec<MetaPair> = Vec::new();
    let mut used = Vec::new();
    for c in found {
        if !(c.known || block) || pairs.len() >= MAX_PAIRS || pairs.iter().any(|p| p.key == c.key) {
            continue;
        }
        used.push(c.index);
        pairs.push(MetaPair { key: c.key, value: c.value });
    }
    let rest = lines.iter().enumerate().filter(|(i, _)| !used.contains(i)).map(|(_, l)| l.clone()).collect();
    (pairs, rest)
}

/// The first valid magnet link in `texts` (HTML, plain text or link targets),
/// normalized: only the info hash, a short name and a few tracker addresses
/// survive, so what is stored and later handed to the torrent client is small
/// and predictable.
pub fn find_magnet<'a>(texts: impl IntoIterator<Item = &'a str>) -> Option<String> {
    let found = MAGNET.as_ref()?;
    texts.into_iter().find_map(|text| {
        let text = text.replace("&amp;", "&");
        found.find_iter(&text).find_map(|m| clean_magnet(m.as_str()))
    })
}

fn clean_magnet(raw: &str) -> Option<String> {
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

    fn lines(text: &str) -> Vec<String> {
        text.lines().map(str::to_owned).collect()
    }

    const HASH: &str = "0123456789abcdef0123456789abcdef01234567";

    #[test]
    fn a_details_block_becomes_labelled_pairs_and_leaves_the_prose() {
        let (pairs, rest) = meta_of(&lines(
            "Genres/Tags: Action, RPG\nOriginal Size: 5.4 GB\nVersion: 1.2.3\nLanguages: EN, TR\nA short blurb about the game.",
        ));
        let got: Vec<(&str, &str)> = pairs.iter().map(|p| (p.key.as_str(), p.value.as_str())).collect();
        assert_eq!(got, [("Tür", "Action, RPG"), ("Boyut", "5.4 GB"), ("Sürüm", "1.2.3"), ("Dil", "EN, TR")]);
        assert_eq!(rest, ["A short blurb about the game."]);
    }

    #[test]
    fn turkish_labels_and_an_unknown_label_inside_a_block_are_kept() {
        let (pairs, _) = meta_of(&lines("Tür: Aksiyon\nBoyut: 2 GB\nPlatform: PC"));
        let keys: Vec<&str> = pairs.iter().map(|p| p.key.as_str()).collect();
        assert_eq!(keys, ["Tür", "Boyut", "Platform"]);
    }

    #[test]
    fn prose_with_a_colon_is_not_a_detail() {
        let (pairs, rest) = meta_of(&lines("Important: update your system before rebooting\nSee https://a.test/x for notes: thanks"));
        assert!(pairs.is_empty());
        assert_eq!(rest.len(), 2);
        // One known label alone still counts, but an unknown one next to it does not.
        let (pairs, _) = meta_of(&lines("Version: 2\nImportant: read this"));
        assert_eq!(pairs.len(), 1);
    }

    #[test]
    fn long_values_duplicates_and_the_pair_limit_are_respected() {
        let long = format!("Genre: {}", "x".repeat(200));
        assert!(meta_of(&lines(&long)).0.is_empty());
        let (pairs, _) = meta_of(&lines("Size: 1 GB\nSize: 2 GB\nBoyut: 3 GB"));
        assert_eq!(pairs.len(), 1);
        let many: String = (0..30).map(|n| format!("Version: {n}\nLabel{}: v\n", "x".repeat(n % 5))).collect();
        assert!(meta_of(&lines(&many)).0.len() <= MAX_PAIRS);
    }

    #[test]
    fn magnet_addresses_never_become_details_or_prose() {
        let line = format!("Download: magnet:?xt=urn:btih:{HASH}&dn=Game");
        let (pairs, _) = meta_of(&lines(&format!("Version: 1\nSize: 2 GB\n{line}")));
        assert_eq!(pairs.len(), 2, "a magnet value is not a detail");
        assert_eq!(without_magnets(&line).trim(), "Download:");
        assert_eq!(without_magnets("plain text"), "plain text");
    }

    #[test]
    fn a_valid_magnet_is_normalized() {
        let html = format!(
            r#"<a href="magnet:?xt=urn:btih:{HASH}&amp;dn=Some%20Game&amp;tr=udp%3A%2F%2Ft.test%3A80&amp;tr=ftp://bad.test&amp;x.pe=1.2.3.4:5">get</a>"#
        );
        assert_eq!(
            find_magnet([html.as_str()]).as_deref(),
            Some(format!("magnet:?xt=urn:btih:{HASH}&dn=Some%20Game&tr=udp%3A%2F%2Ft.test%3A80").as_str())
        );
    }

    #[test]
    fn broken_or_oversized_magnets_are_ignored() {
        assert_eq!(find_magnet(["magnet:?xt=urn:btih:xyz"]), None);
        assert_eq!(find_magnet(["magnet:?dn=No+hash"]), None);
        assert_eq!(find_magnet(["magnet:?xt=urn:sha1:0123456789abcdef0123456789abcdef01234567"]), None);
        let huge = format!("magnet:?xt=urn:btih:{HASH}&dn={}", "a".repeat(3_000));
        assert_eq!(find_magnet([huge.as_str()]), None);
        // Base32 hashes are accepted.
        let base32 = "magnet:?xt=urn:btih:abcdefghijklmnopqrstuvwxyz234567";
        assert!(find_magnet([base32]).is_some());
        // The first text with a good magnet wins.
        assert!(find_magnet(["nothing", &format!("magnet:?xt=urn:btih:{HASH}")]).is_some());
    }
}
