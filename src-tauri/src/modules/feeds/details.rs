//! What an item says about itself, beyond its prose: `Label: value` details.
//! Pure; no site-specific rules — only generic shapes. Magnet links are
//! `core::magnet`'s job.

use std::sync::LazyLock;

use regex::Regex;

use super::model::MetaPair;

pub const MAX_PAIRS: usize = 10;
const MAX_KEY_CHARS: usize = 24;
const MAX_VALUE_CHARS: usize = 120;
/// A detail chip stays short: a longer value is cut here.
const MAX_CHIP_CHARS: usize = 60;
/// A block of details has at least this many known labels.
const KNOWN_LABELS_NEEDED: usize = 2;

static DETAIL: LazyLock<Option<Regex>> = LazyLock::new(|| {
    Regex::new(&format!(r"^(\p{{L}}[\p{{L}} /&\-]{{1,{}}}?)\s*:\s*(\S.{{0,{}}})$", MAX_KEY_CHARS - 1, MAX_VALUE_CHARS - 1)).ok()
});

/// Labels that only describe where a file can be downloaded from: never a chip.
fn is_hosting_label(label: &str) -> bool {
    let key = label.trim().to_lowercase();
    const HOSTING: &[&str] = &["filehoster", "file hoster", "filehosters", "file hosters", "hoster", "hosters", "hosting", "host"];
    HOSTING.contains(&key.as_str()) || key.contains("mirror") || key.contains("direct link") || key.starts_with("click to")
}

static FILE_DUMP: LazyLock<Option<Regex>> =
    LazyLock::new(|| Regex::new(r"(?i)\.part\d+\b|\.(?:rar|7z|zip|iso)(?:\s|$|[,;)\]])").ok());

/// A line that starts the raw download-link noise of a release post: mirror
/// headings, "click to show direct links", file hoster lists, archive part names.
fn is_download_noise(line: &str) -> bool {
    let lower = line.to_lowercase();
    ["download mirror", "direct link", "click to show", "filehoster", "file hoster", "mirrors"]
        .iter()
        .any(|marker| lower.contains(marker))
        || FILE_DUMP.as_ref().is_some_and(|re| re.is_match(line))
}

/// The prose up to where download-link noise begins (everything from that
/// line on is dropped); empty when there is no meaningful text before it.
pub fn without_download_noise(lines: &[String]) -> Vec<String> {
    lines.iter().take_while(|l| !is_download_noise(l)).cloned().collect()
}

fn short_value(value: &str) -> Option<String> {
    if value.chars().count() <= MAX_CHIP_CHARS {
        return Some(value.to_owned());
    }
    let mut cut: String = value.chars().take(MAX_CHIP_CHARS).collect();
    if let Some(space) = cut.rfind(' ') {
        cut.truncate(space);
    }
    let trimmed = cut.trim_end_matches([',', ';', ' ']);
    Some(format!("{trimmed}…"))
}

/// The label every known spelling is shown under (Turkish UI).
fn canonical(label: &str) -> Option<&'static str> {
    let key = label.trim().to_lowercase();
    Some(match key.as_str() {
        "genre" | "genres" | "genres/tags" | "tags" | "tag" | "category" | "categories" | "tür" | "türler" | "tur" => "Tür",
        "size" | "original size" | "repack size" | "file size" | "download size" | "boyut" | "boyutu" => "Boyut",
        "version" | "game version" | "app version" | "game build" | "build" | "ver" | "sürüm" | "surum" => "Sürüm",
        "language" | "languages" | "dil" | "diller" | "interface language" => "Dil",
        "developer" | "developers" | "publisher" | "company" | "companies" | "studio" | "geliştirici" | "yayıncı" | "yapımcı" => {
            "Yapımcı"
        }
        "release date" | "released" | "date" | "tarih" | "çıkış tarihi" => "Tarih",
        _ => return None,
    })
}

/// Splits `lines` (already plain text, one per source line) into `Label: value`
/// details and the rest of the prose.
///
/// A line is a detail when it is short and shaped `Label: value` with a label
/// we know (Genre, Size, Version, Language…, see `canonical`). No other label
/// ever becomes a chip. When the item has a details block (two or more known
/// labels), its unknown `Label: value` lines (feature lists, hosters…) are
/// dropped; elsewhere they stay prose.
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
    let mut dropped = Vec::new();
    for (index, line) in lines.iter().enumerate() {
        // List bullets and similar markers in front of a label do not count.
        let text = line.trim().trim_start_matches(|c: char| !c.is_alphanumeric());
        let Some(caps) = shape.captures(text) else { continue };
        let label = caps[1].trim();
        if is_hosting_label(label) {
            dropped.push(index);
            continue;
        }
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
    // Only the fixed set of labels ever becomes a chip. Inside a details block
    // (two or more known labels) the other `Label: value` lines are feature
    // lists and the like: no chip, and no prose either.
    let block = found.iter().filter(|c| c.known).count() >= KNOWN_LABELS_NEEDED;
    let mut pairs: Vec<MetaPair> = Vec::new();
    let mut used = Vec::new();
    for c in found {
        if !c.known {
            if block {
                dropped.push(c.index);
            }
            continue;
        }
        if pairs.len() >= MAX_PAIRS || pairs.iter().any(|p| p.key == c.key) {
            continue;
        }
        let Some(value) = short_value(&c.value) else { continue };
        used.push(c.index);
        pairs.push(MetaPair { key: c.key, value });
    }
    let rest = lines.iter().enumerate().filter(|(i, _)| !used.contains(i) && !dropped.contains(i)).map(|(_, l)| l.clone()).collect();
    (pairs, rest)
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
    fn only_the_fixed_labels_become_chips_and_feature_lists_vanish_from_a_block() {
        let (pairs, rest) = meta_of(&lines(
            "Tür: Aksiyon\nBoyut: 2 GB\nAllies and quests: Yes\nPrecise movement: Yes\nGame version: 1.4.2\nFilehoster: DataNodes\nPlatform: PC\nA short blurb.",
        ));
        let got: Vec<(&str, &str)> = pairs.iter().map(|p| (p.key.as_str(), p.value.as_str())).collect();
        assert_eq!(got, [("Tür", "Aksiyon"), ("Boyut", "2 GB"), ("Sürüm", "1.4.2")]);
        assert_eq!(rest, ["A short blurb."], "no stray feature lines in the summary either");
        // Without a block of known labels an unknown line is just prose.
        let (pairs, rest) = meta_of(&lines("Platform: PC\nNote: patch out soon"));
        assert!(pairs.is_empty() && rest.len() == 2);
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
    fn hosting_and_mirror_lines_never_become_chips() {
        let (pairs, _) = meta_of(&lines(
            "Genres: Action\nSize: 3 GB\nFilehoster: Rapidgator, Nitroflare\nDirect Links: Click to show\nDownload Mirrors: 3\nMirrors: a, b",
        ));
        let keys: Vec<&str> = pairs.iter().map(|p| p.key.as_str()).collect();
        assert_eq!(keys, ["Tür", "Boyut"]);
    }

    #[test]
    fn chip_values_are_cut_to_a_short_length() {
        let long_known = format!("Genres: {}", ["Action", "Adventure", "Indie", "RPG", "Simulation", "Strategy", "Racing", "Sports"].join(", "));
        let (pairs, _) = meta_of(&lines(&format!("{long_known}\nSize: 2 GB")));
        let keys: Vec<&str> = pairs.iter().map(|p| p.key.as_str()).collect();
        assert_eq!(keys, ["Tür", "Boyut"]);
        let genre = &pairs[0].value;
        assert!(genre.chars().count() <= MAX_CHIP_CHARS + 1 && genre.ends_with('…') && !genre.contains(",…"), "{genre}");
    }

    #[test]
    fn a_summary_stops_where_the_download_link_dump_begins() {
        let prose = lines("A tense roguelike about escaping.\nDownload Mirrors (Direct Links)\nClick to show direct links\nGame.part1.rar");
        assert_eq!(without_download_noise(&prose), ["A tense roguelike about escaping."]);
        let only_noise = lines("Filehoster: Rapidgator\nGame.part1.rar\nGame.part2.rar");
        assert!(without_download_noise(&only_noise).is_empty());
        let clean = lines("First paragraph.\nSecond paragraph about the .NET runtime.");
        assert_eq!(without_download_noise(&clean).len(), 2);
    }

    #[test]
    fn magnet_addresses_never_become_details_or_prose() {
        let line = format!("Download: magnet:?xt=urn:btih:{HASH}&dn=Game");
        let (pairs, _) = meta_of(&lines(&format!("Version: 1\nSize: 2 GB\n{line}")));
        assert_eq!(pairs.len(), 2, "a magnet value is not a detail");
        assert_eq!(crate::core::magnet::strip(&line).trim(), "Download:");
        assert_eq!(crate::core::magnet::strip("plain text"), "plain text");
    }
}
