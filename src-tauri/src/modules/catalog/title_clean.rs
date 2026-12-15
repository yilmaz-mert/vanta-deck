//! Repack release titles → the base game name and a version hint. Pure.
//!
//! `"Elden Ring: Deluxe Edition (v1.10 + DLC, MULTi14) [FitGirl Repack]"`
//! becomes `Elden Ring` with version `v1.10`. The base name is what the Steam
//! cover search and the library match use, so it drops: bracketed groups
//! (`[...]`, `(...)`, `{...}`), everything from the first release-noise word
//! on (`v1.2`, `Build 123`, `+ DLC`, `MULTi14`, `RePack`, group tags…) and a
//! trailing edition (`Deluxe Edition`, `GOTY`…). No site-specific rules: only
//! words every release scene uses.
//!
//! [`fallback_cover_query`] shortens a base name further for a second Steam
//! search; the base name itself (card title, cover key) stays as it is.

use std::sync::LazyLock;

use regex::Regex;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Cleaned {
    /// The base game name; never empty for a title with any letter or digit.
    pub title: String,
    /// `v1.2.3` / `Build 15466681` / `1.0.28324`, when the release names one.
    pub version: Option<String>,
}

const MAX_VERSION_CHARS: usize = 40;

static VERSION: LazyLock<Option<Regex>> =
    LazyLock::new(|| Regex::new(r"(?i)(?:^|[^a-z0-9])v\s?(\d+(?:\.\d+)*[a-z]?(?:_[0-9a-z]+)*)").ok());
static BUILD: LazyLock<Option<Regex>> = LazyLock::new(|| Regex::new(r"(?i)\bbuild[\s.]*(\d[\d.]*\d|\d)").ok());
static DOTTED: LazyLock<Option<Regex>> = LazyLock::new(|| Regex::new(r"(?:^|[^\w.])(\d+\.\d+(?:\.\d+)+)\b").ok());
static BRACKETS: LazyLock<Option<Regex>> = LazyLock::new(|| Regex::new(r"\[[^\[\]]*\]|\([^()]*\)|\{[^{}]*\}").ok());
/// Scene tags glued with a dash: `Game-CODEX`, `Game.v1.2-TENOKE`.
static GROUP_SUFFIX: LazyLock<Option<Regex>> = LazyLock::new(|| {
    Regex::new(&format!(r"(?i)-(?:{}|{})\b", GROUPS.join("|"), DASH_GROUPS.join("|"))).ok()
});
static EDITION: LazyLock<Option<Regex>> = LazyLock::new(|| {
    Regex::new(
        r"(?i)[\s:,\-–—]*\b(?:(?:the\s+)?(?:digital\s+|super\s+)?(?:deluxe|ultimate|gold|complete|definitive|goty|game\s+of\s+the\s+year|enhanced|premium|special|collector'?s|standard|anniversary|legendary|platinum|launch|director'?s)\s+(?:edition|cut|bundle)|goty)\s*$",
    )
    .ok()
});

/// ` – … Edition`: an edition of any name after the last spaced dash.
static DASH_EDITION: LazyLock<Option<Regex>> =
    LazyLock::new(|| Regex::new(r"(?i)^(.*\S)\s+[-–—]\s+[^:–—]*\b(?:edition|cut|bundle|goty|remaster|remastered)\s*$").ok());
/// The same without a dash: a known phrase, or the one word before `Edition`.
static ANY_EDITION: LazyLock<Option<Regex>> = LazyLock::new(|| {
    Regex::new(
        r"(?i)[\s:,\-–—]+(?:(?:the\s+)?(?:game\s+of\s+the\s+year|digital\s+deluxe|super\s+deluxe|day\s+one|[\w'’]+)\s+(?:edition|cut|bundle)|goty|remaster|remastered)\s*$",
    )
    .ok()
});
/// `& Soundtrack Bundle`, `and Digital Artbook`: what a package adds to the game.
/// Only words for such extras, so `Ratchet & Clank` stays one name.
static EXTRAS: LazyLock<Option<Regex>> = LazyLock::new(|| {
    Regex::new(
        r"(?i)\s+(?:&|and)\s+(?:(?:the|official|original|digital|game)\s+)*(?:soundtrack|ost|art\s?book|season\s+pass|supporter\s+pack|bonus\s+content|dlcs?)\b[^:–—]*$",
    )
    .ok()
});
/// `: WEC Full Access Bundle`, ` Full Access`: the package with everything in
/// it, with the short capitals (a series' name) that may stand before it.
static FULL_ACCESS: LazyLock<Option<Regex>> =
    LazyLock::new(|| Regex::new(r"[\s:,\-–—]+(?:[A-Z]{2,6}\s+)?(?i:full\s+access(?:\s+(?:edition|bundle|pack|pass))?)\s*$").ok());
/// ` – Subtitle` / `: Subtitle`, the last one. A separator needs a space
/// beside it: `NieR:Automata` and `Spider-Man` are one name.
static SUBTITLE: LazyLock<Option<Regex>> = LazyLock::new(|| Regex::new(r"^(.*\S)(?:\s*:\s+|\s+[-–—]\s+)\S.*$").ok());

/// Release groups and repackers: a word that is one of these ends the name.
/// Only distinctive names; ordinary words some groups use go in [`DASH_GROUPS`].
const GROUPS: &[&str] = &[
    "fitgirl", "dodi", "elamigos", "kaos", "xatab", "chovka", "codex", "skidrow", "plaza", "cpy", "tenoke", "flt", "empress",
    "razor1911", "tinyiso", "goldberg", "steamrip", "gog", "anadius",
];
/// Groups whose name is also an ordinary word: noise only glued with a dash (`Game-RUNE`).
const DASH_GROUPS: &[&str] = &["rune", "doge", "hoodlum", "reloaded", "prophet", "darksiders"];

/// Words that start the release-noise tail of a title.
const NOISE: &[&str] = &["build", "repack", "repacked", "update", "updated", "incl", "including", "portable", "cracked"];

/// Splits `raw` into the base game name and its version hint.
pub fn clean(raw: &str) -> Cleaned {
    Cleaned { title: base_name(raw), version: version_hint(raw) }
}

/// The version the release names: `v…` first, then `Build …`, then a bare
/// dotted number with at least three parts.
pub fn version_hint(raw: &str) -> Option<String> {
    let found = capture(&VERSION, raw)
        .map(|v| format!("v{v}"))
        .or_else(|| capture(&BUILD, raw).map(|b| format!("Build {b}")))
        .or_else(|| capture(&DOTTED, raw))?;
    let found = found.trim_end_matches(['.', '-', '_']);
    (found.chars().count() <= MAX_VERSION_CHARS).then(|| found.to_owned())
}

/// A shorter name to search Steam for when `clean_title` itself finds
/// nothing: without its editions and packages (`Game: Sub – Midnight Edition`,
/// `Game: Sub & Soundtrack Bundle` → `Game: Sub`), or, when it names none, without its last subtitle (`Game:
/// Sub` → `Game`). `None` when nothing can be dropped. Only a search term:
/// the results are still compared with the full title.
pub fn fallback_cover_query(clean_title: &str) -> Option<String> {
    let full = clean_title.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut name = full.clone();
    while let Some(shorter) = without_edition(&name) {
        name = shorter;
    }
    if name == full {
        name = usable(&capture(&SUBTITLE, &full)?)?;
    }
    Some(name)
}

/// `name` without its last edition or package; always shorter than `name`.
fn without_edition(name: &str) -> Option<String> {
    let before = |pattern: &LazyLock<Option<Regex>>| usable(&name[..pattern.as_ref()?.find(name)?.start()]);
    // The two packages first: `ANY_EDITION` would take only their last two words.
    before(&EXTRAS)
        .or_else(|| before(&FULL_ACCESS))
        .or_else(|| capture(&DASH_EDITION, name).and_then(|rest| usable(&rest)))
        .or_else(|| before(&ANY_EDITION))
}

/// `name` tidied (also of the `&` a dropped edition leaves), if it still has
/// a letter or digit.
fn usable(name: &str) -> Option<String> {
    let name = trim_separators(trim_separators(name).trim_end_matches('&'));
    name.chars().any(char::is_alphanumeric).then_some(name)
}

fn capture(pattern: &LazyLock<Option<Regex>>, text: &str) -> Option<String> {
    pattern.as_ref()?.captures(text)?.get(1).map(|m| m.as_str().to_owned())
}

fn base_name(raw: &str) -> String {
    let mut text = raw.trim().to_owned();
    // Groups inside groups: strip the innermost until none is left.
    if let Some(brackets) = BRACKETS.as_ref() {
        loop {
            let next = brackets.replace_all(&text, " ").into_owned();
            if next == text {
                break;
            }
            text = next;
        }
    }
    // An opening bracket that is never closed starts noise too.
    if let Some(open) = text.find(['[', '(', '{']).filter(|&at| at > 0) {
        text.truncate(open);
    }
    if let Some(groups) = GROUP_SUFFIX.as_ref() {
        text = groups.replace_all(&text, " ").into_owned();
    }
    // Scene style `Game.Name.v1.2`: dots and underscores are spaces.
    text = text.replace('_', " ");
    if !text.trim().contains(' ') {
        text = text.replace('.', " ");
    }
    let words: Vec<&str> = text.split_whitespace().collect();
    let cut = noise_start(&words).unwrap_or(words.len());
    let mut name = words[..cut].join(" ");
    name = trim_separators(&name);
    if let Some(edition) = EDITION.as_ref() {
        let without = trim_separators(&edition.replace(&name, ""));
        if without.chars().any(char::is_alphanumeric) {
            name = without;
        }
    }
    if name.chars().any(char::is_alphanumeric) {
        return name;
    }
    // Nothing but noise: the title as it came, still on one line.
    raw.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Index of the first word (never the first one) that begins release noise.
fn noise_start(words: &[&str]) -> Option<usize> {
    let bare = |w: &str| w.trim_matches(|c: char| !c.is_alphanumeric()).to_lowercase();
    (1..words.len()).find(|&i| {
        let word = words[i];
        let lower = bare(word);
        let next = words.get(i + 1).map(|w| bare(w)).unwrap_or_default();
        word.starts_with('+')
            || is_version_word(&lower)
            || NOISE.contains(&lower.as_str())
            || lower.strip_prefix("multi").is_some_and(|n| n.bytes().all(|b| b.is_ascii_digit()))
            || GROUPS.contains(&lower.as_str())
            || lower == "dlc"
            || lower == "dlcs"
            || ((lower == "all" || lower.bytes().all(|b| b.is_ascii_digit())) && (next == "dlc" || next == "dlcs"))
            || (lower == "early" && next == "access")
            || (lower == "free" && next == "download")
            || (lower == "by" && i >= 2 && bare(words[i - 1]).contains("repack"))
    })
}

/// `v1`, `v1.2.3`, `v0.3.2.53813` or `1.0.28324` (three or more parts).
fn is_version_word(word: &str) -> bool {
    let mut chars = word.chars();
    if word.starts_with('v') {
        chars.next();
        return chars.next().is_some_and(|c| c.is_ascii_digit());
    }
    let parts: Vec<&str> = word.split('.').collect();
    parts.len() >= 3 && parts.iter().all(|p| !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit()))
}

/// Trailing (and leading) separators and dangling punctuation.
fn trim_separators(text: &str) -> String {
    text.trim_matches(|c: char| c.is_whitespace() || matches!(c, '-' | '–' | '—' | ':' | ',' | ';' | '/' | '|' | '+' | '~' | '"'))
        .trim_end_matches('.')
        .trim()
        .to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn check(raw: &str, title: &str, version: Option<&str>) {
        let got = clean(raw);
        assert_eq!(got.title, title, "title of {raw}");
        assert_eq!(got.version.as_deref(), version, "version of {raw}");
    }

    #[test]
    fn fitgirl_style_titles() {
        check("Elden Ring: Deluxe Edition (v1.10 + DLC, MULTi14) [FitGirl Repack]", "Elden Ring", Some("v1.10"));
        check("Hollow Knight: Silksong (v1.0.28324, MULTi10) [FitGirl Repack]", "Hollow Knight: Silksong", Some("v1.0.28324"));
        check(
            "Black Myth: Wukong Deluxe Edition (Build 15466681 + DLC + Bonus OST) [FitGirl Repack]",
            "Black Myth: Wukong",
            Some("Build 15466681"),
        );
        check(
            "The Witcher 3: Wild Hunt - Complete Edition (v4.04a_redkit_update_2 + DLCs) [FitGirl Repack]",
            "The Witcher 3: Wild Hunt",
            Some("v4.04a_redkit_update_2"),
        );
        check(
            "S.T.A.L.K.E.R. 2: Heart of Chornobyl - Ultimate Edition (v1.0.1 + 3 DLCs + Bonus Content, MULTi17) [FitGirl Repack]",
            "S.T.A.L.K.E.R. 2: Heart of Chornobyl",
            Some("v1.0.1"),
        );
        check("Frostpunk 2 – Deluxe Edition (v1.1.0 + 2 DLCs + Bonus Content, MULTi13) [FitGirl Repack, Selective Download - from 15.2 GB]", "Frostpunk 2", Some("v1.1.0"));
    }

    #[test]
    fn dodi_style_titles() {
        check("Baldur's Gate 3 - v4.1.1.5009956 + Bonus Content [DODI Repack]", "Baldur's Gate 3", Some("v4.1.1.5009956"));
        check("Lies of P - Deluxe Edition v1.5.0.0 + DLC + Multiplayer Fix [DODI Repack]", "Lies of P", Some("v1.5.0.0"));
        check(
            "Grand Theft Auto V - Enhanced Edition, Build 814.9 + Bonus Content [DODI Repack]",
            "Grand Theft Auto V",
            Some("Build 814.9"),
        );
        check("Need for Speed Unbound: Palace Edition - v1.0.1.6 + DLC - [DODI Repack]", "Need for Speed Unbound: Palace Edition", Some("v1.0.1.6"));
    }

    #[test]
    fn gog_scene_and_other_repackers() {
        check("Stardew Valley v1.6.8 [GOG]", "Stardew Valley", Some("v1.6.8"));
        check("Hades II [Build 18235563] (Early Access)", "Hades II", Some("Build 18235563"));
        check("Dead Island 2: Gold Edition - v1.0 + 7 DLCs - RePack by Chovka", "Dead Island 2", Some("v1.0"));
        check("Palworld.v0.3.2.53813-TENOKE", "Palworld", Some("v0.3.2.53813"));
        check("Cyberpunk_2077-GOG", "Cyberpunk 2077", None);
        check("Minecraft Dungeons: Ultimate Edition, v1.17.0.0 + 6 DLCs", "Minecraft Dungeons", Some("v1.17.0.0"));
        check("God of War Ragnarök + Bonus (Build 13910445)", "God of War Ragnarök", Some("Build 13910445"));
        check("Sons of the Forest 1.0.28324 Early Access SteamRIP", "Sons of the Forest", Some("1.0.28324"));
        check("Red Dead Redemption 2: Ultimate Edition – v1491.50 + Bonus Content, MULTi13", "Red Dead Redemption 2", Some("v1491.50"));
    }

    #[test]
    fn the_second_cover_search_drops_editions_first_then_the_subtitle() {
        for (title, query) in [
            ("Castlevania: Belmont's Curse – Midnight Edition", "Castlevania: Belmont's Curse"),
            ("Castlevania: Belmont’s Curse Midnight Edition", "Castlevania: Belmont’s Curse"),
            ("Need for Speed Unbound: Palace Edition", "Need for Speed Unbound"),
            ("Assassin's Creed Valhalla - Dawn of Ragnarok Edition", "Assassin's Creed Valhalla"),
            ("Frostpunk 2 – Digital Deluxe Edition", "Frostpunk 2"),
            ("Dead Island 2: Ultimate Edition", "Dead Island 2"),
            ("Mafia: Definitive Edition", "Mafia"),
            ("Borderlands 2 Game of the Year Edition", "Borderlands 2"),
            ("Borderlands: GOTY", "Borderlands"),
            ("Dark Souls: Remastered", "Dark Souls"),
            ("Grand Theft Auto: San Andreas – The Definitive Edition", "Grand Theft Auto: San Andreas"),
            ("Death Stranding Director's Cut", "Death Stranding"),
            ("Alan Wake Remastered - Complete Edition", "Alan Wake"),
            // Packages: the game with its soundtrack, or with everything.
            ("Hollow Knight: Silksong & Soundtrack Bundle", "Hollow Knight: Silksong"),
            ("Le Mans Ultimate: WEC Full Access Bundle", "Le Mans Ultimate"),
            ("Le Mans Ultimate: WEC Full Access", "Le Mans Ultimate"),
            ("NBA 2K25 Full Access Bundle", "NBA 2K25"),
            ("Hades and Original Soundtrack", "Hades"),
            ("Hades & Digital Artbook – Deluxe Edition", "Hades"),
            ("Dead Island 2: Complete Bundle", "Dead Island 2"),
            ("Dead Island 2 Collector's Bundle", "Dead Island 2"),
            ("Hades & Bastion Bundle", "Hades"),
            ("Ratchet & Clank: Rift Apart – Digital Deluxe Edition", "Ratchet & Clank: Rift Apart"),
            // No edition: the last subtitle goes.
            ("Cyberpunk 2077: Phantom Liberty", "Cyberpunk 2077"),
            ("The Witcher 3: Wild Hunt – Blood and Wine", "The Witcher 3: Wild Hunt"),
        ] {
            assert_eq!(fallback_cover_query(title).as_deref(), Some(query), "{title}");
        }
        for title in ["Hades II", "Command & Conquer", "Full Access", "Marvel's Spider-Man 2", "NieR:Automata", "Definitive Edition", "GOTY", "", " – "] {
            assert_eq!(fallback_cover_query(title), None, "{title}");
        }
    }

    #[test]
    fn names_that_only_look_like_noise_survive() {
        check("Cyberpunk 2077", "Cyberpunk 2077", None);
        check("Build A Rocket Boy", "Build A Rocket Boy", None);
        check("DLC Quest", "DLC Quest", None);
        check("Definitive Edition", "Definitive Edition", None);
        check("Hitman 3 (2021)", "Hitman 3", None);
        check("Devolver Bootleg", "Devolver Bootleg", None);
        check("[FitGirl Repack]", "[FitGirl Repack]", None);
    }
}
