//! Repack release titles → the base game name and a version hint. Pure.
//!
//! `"Elden Ring: Deluxe Edition (v1.10 + DLC, MULTi14) [FitGirl Repack]"`
//! becomes `Elden Ring` with version `v1.10`. The base name is what the Steam
//! cover search and the library match use, so it drops: bracketed groups
//! (`[...]`, `(...)`, `{...}`), everything from the first release-noise word
//! on (`v1.2`, `Build 123`, `+ DLC`, `MULTi14`, `RePack`, group tags…) and a
//! trailing edition (`Deluxe Edition`, `GOTY`…). No site-specific rules: only
//! words every release scene uses. The version is looked for behind the name,
//! so a name with a number of its own (`Sniper Elite V2`) is no version.
//!
//! Only what is surely no part of a name goes. The doubtful rest (a lone
//! number at the end, the other half of `A / B`) is left to
//! [`cover_queries`]: further Steam searches for a title Steam does not know.
//! The base name itself (card title, cover key) stays as it is.

use std::sync::LazyLock;

use regex::Regex;

use crate::core::title::normalize_title;

/// Raised whenever `clean` gives another result for the same title: stored
/// entries of an older version are cleaned again once (`service`).
pub const CLEANER_VERSION: i64 = 2;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Cleaned {
    /// The base game name; never empty for a title with any letter or digit.
    pub title: String,
    /// `v1.2.3` / `Build 15466681` / `1.0.28324`, when the release names one.
    pub version: Option<String>,
}

const MAX_VERSION_CHARS: usize = 40;

static VERSION: LazyLock<Option<Regex>> =
    LazyLock::new(|| Regex::new(r"(?i)(?:^|[^a-z0-9])v{1,2}\.?\s?(\d{4}-\d{1,2}-\d{1,2}|\d{1,2}/\d{1,2}/\d{2,4}\b|\d+(?:\.\d+)*[a-z0-9]*(?:_[0-9a-z]+)*)").ok());
/// `Version 42`, `Revision 12469`, `Rev. 603296`, `v.rev_23644`, `Version a7e37f30e71`.
static SPELLED_VERSION: LazyLock<Option<Regex>> = LazyLock::new(|| {
    Regex::new(r"(?i)(?:^|[^a-z0-9])(?:version|revision|rev|ver)[\s._#]*(?:cs:)?(\d+(?:\.\d+)*[a-z0-9]*|[a-f]+\d[0-9a-f]{5,})\b").ok()
});
/// Letters between the `v` and its number: `vB11030`, `vRC 0.989.75a`, `vU59-736649`, `vDec.11.2025`, `v.CL34308`, `V.e1.6.0`.
static LETTERED_VERSION: LazyLock<Option<Regex>> =
    LazyLock::new(|| Regex::new(r"(?:^|[^A-Za-z0-9])(v[A-Z][A-Za-z]{0,2}[.\s]?\d[\w.]*(?:-\d+)*|[vV][.:\s]\s?(?:e|cl|CL|cs:|UE\.)\d[\w.]*)").ok());
/// `Patch from v1.21 to v1.22`: up to where the newer one is named.
static PATCH_FROM: LazyLock<Option<Regex>> = LazyLock::new(|| Regex::new(r"(?i)\bpatch\s+from\s.*?\sto\s").ok());
/// `Build 123`, `Build #163`, `Builds 12/34`, `Build MS19.5738`, `Build a7bc905`, `Build Feb 26 2024`, `Build 8/3/2022`, `b25922417`.
static BUILD: LazyLock<Option<Regex>> = LazyLock::new(|| {
    Regex::new(
        r"(?i)\bbuilds?(?:id)?[\s._]*(?:((?:jan|feb|mar|apr|may|jun|jul|aug|sep|oct|nov|dec)[a-z]*\s\d{1,2},?\s\d{4})|(\d{1,2}[/-]\d{1,2}[/-]\d{4})\b|#?((?:[a-z]{1,3}[-_.]?)?\d[\w.]*))|\bb(\d{5,})\b",
    )
    .ok()
});
static DOTTED: LazyLock<Option<Regex>> = LazyLock::new(|| Regex::new(r"(?:^|[^\w.])(\d+\.\d+(?:\.\d+)+)\b").ok());
/// Marks of Russian releases: `PC | Лицензия`, `PC | Repack от…`, and the
/// mod's own version glued behind the game's (`1.25Версия модификации: 0.5`).
static RUSSIAN_TAIL: LazyLock<Option<Regex>> =
    LazyLock::new(|| Regex::new(r"(?i)(?:\s+PC)?\s*\|\s*(?:лицензия|repack)\b.*$|\s+лицензия\b.*$|\s*версия\s+модификации\b.*$").ok());
/// A last word that is only a version: `1.8`, `1.0-12`, `0.024h6`, `1.0.6c`.
static LAST_VERSION: LazyLock<Option<Regex>> =
    LazyLock::new(|| Regex::new(r"(?i)^\d+(?:\.\d+)+[a-z0-9]*(?:[-_][a-z0-9]+)*$").ok());
static BRACKETS: LazyLock<Option<Regex>> = LazyLock::new(|| Regex::new(r"\[[^\[\]]*\]|\([^()]*\)|\{[^{}]*\}").ok());
/// Brackets that are letters of the name when they touch it: `Possessor(s)`, `Event[0]`, `Late[cl-r]`.
static LETTERS: LazyLock<Option<Regex>> = LazyLock::new(|| Regex::new(r"^(?:\(e?s\)|\[(?:\d|[a-z]+-[a-z]+)\])").ok());
/// Scene tags glued with a dash: `Game-CODEX`, `Game.v1.2-TENOKE`.
static GROUP_SUFFIX: LazyLock<Option<Regex>> = LazyLock::new(|| {
    Regex::new(&format!(r"(?i)-(?:{}|{})\b", GROUPS.join("|"), DASH_GROUPS.join("|"))).ok()
});
static EDITION: LazyLock<Option<Regex>> = LazyLock::new(|| {
    Regex::new(
        r"(?i)(?::\s+20\d\d\s+|[\s:,\-–—]*\b)(?:(?:the\s+)?(?:(?:digital|super|enhanced)\s+)*(?:deluxe|ultimate|gold|complete|definitive|goty|game\s+of\s+the\s+year|enhanced|premium|special|collector['’]?s|standard|anniversary|legendary|platinum|launch|director['’]?s)\s+(?:edition|cut|bundle)|goty)[!*]*\s*$",
    )
    .ok()
});
/// Editions said twice, behind a separator: `: Premium Deluxe Edition`, ` – Ultimate Launch Edition`.
/// Without one the first word may be the name's (`Le Mans Ultimate Deluxe Edition`).
static STACKED_EDITION: LazyLock<Option<Regex>> = LazyLock::new(|| {
    Regex::new(
        r"(?i)(?::|\s[-–—])\s+(?:the\s+)?(?:(?:digital|super|enhanced|deluxe|ultimate|gold|complete|definitive|premium|special|legendary|platinum|launch)\s+)+(?:edition|cut|bundle)[!*]*\s*$",
    )
    .ok()
});
/// `: 20th Anniversary Edition`, `: 2-Year Anniversary Edition`, ` – Atlus 35th Digital Anniversary Edition`.
static ANNIVERSARY: LazyLock<Option<Regex>> = LazyLock::new(|| {
    Regex::new(r"(?i)(?:(?::|\s[-–—])\s+\w+\s+|[\s:,\-–—]+)(?:\d+(?:st|nd|rd|th)|\d+-year)\s+(?:digital\s+)?anniversary\s+(?:(?:premium|deluxe)\s+)?(?:edition|bundle)[!*]*\s*$").ok()
});
/// The store a release is from, behind the name: ` – Steam`, ` – GOG/Steam`, `, MS Store`, `: Steam Version`.
static STORE: LazyLock<Option<Regex>> = LazyLock::new(|| {
    Regex::new(r"(?i)(?:(?:\s[-–—]|,)\s+(?:ms\s+store|steam|gog|bethesda\.net)(?:/(?:steam|gog))*(?:\s+versions?)?|:\s+(?:steam|gog)\s+version)\s*$").ok()
});
/// What stands between the name and its version: ` – Dev Build v1.0`, ` – Hotfix / Build 9`, ` – Final Repack`, ` – for v1.10`.
static BEFORE_VERSION: LazyLock<Option<Regex>> = LazyLock::new(|| Regex::new(r"(?i)\s[-–—]\s+(?:dev|hotfix|release|final|for)[\s/]*$").ok());
/// `: Game + Soundtrack`, `: Game & Soundtrack Bundle`, `& Soundtrack Bundle`: the game itself, in a package.
static GAME_ITSELF: LazyLock<Option<Regex>> = LazyLock::new(|| Regex::new(r"(?i)(?::|\s[-–—])\s+game\s*$").ok());
static GAME_AND: LazyLock<Option<Regex>> = LazyLock::new(|| {
    Regex::new(r"(?i)(?:(?::|\s[-–—])?\s+game)?\s+(?:&|and)\s+(?:(?:digital|original|official)\s+)*(?:soundtracks?|ost|art\s?book)\b[^:–—]*$").ok()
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
/// Those of them that are words too: only as the groups write themselves (`My Lovely Empress` is a name).
const SHOUTED_GROUPS: &[&str] = &["codex", "plaza", "empress", "goldberg"];
/// Groups whose name is also an ordinary word: noise only glued with a dash (`Game-RUNE`).
const DASH_GROUPS: &[&str] = &["rune", "doge", "hoodlum", "reloaded", "prophet", "darksiders"];

/// Words that start the release-noise tail of a title.
const NOISE: &[&str] = &["buildid", "repack", "repacked", "updated", "incl", "including", "cracked", "x86", "x64", "x86/x64", "yuzu", "ryujinx", "yuzu/ryujinx"];

/// What a release adds to its game behind a `+`. Without one of these, what
/// follows is more of the name: `Heretic + Hexen`, `Tony Hawk's Pro Skater 1 + 2`.
const ADDED: &[&str] = &[
    "dlc", "dlcs", "all", "bonus", "bonuses", "content", "goodies", "extras", "ost", "osts", "soundtrack", "soundtracks", "artbook", "wallpaper",
    "wallpapers", "windows", "fix", "fixes", "hotfix", "update", "updates", "patch", "patches", "crack", "multiplayer", "online", "co-op", "coop",
    "mod", "mods", "modpack", "pack", "packs", "add-on", "add-ons", "addon", "addons", "emu", "emus", "emulator", "emulators", "ryujinx", "yuzu",
    "unlocker", "trainer", "tool", "tools", "devtools", "editor", "save", "saves", "skin", "skins", "map", "maps", "season", "expansion", "expansions",
    "language", "languages", "voice", "voiceover", "voiceovers", "texture", "textures", "videos", "4k", "manual", "server", "denuvo", "crackfix",
    "crashfix", "savefix", "mini-soundtrack", "upgrade", "files", "roms", "project",
];

/// Words a store may add to a game's name without it being another game.
const EDITION_WORDS: &[&str] =
    &["enhanced", "legacy", "remastered", "remaster", "definitive", "complete", "deluxe", "ultimate", "gold", "goty", "hd", "edition"];
/// Searches one title may cost at most.
const MAX_COVER_QUERIES: usize = 4;

/// Splits `raw` into the base game name and its version hint.
pub fn clean(raw: &str) -> Cleaned {
    // The mod's version behind a Russian mark is not the game's.
    let raw = RUSSIAN_TAIL.as_ref().map_or(raw.into(), |tail| tail.replace(raw, ""));
    let base = base_name(&raw);
    Cleaned { version: version_hint(behind(&raw, &base.whole)).or(base.last_version), title: base.title }
}

/// The version of a release that carries two names: its title and that of its
/// torrent. When a release is renewed one of them is sometimes forgotten: the
/// newer one counts. A version and a build do not compare; then it is the
/// torrent's, which is what gets downloaded.
pub fn newer_hint(title: Option<String>, torrent: Option<String>) -> Option<String> {
    let plain = |version: &str| version.chars().filter(|c| c.is_alphanumeric()).collect::<String>().to_lowercase().trim_start_matches('v').to_owned();
    // `v1.0.1.0` is `v1.0.1`.
    let numbers = |version: &str| -> Vec<u64> {
        let mut numbers: Vec<u64> = version.split(|c: char| !c.is_ascii_digit()).filter_map(|n| n.parse().ok()).collect();
        while numbers.len() > 1 && numbers.last() == Some(&0) {
            numbers.pop();
        }
        numbers
    };
    let is_plain = |version: &str| !plain(version).contains(char::is_alphabetic);
    let is_build = |version: &str| version.starts_with("Build");
    match (title, torrent) {
        // The same, or written shorter there.
        (Some(title), Some(torrent)) if plain(&title).starts_with(&plain(&torrent)) => Some(title),
        (Some(title), Some(torrent)) if is_build(&title) == is_build(&torrent) && numbers(&title) > numbers(&torrent) => Some(title),
        (Some(title), Some(torrent)) if is_plain(&title) && is_plain(&torrent) && numbers(&title) == numbers(&torrent) => Some(title),
        (title, torrent) => torrent.or(title),
    }
}

/// One Steam search for a title's cover.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CoverQuery {
    pub term: String,
    /// The term is a guess at the name: besides a result that fits the full
    /// title, one that is exactly the term ([`same_game`]) is right too.
    pub stands_alone: bool,
}

/// What to search Steam for, in this order, until a result fits: the title
/// itself, the title without its edition or subtitle, the first game of
/// `A + B`, each side of `A / B`, and the title without a last word that may
/// be a build number, an edition or `Portable` (`Meltdown Crew 192`, `Grand
/// Theft Auto V Legacy`). Years and
/// short numbers are names (`Cyberpunk 2077`, `FC 27`).
pub fn cover_queries(clean_title: &str) -> Vec<CoverQuery> {
    let mut queries = vec![CoverQuery { term: clean_title.to_owned(), stands_alone: false }];
    let mut add = |term: Option<String>, stands_alone: bool| {
        if let Some(term) = term
            && queries.len() < MAX_COVER_QUERIES
            && !queries.iter().any(|q| q.term == term)
        {
            queries.push(CoverQuery { term, stands_alone });
        }
    };
    add(fallback_cover_query(clean_title), false);
    if let Some((first, _)) = clean_title.split_once(" + ") {
        add(usable(first), true);
    }
    if clean_title.contains('/') {
        for side in clean_title.split('/').filter(|side| side.chars().filter(|c| c.is_alphanumeric()).count() >= 3) {
            add(usable(side), true);
        }
    }
    if let Some((name, last)) = clean_title.rsplit_once(' ')
        && (is_build_like(last) || last.eq_ignore_ascii_case("portable") || EDITION_WORDS.contains(&last.to_lowercase().as_str()))
    {
        add(usable(name), true);
    }
    queries
}

/// Three or four digits that are no year.
fn is_build_like(word: &str) -> bool {
    (3..=4).contains(&word.len())
        && word.bytes().all(|b| b.is_ascii_digit())
        && !(word.len() == 4 && (word.starts_with("19") || word.starts_with("20")))
}

/// `candidate` is `wanted`, at most with an edition behind it.
pub fn same_game(wanted: &str, candidate: &str) -> bool {
    let (wanted, candidate) = (normalize_title(wanted), normalize_title(candidate));
    !wanted.is_empty()
        && candidate.strip_prefix(&wanted).is_some_and(|rest| {
            rest.is_empty() || (rest.starts_with(' ') && rest.split_whitespace().all(|word| EDITION_WORDS.contains(&word)))
        })
}

/// What `raw` says behind `name`, whatever stands between the name's letters;
/// all of it when the name is not at its start.
fn behind<'a>(raw: &'a str, name: &str) -> &'a str {
    let mut rest = raw;
    for wanted in name.chars().filter(|c| c.is_alphanumeric()) {
        match rest.char_indices().find(|(_, c)| c.is_alphanumeric()) {
            Some((at, c)) if c == wanted => rest = &rest[at + c.len_utf8()..],
            _ => return raw,
        }
    }
    rest
}

/// The version the release names: `v…` first, then `Build …`, then the word
/// written out, then a bare dotted number with at least three parts.
pub fn version_hint(raw: &str) -> Option<String> {
    let raw = PATCH_FROM.as_ref().and_then(|patch| patch.find(raw)).map_or(raw, |patch| &raw[patch.end()..]);
    let found = capture(&VERSION, raw)
        .map(|v| format!("v{v}"))
        .or_else(|| capture(&LETTERED_VERSION, raw))
        .or_else(|| capture(&BUILD, raw).map(|b| format!("Build {b}")))
        // `Version a7e37f30e71` is a commit, as in `Build 4ccdb730`.
        .or_else(|| capture(&SPELLED_VERSION, raw).map(|v| if v.starts_with(char::is_alphabetic) { format!("Build {v}") } else { format!("v{v}") }))
        .or_else(|| capture(&DOTTED, raw))?;
    let found = found.trim_end_matches(['.', '-', '_']);
    (found.chars().count() <= MAX_VERSION_CHARS).then(|| found.to_owned())
}

/// A shorter name to search Steam for when `clean_title` itself finds
/// nothing: without its editions and packages (`Game: Sub – Midnight Edition`,
/// `Game: Sub & Soundtrack Bundle` → `Game: Sub`), or, when it names none, without its last subtitle (`Game:
/// Sub` → `Game`). `None` when nothing can be dropped. Only a search term:
/// the results are still compared with the full title.
fn fallback_cover_query(clean_title: &str) -> Option<String> {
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
    let found = pattern.as_ref()?.captures(text)?;
    // The first group that took part (`BUILD` has one per spelling).
    found.iter().skip(1).flatten().next().map(|m| m.as_str().to_owned())
}

struct BaseName {
    title: String,
    /// The same with its edition: where the name ends in the release title.
    whole: String,
    /// The version its last word was, if it was one.
    last_version: Option<String>,
}

/// Whether the bracket that opens at `at` belongs to the word before it.
fn is_letters(text: &str, at: usize) -> bool {
    text[..at].chars().next_back().is_some_and(char::is_alphanumeric) && LETTERS.as_ref().is_some_and(|letters| letters.is_match(&text[at..]))
}

fn base_name(raw: &str) -> BaseName {
    let mut text = raw.trim().to_owned();
    // Groups inside groups: strip the innermost until none is left.
    if let Some(brackets) = BRACKETS.as_ref() {
        loop {
            let drop = |found: &regex::Captures<'_>| {
                let group = found.get(0);
                group.filter(|group| is_letters(&text, group.start())).map_or(" ", |group| group.as_str()).to_owned()
            };
            let next = brackets.replace_all(&text, drop).into_owned();
            if next == text {
                break;
            }
            text = next;
        }
    }
    // An opening bracket that is never closed starts noise too.
    if let Some((open, _)) = text.match_indices(['[', '(', '{']).find(|&(at, _)| at > 0 && !is_letters(&text, at)) {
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
    // A bracket closed twice leaves one behind.
    let words: Vec<&str> = text.split_whitespace().filter(|word| !matches!(*word, ")" | "]" | "}")).collect();
    let mut cut = noise_start(&words).map_or(words.len(), |at| update_start(&words, at));
    let mut last_version = None;
    let added = words.get(cut).is_some_and(|word| word.starts_with('+'));
    // `Gold Collection – 1.0 + 2.0 + 3.0` is a name, and so is `ReThink 3.5` with something added.
    if cut > 1
        && !words[cut - 2].starts_with('+')
        && (!added || ends_name(words[cut - 2]))
        && LAST_VERSION.as_ref().is_some_and(|version| version.is_match(words[cut - 1]))
    {
        cut -= 1;
        last_version = Some(words[cut].to_owned()).filter(|v| v.chars().count() <= MAX_VERSION_CHARS);
    }
    // What is left of `name` without `pattern`; `name` itself when that is nothing.
    let without = |name: String, pattern: &LazyLock<Option<Regex>>| pattern.as_ref().and_then(|pattern| usable(&pattern.replace(&name, ""))).unwrap_or(name);
    if let Some(mut whole) = usable(&words[..cut].join(" ")) {
        if cut < words.len() {
            whole = without(whole, &BEFORE_VERSION);
        }
        whole = without(whole, &STORE);
        if added {
            whole = without(whole, &GAME_ITSELF);
        }
        // Twice: `Enhanced Edition – Director’s Cut`.
        let title = [&GAME_AND, &ANNIVERSARY, &STACKED_EDITION, &EDITION, &EDITION].into_iter().fold(whole.clone(), without);
        return BaseName { title, whole, last_version };
    }
    // Nothing but noise: the title as it came, still on one line. A name can
    // stand in brackets itself (`[REDACTED] – v1.0`).
    let words: Vec<&str> = raw.split_whitespace().collect();
    let named = words.first().filter(|first| first.starts_with('[') && first.ends_with(']') && words.get(1).is_some_and(|next| is_separator(next)));
    let title = named.map_or_else(|| words.join(" "), |name| (*name).to_owned());
    BaseName { whole: title.clone(), title, last_version: None }
}

/// Where the noise at `at` really begins: an update has a name of its own
/// before that word (`, Season 4 Update`, ` – Glacier Update`, `All In One Update`).
/// Not a numbered one: in `Name – Subtitle Update 3` it has none.
fn update_start(words: &[&str], at: usize) -> usize {
    let bare = |i: usize| words.get(i).map(|w| w.trim_matches(|c: char| !c.is_alphanumeric()).to_lowercase()).unwrap_or_default();
    let named = match bare(at).as_str() {
        "update" => !bare(at + 1).contains(|c: char| c.is_ascii_digit()),
        "patch" | "hotfix" => true,
        _ => false,
    };
    if !named {
        return at;
    }
    if let Some(end) = (1..at).rev().find(|&i| ends_name(words[i])) {
        return end + 1;
    }
    if at > 3 && [bare(at - 3), bare(at - 2), bare(at - 1)] == ["all", "in", "one"] {
        at - 3
    } else if at > 1 && bare(at - 1) == "aio" {
        at - 1
    } else {
        at
    }
}

/// A dash standing alone.
fn is_separator(word: &str) -> bool {
    matches!(word, "-" | "–" | "—")
}

/// Whether the name can end with this word: a dash, or one with a comma or colon.
fn ends_name(word: &str) -> bool {
    is_separator(word) || word.ends_with([',', ':'])
}

/// A version said in words or with letters of its own, which counts only
/// where the name has ended: `Guilty Gear Xrd REV 2` and `NieR Replicant ver.1.22` are names.
fn is_spelled_version(word: &str, numbered: bool) -> bool {
    let lower = word.to_lowercase();
    let has_digit = word.contains(|c: char| c.is_ascii_digit());
    let marks = ["version", "revision", "rev", "ver", "v.rev", "v.update"];
    if marks.iter().any(|mark| lower.strip_prefix(mark).is_some_and(|rest| !rest.starts_with(char::is_alphabetic))) {
        return numbered || has_digit;
    }
    let letters = word.strip_prefix('v').map(|rest| rest.chars().take_while(char::is_ascii_alphabetic).count()).unwrap_or_default();
    let marked = word.get(1..1 + letters).is_some_and(|mark| {
        mark.starts_with(|c: char| c.is_ascii_uppercase()) && (letters <= 3 || mark.bytes().all(|b| b.is_ascii_uppercase()))
    });
    marked && (has_digit || (word.len() == 1 + letters && numbered))
}

/// Index of the first word (never the first one) that begins release noise.
fn noise_start(words: &[&str]) -> Option<usize> {
    let bare = |w: &str| w.trim_matches(|c: char| !c.is_alphanumeric()).to_lowercase();
    (1..words.len()).find(|&i| {
        let word = words[i];
        let lower = bare(word);
        let next = words.get(i + 1).map(|w| bare(w)).unwrap_or_default();
        let ends = i + 1 == words.len();
        let numbered = next.contains(|c: char| c.is_ascii_digit());
        // Behind an edition nothing belongs to the name any more.
        ((word.starts_with('+') && adds(&words[i..]))
            || ((word.starts_with('+') || words[i - 1].ends_with('+')) && matches!(bare(words[i - 1]).as_str(), "edition" | "bundle" | "goty")))
            || (ends_name(words[i - 1]) && is_spelled_version(word, numbered))
            || (is_version_word(&lower) && !is_model(word))
            || (word == "v" && numbered)
            || (lower == "ver" && (numbered || is_month(&next)))
            || NOISE.contains(&lower.as_str())
            // `ABRISS: Build to Destroy`, `Demolish & Build 3` and `SteamWorld Build` are names.
            || (matches!(lower.as_str(), "build" | "builds") && !matches!(words[i - 1], "&" | "and") && ((ends && ends_name(words[i - 1])) || numbered || is_month(&next)))
            // `, HotFix #2`, ` – Patch from v1 to v2`, `, Season 2 Patch + 22 DLCs`
            || (matches!(lower.as_str(), "patch" | "hotfix")
                && words[1..i].iter().any(|word| ends_name(word))
                && ((ends && ends_name(words[i - 1])) || numbered || next == "from" || words.get(i + 1).is_some_and(|word| word.starts_with('+'))))
            // `PES 2021 Season Update` is what the game is called.
            || (lower == "update" && !bare(words[i - 1]).eq("season"))
            || (lower == "portable" && is_separator(words[i - 1]))
            || (matches!(lower.as_str(), "fix" | "hotfix") && is_separator(words[i - 1]) && numbered)
            || lower.strip_prefix("multi").is_some_and(|n| n.bytes().all(|b| b.is_ascii_digit()))
            || (GROUPS.contains(&lower.as_str()) && (!SHOUTED_GROUPS.contains(&lower.as_str()) || !word.contains(char::is_lowercase)))
            || lower == "dlc"
            || lower == "dlcs"
            || ((lower == "all" || lower.bytes().all(|b| b.is_ascii_digit())) && (next == "dlc" || next == "dlcs"))
            || (lower == "early" && next == "access")
            || (lower == "free" && next == "download")
            || (lower == "selective" && matches!(next.as_str(), "download" | "repack"))
            || (is_separator(words[i - 1]) && ((lower == "direct" && next == "play") || (lower == "no" && next == "install")))
            // `From 848 MB`
            || (lower == "from" && numbered && words.get(i + 2).is_some_and(|unit| matches!(bare(unit).as_str(), "mb" | "gb")))
            || (lower == "by" && i >= 2 && bare(words[i - 1]).contains("repack"))
    })
}

/// Whether `words`, from a `+` on, name something added to the game rather
/// than more of its name.
fn adds(words: &[&str]) -> bool {
    let bare = |w: &str| w.trim_matches(|c: char| !c.is_alphanumeric()).to_lowercase();
    let mut part: Vec<String> = Vec::new();
    for (i, word) in words.iter().enumerate() {
        let lower = bare(word);
        if i > 0 && (word.starts_with('+') || is_separator(word) || is_version_word(&lower)) {
            break;
        }
        if !lower.is_empty() {
            part.push(lower);
        }
        if word.ends_with([',', ':']) {
            break;
        }
    }
    // `+ 57 Tables`: a count of things.
    let counted = part.len() > 1 && part[0].bytes().all(|b| b.is_ascii_digit() || b == b',');
    // `+ Starter Bundle`; but `Bus + Tram Special Bundle` is one of both.
    let package = matches!(part.as_slice(), [.., kind, last] if matches!(last.as_str(), "bundle" | "edition") && !matches!(kind.as_str(), "special" | "deluxe" | "complete" | "ultimate"));
    part.is_empty() || counted || package || part.iter().any(|word| word.split('/').any(|word| ADDED.contains(&word)))
}

/// `V2`, a model of a thing in a name; versions are written with a small `v`.
fn is_model(word: &str) -> bool {
    let number = word.trim_matches(|c: char| !c.is_alphanumeric()).strip_prefix('V');
    number.is_some_and(|number| (1..=2).contains(&number.len()) && number.bytes().all(|b| b.is_ascii_digit()))
}

fn is_month(word: &str) -> bool {
    const MONTHS: &[&str] = &["jan", "feb", "mar", "apr", "may", "jun", "jul", "aug", "sep", "oct", "nov", "dec"];
    word.get(..3).is_some_and(|start| MONTHS.contains(&start))
}

/// `v1`, `v1.2.3`, `v.1.2`, `v.build`, `v.u22`, `b24867144`, `build3-x`, `build.2017`, `1.0.28324`
/// (three or more parts) or a number no game is called by (five or more
/// digits, but Warhammer's 40000).
fn is_version_word(word: &str) -> bool {
    let starts_with_digit = |text: &str| text.starts_with(|c: char| c.is_ascii_digit());
    let digits = |text: &str| text.bytes().all(|b| b.is_ascii_digit());
    if let Some(rest) = word.strip_prefix("vv").or_else(|| word.strip_prefix('v')) {
        return starts_with_digit(rest) || rest.strip_prefix('.').is_some_and(|r| r.contains(|c: char| c.is_ascii_digit()) || r.starts_with("build"));
    }
    if let Some(rest) = word.strip_prefix("build") {
        return starts_with_digit(rest.trim_start_matches('.'));
    }
    if word.strip_prefix('b').is_some_and(|number| number.len() >= 5 && digits(number)) || (word.len() >= 5 && digits(word) && word != "40000") {
        return true;
    }
    let parts: Vec<&str> = word.split('.').collect();
    parts.len() >= 3 && parts.iter().all(|p| !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit()))
}

/// Trailing (and leading) separators and dangling punctuation; the last dot
/// of initials (`F.E.A.R.`) is no such thing.
fn trim_separators(text: &str) -> String {
    // A pair of quotes belongs to the name: `HD Edition "Great Battles of Rome"`.
    let paired = text.matches('"').count().is_multiple_of(2);
    let text = text.trim_matches(|c: char| c.is_whitespace() || (c == '"' && !paired) || matches!(c, '-' | '–' | '—' | ':' | ',' | ';' | '/' | '|' | '+' | '~'));
    let undotted = text.trim_end_matches('.');
    let initials = undotted.len() + 1 == text.len() && undotted.rsplit(' ').next().is_some_and(|word| word.contains('.') && word.split('.').all(|part| part.chars().count() == 1 && part.chars().all(char::is_alphabetic)));
    if initials { text } else { undotted.trim() }.to_owned()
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

    /// Titles of other catalogs as they really come (Step 11.2).
    #[test]
    fn build_numbers_and_odd_versions_go_and_numbered_names_stay() {
        check("Gears.Of.War.E-Day.b25922417.REPACK-KaOs", "Gears Of War E-Day", Some("Build 25922417"));
        check("ATMOSFAR 1.0-12", "ATMOSFAR", Some("1.0-12"));
        check("VEIN 0.024h6", "VEIN", Some("0.024h6"));
        check("PEAK 1.8", "PEAK", Some("1.8"));
        check("FBC Firebreak 5255640", "FBC Firebreak", None);
        check("Tainted Grail The Fall of Avalon 1.25Версия модификации: 0.5.36", "Tainted Grail The Fall of Avalon", Some("1.25"));
        check("GRIME v.1.3.5 [GOG] (2021) Лицензия", "GRIME", Some("v1.3.5"));
        check("Kena: Bridge of Spirits (2021) PC | Лицензия", "Kena: Bridge of Spirits", None);
        check("Age of Wonders: Planetfall Premium Edition v.1.4.0.4с [GOG] (2019) Лицензия", "Age of Wonders: Planetfall", Some("v1.4.0.4"));
        check("The Alien Cube v.build 8187558 [Папка игры] (2021)", "The Alien Cube", Some("Build 8187558"));
        for name in ["Cyberpunk 2077", "Anno 1800", "FC 27", "Tyler: Model 005", "Conglomerate 451", "Warhammer 40000", "Game Builder Tycoon", "Kingdom Hearts HD 2.8 Final Chapter Prologue"] {
            check(name, name, None);
        }

        let terms = |title: &str| cover_queries(title).into_iter().map(|q| q.term).collect::<Vec<_>>();
        assert_eq!(terms("Meltdown Crew 192"), ["Meltdown Crew 192", "Meltdown Crew"]);
        assert_eq!(terms("Grand Theft Auto V Legacy"), ["Grand Theft Auto V Legacy", "Grand Theft Auto V"]);
        assert_eq!(terms("Attack on Titan 3 / A.O.T. 3"), ["Attack on Titan 3 / A.O.T. 3", "Attack on Titan 3", "A.O.T. 3"]);
        for name in ["Cyberpunk 2077", "FC 27", "Hitman 3", "Clownfield 2042"] {
            assert_eq!(terms(name), [name], "a numbered name is only searched as it is");
        }
        assert!(same_game("Grand Theft Auto V", "Grand Theft Auto V Enhanced") && same_game("Meltdown Crew", "Meltdown Crew"));
        assert!(!same_game("Meltdown Crew", "Meltdown Crew - Supporter Pack") && !same_game("Hades", "Hades II"));
    }

    /// Titles of the whole archive that lost a part of their name, or had a wrong version.
    #[test]
    fn a_name_keeps_its_words_and_its_own_numbers() {
        check("Sniper Elite V2 – v1.13 + 5 DLCs", "Sniper Elite V2", Some("v1.13"));
        check("Persona 3 Portable – v1.01", "Persona 3 Portable", Some("v1.01"));
        check("My Lovely Empress – v1.0.5", "My Lovely Empress", Some("v1.0.5"));
        check("Some Game v1.2 EMPRESS", "Some Game", Some("v1.2"));
        check("Demolish & Build 3", "Demolish & Build 3", None);
        check("ABRISS: Build to Destroy – v1.0.9b + Bonus OST", "ABRISS: Build to Destroy", Some("v1.0.9b"));
        check("Parking World: Build & Manage – v1.0.4", "Parking World: Build & Manage", Some("v1.0.4"));
        check("eFootball PES 2021 Season Update – v1.01.00 Data Pack 1.00", "eFootball PES 2021 Season Update", Some("v1.01.00"));
        check("ContractVille & All DLCs Bundle – v1.9.2 + 5 DLCs", "ContractVille", Some("v1.9.2"));
        check("Possessor(s) – v1.1.0-136288/v1.4.0-136805", "Possessor(s)", Some("v1.1.0"));
        check("Event[0]", "Event[0]", None);
        check("UNDER NIGHT IN-BIRTH Exe:Late[cl-r] + All DLCs & OST", "UNDER NIGHT IN-BIRTH Exe:Late[cl-r]", None);
        check("[REDACTED] – v1.0.0.6", "[REDACTED]", Some("v1.0.0.6"));
        check("Corpse Party (2021) – x86/x64", "Corpse Party", None);
        check("Legends of Eisenwald v 1.003", "Legends of Eisenwald", Some("v1.003"));
        check("Veins of DARKNESS – Fix 2.0", "Veins of DARKNESS", None);
    }

    #[test]
    fn a_plus_joins_two_games_or_adds_something_to_one() {
        check("Heretic + Hexen", "Heretic + Hexen", None);
        check("DOOM I + II (2024) – v2265", "DOOM I + II", Some("v2265"));
        check("Tony Hawk’s Pro Skater 1 + 2, v1.0.2 + Ryujinx Emu for PC", "Tony Hawk’s Pro Skater 1 + 2", Some("v1.0.2"));
        check("Kingdom Hearts HD 1.5 + 2.5 ReMIX", "Kingdom Hearts HD 1.5 + 2.5 ReMIX", None);
        check("Super Mario Galaxy + Super Mario Galaxy 2, v1.2.0 + 5 Switch Emulators", "Super Mario Galaxy + Super Mario Galaxy 2", Some("v1.2.0"));
        check("Mega Man Battle Network Legacy Collection: Vol. 1 + 2, Builds 12489466/21550575 + 3 DLCs/Bonuses", "Mega Man Battle Network Legacy Collection: Vol. 1 + 2", Some("Build 12489466"));
        for (raw, title) in [
            ("The Exit 8 + Windows 7 Fix", "The Exit 8"),
            ("Kingdom Hearts III + Re Mind DLC", "Kingdom Hearts III"),
            ("It Takes Two + Online Co-Op", "It Takes Two"),
            ("Mugen Souls Z +12 DLC", "Mugen Souls Z"),
            ("ECHO + HotFix/Update 2", "ECHO"),
            ("Pinball FX + 57 Tables", "Pinball FX"),
            ("Okami HD + CrackFix", "Okami HD"),
            ("ELDEN RING: Deluxe Edition + Shadow of the Erdtree Premium Bundle", "ELDEN RING"),
            ("Master of Orion: Collector’s Edition + Revenge of Antares + Bonus Content", "Master of Orion"),
            ("ReThink 3.5 + Windows 7 Fix", "ReThink 3.5"),
            ("shapez 2: Supporter Edition, 1.0.2-rc1 + 2 DLCs", "shapez 2: Supporter Edition"),
            ("City Transport Simulator: Bus + Tram Special Bundle, v1.2", "City Transport Simulator: Bus + Tram"),
            ("Car Mechanic Simulator 2021 + Starter Bundle (2 DLCs)", "Car Mechanic Simulator 2021"),
            ("DELTARUNE: Game + Soundtrack Bundle, v14 (Chapters 1-4)", "DELTARUNE"),
            ("Cuphead: Game & Soundtrack Bundle – v1.3.9 + DLC", "Cuphead"),
            ("Friday the 13th: The Game + 7 DLCs", "Friday the 13th: The Game"),
            ("The Legend of Zelda: Skyward Sword HD+ Yuzu/Ryujinx Emus for PC", "The Legend of Zelda: Skyward Sword HD"),
            ("Nerf Legends: Digital Deluxe Edition+ Alpha Pack DLC + Multiplayer", "Nerf Legends"),
            ("We Love Katamari REROLL+ Royal Reverie – Special Edition + DLC", "We Love Katamari REROLL+ Royal Reverie"),
            ("Hatsune Miku: Project DIVA Mega Mix+ - VIP Edition (v1.04)", "Hatsune Miku: Project DIVA Mega Mix+ - VIP Edition"),
            ("Disney Infinity: Gold Collection – 1.0 + 2.0 + 3.0", "Disney Infinity: Gold Collection – 1.0 + 2.0 + 3.0"),
            ("War Mongrels (v40797 + MULTi13) – Portable – By DODI", "War Mongrels"),
        ] {
            assert_eq!(clean(raw).title, title, "{raw}");
        }
        let terms: Vec<_> = cover_queries("Heretic + Hexen").into_iter().map(|q| q.term).collect();
        assert_eq!(terms, ["Heretic + Hexen", "Heretic"]);
    }

    #[test]
    fn versions_are_written_in_many_ways() {
        for (raw, title, version) in [
            ("Hometopia – Version 26773 (Final Update)", "Hometopia", Some("v26773")),
            ("Filmmaker Tycoon – Version #02 (Release/EA) + Bonus Soundtrack", "Filmmaker Tycoon", Some("v02")),
            ("CONVERGENCE: A League of Legends Story – Version a7e37f30e71", "CONVERGENCE: A League of Legends Story", Some("Build a7e37f30e71")),
            ("Dustwind: Resistance – Revision 12469 + 2 DLCs", "Dustwind: Resistance", Some("v12469")),
            ("DRIFT CE (ex. DRIFT21) – v.rev_23644 + 3 DLCs", "DRIFT CE", Some("v23644")),
            ("The Surge: Complete Edition – ver.42854 (SVN) + 5 DLCs", "The Surge", Some("v42854")),
            ("Gungrave G.O.R.E: Complete Bundle, Ver.67402 + 5 DLCs", "Gungrave G.O.R.E", Some("v67402")),
            ("Oxygen Not Included: Complete Bundle, vU59-736649-SCRPAN + 7 DLCs/Bonuses", "Oxygen Not Included", Some("vU59-736649")),
            ("Friday the 13th: The Game – vB11030 + 7 DLCs", "Friday the 13th: The Game", Some("vB11030")),
            ("Base One – vRC 0.989.75a/0.3.1.0 + Episode 4 DLC", "Base One", Some("vRC 0.989.75a")),
            ("The Mound: Omen of Cthulhu – Deluxe Edition, v.CL34308 + 4 DLCs", "The Mound: Omen of Cthulhu", Some("v.CL34308")),
            ("Mount & Blade II: Bannerlord (V.e1.6.0 – Main Branch)", "Mount & Blade II: Bannerlord", Some("V.e1.6.0")),
            ("The Witcher 3: Wild Hunt – Patch from v1.21 to v1.22", "The Witcher 3: Wild Hunt", Some("v1.22")),
            ("Pathologic 2 – v.Update 7 + DLC + Bonus", "Pathologic 2", None),
            ("Guilty Gear Xrd REV 2 + All DLC", "Guilty Gear Xrd REV 2", None),
            ("NieR Replicant ver.1.22474487139 – v1.0.3 + DLC", "NieR Replicant ver.1.22474487139", Some("v1.0.3")),
            ("Thief of Thieves: Season One – Volumes 1 & 2", "Thief of Thieves: Season One – Volumes 1 & 2", None),
            ("Mortal Shell – Build 08.12.21 Revision 1.014528 + DLC", "Mortal Shell", Some("Build 08.12.21")),
            ("Montague’s Mount (v1.4.0f91)", "Montague’s Mount", Some("v1.4.0f91")),
            ("Ruffy and the Riverside – v2025-06-25.0", "Ruffy and the Riverside", Some("v2025-06-25")),
            ("The Slaverian Trucker – v20/02/26", "The Slaverian Trucker", Some("v20/02/26")),
        ] {
            check(raw, title, version);
        }
    }

    #[test]
    fn stores_notes_and_anniversaries_are_no_part_of_a_name() {
        for (raw, title) in [
            ("Crash Bandicoot 4: It’s About Time – Steam Build 9629143", "Crash Bandicoot 4: It’s About Time"),
            ("The Witcher 3: Wild Hunt – Complete Edition – GOG/Steam v4.00 + All DLCs", "The Witcher 3: Wild Hunt"),
            ("Dragon’s Dogma 2 – Dev Build v1.0.0.1", "Dragon’s Dogma 2"),
            ("The Tarnishing of Juxtia – Hotfix / Build 9201926", "The Tarnishing of Juxtia"),
            ("El Paso, Elsewhere – Release v.10 + Bonus OST", "El Paso, Elsewhere"),
            ("SickBrick – Steam Version", "SickBrick"),
            ("Neo: The World Ends with You – Direct Play – No Install", "Neo: The World Ends with You"),
            ("Hollow Knight [v 1.4.2.4 + DLCs + Bonus] From 848 MB - [DODI Repack]", "Hollow Knight"),
            ("Crypt of the NecroDancer -Selective Download - [DODI Repack]", "Crypt of the NecroDancer"),
            ("Animal Crossing: New Horizons (Update 1.7.0a) – Yuzu PC Emulator – No Install", "Animal Crossing: New Horizons"),
            ("Half-Life 2: 20th Anniversary Edition – Build 16431800", "Half-Life 2"),
            ("SnowRunner: 4-Year Anniversary Edition, v44.0", "SnowRunner"),
            ("Metaphor: ReFantazio – Atlus 35th Digital Anniversary Edition, v1.0.13.0", "Metaphor: ReFantazio"),
            ("NEOGEO 25th Anniversary Bundle", "NEOGEO"),
            ("Rune Factory: Guardians of Azuma – Super Digital Deluxe Edition, v1.1.4", "Rune Factory: Guardians of Azuma"),
            ("Seven: Enhanced Collector’s Edition – v1.3.2", "Seven"),
            ("Monster Hunter Wilds: Premium Deluxe Edition – v1.041.03.00 + 191 DLCs/Bonuses", "Monster Hunter Wilds"),
            ("Ys X: Nordics - Ultimate Launch Edition (v1.0)", "Ys X: Nordics"),
            ("Le Mans Ultimate Deluxe Edition", "Le Mans Ultimate"),
            ("Montezuma’s Revenge: 40th Anniversary Deluxe Edition", "Montezuma’s Revenge"),
            ("Cooking Simulator: Complete Bundle! – v7.5.0", "Cooking Simulator"),
            ("Hollow Knight: Silksong & Soundtrack Bundle, v1.1.33339 + Bonus OST", "Hollow Knight: Silksong"),
            ("Ratchet & Clank: Rift Apart – v1.0", "Ratchet & Clank: Rift Apart"),
            ("Ascend to ZERO: Deluxe Edition, MS Store v1.3.0.0 + 3 DLCs/Bonuses", "Ascend to ZERO"),
            ("MechWarrior 5: Mercenaries (v1.1.278 + MULTi4) ) (From 10.8 GB)", "MechWarrior 5: Mercenaries"),
            ("Imperivm RTC - HD Edition \"Great Battles of Rome\" (MULTi3)", "Imperivm RTC - HD Edition \"Great Battles of Rome\""),
            ("Homestead Arcana – vRELEASE-92", "Homestead Arcana"),
            // Updates and patches with a name of their own.
            ("Edge of Eternity: Digital Deluxe Edition, New Beginning Update + DLC", "Edge of Eternity"),
            ("Expeditions: A MudRunner Game – Supreme Edition, Season 4 Update (Build 20554064)", "Expeditions: A MudRunner Game – Supreme Edition"),
            ("Forza Horizon 5 All In One Update", "Forza Horizon 5"),
            ("Some Game – Subtitle Update 3", "Some Game – Subtitle"),
            ("FlatOut: Ultimate Carnage – Collector’s Edition, HotFix #2 + Bonus Content", "FlatOut: Ultimate Carnage"),
            ("Invincible VS, Season 2 Patch + 22 DLCs", "Invincible VS"),
            ("Crysis Remastered – v Patch 3 (BuildID 8139684)", "Crysis Remastered"),
            ("SteamWorld Build", "SteamWorld Build"),
            ("SteamWorld Build: Deluxe Edition – Build 13541592 + Mechanized DLC", "SteamWorld Build"),
            ("Age of Wonders 4: 2026 Collector’s Bundle – v1.017.001.126767", "Age of Wonders 4"),
            ("FIFA 2023 Ultimate Edition", "FIFA 2023"),
            ("The Witcher: Enhanced Edition – Director’s Cut – v1.5 GOG", "The Witcher"),
            ("Virtua Fighter 5 R.E.V.O. - 30th Anniversary Edition", "Virtua Fighter 5 R.E.V.O."),
        ] {
            assert_eq!(clean(raw).title, title, "{raw}");
        }
    }

    #[test]
    fn builds_are_written_in_many_ways() {
        for (raw, version) in [
            ("Vaporum: Lockdown – Build #80 (Patch #5)", "Build 80"),
            ("Doki Doki Literature Club Plus! – Builds 6953746/6961652", "Build 6953746"),
            ("Embr – Build 125b + 2 DLCs", "Build 125b"),
            ("Thirsty Suitors – Build W6.27760 (131172)", "Build W6.27760"),
            ("Hordes of Hunger – Build MS19.5738", "Build MS19.5738"),
            ("Marvel’s Midnight Suns: Legendary Edition – Build CL-1335213 (Denuvoless)", "Build CL-1335213"),
            ("ISLANDERS: New Shores, Build #4ccdb730 + 2 DLCs/Bonuses", "Build 4ccdb730"),
            ("Survival: Fountain of Youth, Build_1835 + 3 DLCs", "Build 1835"),
            ("Islets – Build 8/3/2022", "Build 8/3/2022"),
            ("House Builder: Pack and Punch Bundle, Build 30-09-2026 + 10 DLCs", "Build 30-09-2026"),
            ("Welcome to ParadiZe – Build Feb 26 2024 + 6 DLCs", "Build Feb 26 2024"),
            ("iRacing Studios NASCAR 26 – Build September 10, 2026 + 2 DLCs", "Build September 10, 2026"),
            ("Fairy Fencer F: Advent Dark Force – Build.20170218 + All DLCs", "Build 20170218"),
        ] {
            let got = clean(raw);
            assert_eq!(got.version.as_deref(), Some(version), "{raw}");
            assert!(!got.title.contains("Build ") && !got.title.contains("Builds"), "{}", got.title);
        }
    }

    #[test]
    fn the_newer_of_the_two_versions_counts() {
        let word = |title: &str, torrent: &str| newer_hint(clean(title).version, clean(torrent).version);
        for (title, torrent, version) in [
            ("Blood West: Dead Man’s Edition, v4.4.1 + DLC", "Blood West: Gold Edition (v5.0.3 + 3 DLCs/Bonuses, MULTi7) [FitGirl Repack]", "v5.0.3"),
            ("WW2 Rebuilder – v1.5 + Remagen Map DLC", "WW2 Rebuilder: All DLCs Bundle (Build 21440516 + 2 DLCs, MULTi10)", "Build 21440516"),
            ("The Last Cube", "The Last Cube (v1.0.1, MULTi10) [FitGirl Repack]", "v1.0.1"),
            ("World’s End Club, v20220722", "World's End Club (v2022072, MULTi14)", "v20220722"),
            ("Dying Light v1.6.0 + All DLCs", "dying light ultimate edition v1 6 0 all dlcs", "v1.6.0"),
            ("Apocalypse Party – Build 16145511 + DLC", "Apocalypse Party (Build 12857557 + DLC, MULTi15)", "Build 16145511"),
            ("Sakuna: Of Rice and Ruin – ver. Dec 8.2021/BuildID 7842265", "Sakuna: Of Rice and Ruin (BuildID 7673983, MULTi10)", "Build 7842265"),
            ("Return to Monkey Island – v1.3.2 (501661)", "Return to Monkey Island (1.3.2, MULTi10)", "v1.3.2"),
            ("Beautiful Desolation – v1.0.7.3", "Beautiful Desolation (v1.0.7.3c + Bonus Content)", "v1.0.7.3c"),
            ("Some Game – v1.0.1", "Some Game (v1.0.1.0, MULTi9)", "v1.0.1"),
            ("Humanity v2", "", "v2"),
        ] {
            assert_eq!(word(title, torrent).as_deref(), Some(version), "{title}");
        }
        assert_eq!(newer_hint(None, None), None);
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
