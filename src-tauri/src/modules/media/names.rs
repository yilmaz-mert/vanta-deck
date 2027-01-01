//! What the name of a film's file says: whose it is, which episode, in which
//! quality. Pure, and only ever a guess: what somebody corrected comes first
//! (`library`).
//!
//! # Interface
//! - [`id_of`]: the name of a file for good; places and corrections hang on it.
//!   Neither it nor [`hashed`] may ever yield something else.
//! - [`title_of`]: what the player's window and a download's list call a file.
//! - [`read`]: the same name taken apart, for the library.

use sha2::{Digest, Sha256};

use crate::core::title::plain_key;

/// The name of a file for good: the same after a move, a restart and another
/// download of the same torrent. Says nothing about the film.
pub fn id_of(info_hash: &str, listed: &str) -> String {
    hashed(info_hash, listed)
}

pub fn hashed(kind: &str, name: &str) -> String {
    let mut hasher = Sha256::new();
    for part in [kind.as_bytes(), b"\0", name.to_lowercase().as_bytes()] {
        hasher.update(part);
    }
    hasher.finalize().iter().map(|byte| format!("{byte:02x}")).collect()
}

pub fn name_of(listed: &str) -> &str {
    listed.rsplit('/').next().unwrap_or(listed)
}

pub fn stem(listed: &str) -> &str {
    let name = name_of(listed);
    name.rsplit_once('.').map_or(name, |(stem, _)| if stem.is_empty() { name } else { stem })
}

pub fn folders(listed: &str) -> impl Iterator<Item = &str> {
    listed.rsplit_once('/').map(|(folders, _)| folders).into_iter().flat_map(|folders| folders.split('/'))
}

/// `ASIDE` of `file-roles.ts`: made about the film. Samples never get here.
const ASIDE: &[&str] = &["extra", "extras", "featurette", "featurettes", "bonus", "trailer", "trailers", "behind the scenes"];

/// Folders of a show whose episodes are no part of a season.
const SPECIALS: &[&str] = &["special", "specials", "ova", "ovas", "oad", "özel bölümler", "ozel bolumler"];

fn is_special_folder(folder: &str) -> bool {
    SPECIALS.contains(&plain(folder).trim().to_lowercase().as_str())
}

/// Folders beside a film that hold its subtitles.
const SUBTITLES: &[&str] = &["sub", "subs", "subtitle", "subtitles", "vobsub", "vobsubs", "altyazı", "altyazi", "altyazılar", "altyazilar"];

/// The folder a film or a show has for itself, from the one `dir` (parts with
/// `/`) its file is in: up from a season, the subtitles and what was made about it.
pub fn home_of(dir: &str) -> &str {
    let mut end = 0;
    for part in dir.split('/') {
        if is_aside_folder(part) || SUBTITLES.contains(&part.to_lowercase().as_str()) {
            break;
        }
        end += part.len() + usize::from(end > 0);
    }
    let mut home = dir.get(..end).unwrap_or(dir);
    while !home.is_empty() {
        let (before, last) = home.rsplit_once('/').unwrap_or(("", home));
        if season_folder(last).is_none() {
            break;
        }
        home = before;
    }
    home
}

/// Which season a folder is that says nothing else; `None`: it has a name of its own.
pub fn season_folder(name: &str) -> Option<String> {
    if is_special_folder(name) {
        return Some("S00".into());
    }
    let name = plain(name);
    let words: Vec<&str> = name.split(' ').collect();
    matches!(season_at(&words), Some((0, Some(_)))).then_some(name.clone())
}

/// It is called after the show `key` (`The Show - Special`).
pub fn is_called_after(title: &str, key: &str) -> bool {
    let title = plain(title);
    let words: Vec<&str> = title.split(' ').collect();
    (1..=words.len()).any(|end| words.get(..end).is_some_and(|words| plain_key(&words.join(" ")) == key))
}

/// Made about the film, by the folder it is in.
pub fn is_aside(listed: &str) -> bool {
    folders(listed).any(is_aside_folder)
}

fn is_aside_folder(folder: &str) -> bool {
    ASIDE.contains(&folder.to_lowercase().as_str())
}

// ── What the player calls it ──────────────────────────────────────────────

/// Words that say how a file was made; the title ends before them.
const MAKING: &[&str] = &[
    "2160p", "1440p", "1080p", "1080i", "720p", "576p", "480p", "4k", "uhd", "bluray", "blu-ray", "bdrip", "brrip", "bdremux", "remux", "web", "web-dl", "webdl", "webrip", "hdtv", "dvdrip", "dvd", "x264",
    "x265", "h264", "h265", "hevc", "avc", "av1", "hdr", "hdr10", "sdr", "proper", "repack", "multi", "dual", "extended", "unrated",
];

/// What the player's window and the list call a file: `Show.Name.S01E02.1080p.mkv`
/// is `Show Name S01E02`, `Film.2019.2160p.mkv` is `Film (2019)`.
pub fn title_of(download: &str, listed: &str) -> String {
    let plain = plain(stem(listed));
    if let Some((show, episode)) = show_and_episode(download, &plain) {
        return show.map_or(episode.clone(), |show| format!("{show} {episode}"));
    }
    let words: Vec<&str> = plain.split(' ').filter(|word| !word.is_empty()).collect();
    film(&words).unwrap_or_else(|| if plain.is_empty() { stem(listed).to_owned() } else { plain.clone() })
}

/// `None`: there is no `S01E02` in its name.
pub fn show_and_episode(download: &str, plain: &str) -> Option<(Option<String>, String)> {
    let words: Vec<&str> = plain.split(' ').filter(|word| !word.is_empty()).collect();
    let at = words.iter().position(|word| is_episode(word))?;
    // `S01E02.mkv` alone: the show is what the download is called.
    let show = if at == 0 { show_of(download) } else { Some(words.get(..at)?.join(" ")) };
    Some((show, (*words.get(at)?).to_owned()))
}

/// The name of a pack up to its season.
fn show_of(download: &str) -> Option<String> {
    let plain = plain(download);
    let words: Vec<&str> = plain.split(' ').collect();
    let end = words.iter().position(|word| is_season(word) || is_episode(word) || is_making(word) || year(word).is_some()).unwrap_or(words.len());
    words.get(..end).filter(|words| !words.is_empty()).map(|words| words.join(" "))
}

/// `None`: nothing in it says where the title ends.
fn film(words: &[&str]) -> Option<String> {
    let made = words.iter().skip(1).position(|word| is_making(word)).map(|at| at + 1);
    let told = words.get(..made.unwrap_or(words.len()))?;
    // The last one: `2001 A Space Odyssey 1968`.
    match told.iter().rposition(|word| year(word).is_some()).filter(|at| *at > 0) {
        Some(at) => Some(format!("{} ({})", told.get(..at)?.join(" "), year(told.get(at)?)?)),
        None => made.map(|_| told.join(" ")),
    }
}

/// Dots and underscores for spaces, and nothing in square brackets.
pub fn plain(name: &str) -> String {
    let mut depth = 0_u32;
    let outside: String = name
        .chars()
        .filter(|c| {
            match c {
                '[' => depth += 1,
                ']' if depth > 0 => {
                    depth -= 1;
                    return false;
                }
                _ => {}
            }
            depth == 0
        })
        .collect();
    let spaced = if outside.trim().contains(' ') { outside.replace('_', " ") } else { outside.replace(['.', '_'], " ") };
    let words: Vec<&str> = spaced.split_whitespace().collect();
    words.join(" ").trim_matches(|c: char| c == '-' || c == ' ').to_owned()
}

fn trimmed(word: &str) -> String {
    word.trim_matches(|c: char| !c.is_alphanumeric()).to_lowercase()
}

fn is_making(word: &str) -> bool {
    let word = trimmed(word);
    // `x265-GROUP`
    let first = word.split('-').next().unwrap_or_default();
    MAKING.contains(&word.as_str()) || MAKING.contains(&first)
}

fn year(word: &str) -> Option<u32> {
    let word = trimmed(word);
    word.parse().ok().filter(|year| word.len() == 4 && (1900..=2035).contains(year))
}

/// The file is a number and nothing else: an episode only if what is around it says so.
pub fn bare_number(listed: &str) -> Option<u32> {
    counted(&plain(stem(listed)))
}

pub fn digits(text: &str) -> usize {
    text.bytes().take_while(u8::is_ascii_digit).count()
}

/// `S01`, `S01-S03`.
fn is_season(word: &str) -> bool {
    let word = trimmed(word);
    word.strip_prefix('s').is_some_and(|rest| (1..=2).contains(&digits(rest)) && rest.get(digits(rest)..).is_none_or(|rest| rest.is_empty() || rest.starts_with('-'))) || matches!(word.as_str(), "season" | "sezon")
}

/// `S01E02`, `S01E02E03`, `1x02`, `E02`, `EP02`.
fn is_episode(word: &str) -> bool {
    let word = trimmed(word);
    let numbered = |rest: &str, most: usize| (1..=most).contains(&digits(rest)) && !rest.get(digits(rest)..).unwrap_or_default().starts_with(char::is_alphabetic);
    if let Some(rest) = word.strip_prefix('s') {
        let season = digits(rest);
        if (1..=2).contains(&season) && rest.get(season..).and_then(|rest| rest.strip_prefix('e')).is_some_and(|rest| (1..=3).contains(&digits(rest))) {
            return true;
        }
    }
    if let Some((season, episode)) = word.split_once('x') {
        return (1..=2).contains(&season.len()) && digits(season) == season.len() && (2..=3).contains(&episode.len()) && digits(episode) == episode.len();
    }
    ["ep", "e"].iter().any(|mark| word.strip_prefix(mark).is_some_and(|rest| numbered(rest, 3)))
}

// ── Taken apart ───────────────────────────────────────────────────────────

/// What a file is called. Nothing in it is checked against anything.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Named {
    /// Of the film or the show; the file's own name when nothing says more.
    pub title: String,
    pub year: Option<u32>,
    /// `None` with an episode: it is counted from the very first one.
    pub season: Option<u32>,
    pub episode: Option<u32>,
    /// The last one in the file, if it holds several.
    pub episode_to: Option<u32>,
    pub resolution: Option<&'static str>,
    pub hdr: Option<&'static str>,
    /// Of the sound, as far as somebody wrote it down.
    pub languages: Vec<&'static str>,
    /// It is called like a film or an episode: it says which one, its year, or
    /// how it was made. `Holiday.mp4` is not.
    pub sure: bool,
}

/// Words of [`MAKING`] that a title can have too: `Charlotte's Web`, `Dual`.
const MAYBE_TITLE: &[&str] = &["web", "dual", "multi", "extended", "proper", "repack", "unrated", "dvd", "4k"];

const EPISODE_WORDS: &[&str] = &["episode", "ep", "bölüm", "bolum"];

/// Folders with a year behind them that are no film: `Movies 2024`. As [`plain_key`] gives them.
const SHELVES: &[&str] = &["movies", "movie", "films", "film", "filmler", "filmlerim", "videos", "video", "videolar", "videolarim", "series", "diziler", "downloads", "indirilenler"];

struct Mark {
    /// The word it begins with: what is before it is the show.
    at: usize,
    /// The first word after it.
    after: usize,
    season: Option<u32>,
    from: u32,
    to: u32,
}

/// `pack`: what the download is called. `alone`: there is no other video in it.
pub fn read(pack: &str, listed: &str, alone: bool) -> Named {
    let file = plain(stem(listed));
    let words: Vec<&str> = file.split(' ').filter(|word| !word.is_empty()).collect();
    let around = plain(pack);
    let around: Vec<&str> = around.split(' ').filter(|word| !word.is_empty()).collect();
    let folder_season = folders(listed).filter_map(|folder| if is_special_folder(folder) { Some(0) } else { season_in(&plain(folder)) }).last();
    let pack_season = season_at(&around).and_then(|(_, season)| season);

    let mut named = Named { resolution: resolution(listed).or_else(|| resolution(pack)), hdr: hdr(listed).or_else(|| hdr(pack)), ..Named::default() };
    let begun = if let Some(mark) = mark(&words, folder_season.or(pack_season).is_some(), alone) {
        (named.title, named.year) = show(words.get(..mark.at).unwrap_or_default());
        if named.title.is_empty() {
            (named.title, named.year) = show_around(listed, &around);
        }
        named.season = mark.season.or(folder_season).or(pack_season);
        named.episode = Some(mark.from);
        named.episode_to = Some(mark.to).filter(|to| *to > mark.from);
        named.sure = true;
        words.iter().skip(mark.after).position(|word| is_surely_making(word)).map(|at| at + mark.after)
    } else {
        let (title, year, begun) = film_in(&words);
        (named.title, named.year) = (title, year.or_else(|| bracketed_year(stem(listed))));
        // `abc.mkv` in `Some.Film.2019.1080p`, but not in `Movies 2024`. Of
        // several only those that are called like the folder.
        if named.year.is_none()
            && let (title, Some(year), _) = film_in(&around)
            && let key = plain_key(&title)
            && !title.is_empty()
            && (key == plain_key(&named.title) || (alone && !SHELVES.contains(&key.as_str())))
        {
            (named.title, named.year) = (title, Some(year));
        }
        named.sure = named.year.is_some() || begun.is_some();
        begun
    };
    if let Some(begun) = begun {
        named.languages = languages(words.get(begun..).unwrap_or_default());
    }
    if named.title.is_empty() {
        stem(listed).clone_into(&mut named.title);
    }
    named
}

fn mark(words: &[&str], season_known: bool, alone: bool) -> Option<Mark> {
    let number = |at: usize| words.get(at).and_then(|word| counted(word));
    for (at, word) in words.iter().enumerate() {
        if let Some((season, from, to)) = episode_in(word) {
            // `S01 E02`.
            let before = at.checked_sub(1).and_then(|before| Some((before, season_word(words.get(before)?)?)));
            return match (season, before) {
                (None, Some((before, season))) => Some(Mark { at: before, after: at + 1, season: Some(season), from, to }),
                _ => Some(Mark { at, after: at + 1, season, from, to }),
            };
        }
        // `Ad - 28`, `Bölüm 2`, `2. Bölüm`; `Star Wars Episode 4 … 1977` is a film.
        let said = |at: usize| words.get(at).is_some_and(|word| EPISODE_WORDS.contains(&trimmed(word).as_str()));
        let found = if (*word == "-" && at > 0) || said(at) {
            number(at + 1).map(|number| (at, at + 2, number))
        } else if said(at + 1) {
            number(at).map(|number| (at, at + 2, number))
        } else {
            None
        };
        if let Some((at, after, from)) = found
            && !words.iter().skip(after).any(|word| year(word).is_some())
        {
            let head = words.get(..at).unwrap_or_default();
            let season = season_at(head);
            return Some(Mark { at: season.map_or(at, |(at, _)| at), after, season: season.and_then(|(_, season)| season), from, to: from });
        }
    }
    // `Season 1/02 - Name.mkv`, also as the only one of it; `300.mkv` alone is a film.
    let first = number(0).filter(|_| words.first().is_some_and(|word| trimmed(word).len() <= 3))?;
    let only = words.len() == 1 && !alone;
    // `90.Day.Show.S05.Special.mkv` alone: that season is its own word, the number its title's.
    let season_known = season_known && !(alone && season_at(words).is_some());
    (only || season_known).then_some(Mark { at: 0, after: 1, season: None, from: first, to: first })
}

/// A number that counts episodes: no year, and no height of a picture.
fn counted(word: &str) -> Option<u32> {
    let word = trimmed(word);
    let length = digits(&word);
    let rest = word.get(length..)?;
    // `28v2`: made again.
    let again = rest.is_empty() || rest.strip_prefix('v').is_some_and(|rest| !rest.is_empty() && digits(rest) == rest.len());
    let number = word.get(..length)?.parse().ok()?;
    ((1..=4).contains(&length) && again && year(&word).is_none() && !matches!(number, 480 | 576 | 720 | 1080 | 1440 | 2160)).then_some(number)
}

/// `S01E02`, `S01E02E03`, `S01E01-E02`, `1x02`, `E02`: season, first, last.
fn episode_in(word: &str) -> Option<(Option<u32>, u32, u32)> {
    if !is_episode(word) {
        return None;
    }
    let word = trimmed(word);
    let take = |text: &str| -> Option<(u32, usize)> { Some((text.get(..digits(text))?.parse().ok()?, digits(text))) };
    let (season, rest) = if let Some(rest) = word.strip_prefix('s') {
        let (season, length) = take(rest)?;
        (Some(season), rest.get(length..)?.strip_prefix('e')?)
    } else if let Some((season, rest)) = word.split_once('x') {
        (season.parse().ok(), rest)
    } else {
        (None, word.strip_prefix("ep").or_else(|| word.strip_prefix('e'))?)
    };
    let (from, length) = take(rest)?;
    let (mut to, mut rest) = (from, rest.get(length..)?);
    // `-1080p` is no episode, and neither is the group `-4U`.
    while let Some((next, length)) = rest.trim_start_matches(['-', 'e']).get(..).filter(|next| next.len() < rest.len()).and_then(take) {
        let after = rest.trim_start_matches(['-', 'e']).get(length..)?;
        if next <= to || next - to > 30 || after.starts_with(char::is_alphabetic) && !after.starts_with('e') {
            break;
        }
        (to, rest) = (next, after);
    }
    Some((season, from, to))
}

/// `S01`.
fn season_word(word: &str) -> Option<u32> {
    let word = trimmed(word);
    let rest = word.strip_prefix('s')?;
    ((1..=2).contains(&rest.len()) && digits(rest) == rest.len()).then(|| rest.parse().ok())?
}

/// Where a season is named, and which one: `S01`, `Season 1`, `1. Sezon`; of
/// several (`S01-S03`) none.
fn season_at(words: &[&str]) -> Option<(usize, Option<u32>)> {
    let number = |at: Option<usize>| words.get(at?).and_then(|word| counted(word)).filter(|season| *season < 100);
    words.iter().enumerate().find_map(|(at, word)| {
        if !matches!(trimmed(word).as_str(), "season" | "seasons" | "sezon") {
            return is_season(word).then(|| (at, season_word(word)));
        }
        match (number(Some(at + 1)), number(at.checked_sub(1))) {
            (Some(after), _) => Some((at, Some(after))),
            (None, Some(before)) => Some((at - 1, Some(before))),
            (None, None) => Some((at, None)),
        }
    })
}

fn season_in(name: &str) -> Option<u32> {
    season_at(&name.split(' ').collect::<Vec<_>>())?.1
}

/// A show's name and the year behind it.
fn show(words: &[&str]) -> (String, Option<u32>) {
    let words = trim_ends(words);
    match words.split_last() {
        Some((last, before)) if !before.is_empty() && year(last).is_some() => (trim_ends(before).join(" "), year(last)),
        _ => (words.join(" "), None),
    }
}

/// From the folders the file is in, the nearest first, else from the download.
fn show_around(listed: &str, pack: &[&str]) -> (String, Option<u32>) {
    let inside: Vec<String> = folders(listed).filter(|folder| !is_aside_folder(folder) && !is_special_folder(folder)).map(plain).collect();
    let inside = inside.iter().rev().map(|folder| head(&folder.split(' ').filter(|word| !word.is_empty()).collect::<Vec<_>>()));
    inside.chain(std::iter::once_with(|| head(pack))).find(|(title, _)| !title.is_empty()).unwrap_or_default()
}

/// A pack's name up to its season, its making or its first episode.
fn head(words: &[&str]) -> (String, Option<u32>) {
    let end = [season_at(words).map(|(at, _)| at), words.iter().position(|word| is_episode(word)), words.iter().skip(1).position(|word| is_surely_making(word)).map(|at| at + 1)];
    let words = words.get(..end.into_iter().flatten().min().unwrap_or(words.len())).unwrap_or_default();
    match words.iter().rposition(|word| year(word).is_some()).filter(|at| *at > 0) {
        Some(at) => (trim_ends(words.get(..at).unwrap_or_default()).join(" "), words.get(at).and_then(|word| year(word))),
        None => (trim_ends(words).join(" "), None),
    }
}

/// Title, year, and the first word that is no part of either.
fn film_in(words: &[&str]) -> (String, Option<u32>, Option<usize>) {
    let made = words.iter().skip(1).position(|word| is_surely_making(word)).map(|at| at + 1);
    let told = words.get(..made.unwrap_or(words.len())).unwrap_or_default();
    // The last one: `2001 A Space Odyssey 1968`.
    if let Some(at) = told.iter().rposition(|word| year(word).is_some()).filter(|at| *at > 0) {
        return (trim_ends(told.get(..at).unwrap_or_default()).join(" "), told.get(at).and_then(|word| year(word)), Some(at + 1));
    }
    let mut told = told;
    while let Some((last, before)) = told.split_last().filter(|(last, before)| made.is_some() && !before.is_empty() && is_making(last)) {
        let _ = last;
        told = before;
    }
    (trim_ends(told).join(" "), None, made.map(|_| told.len()))
}

/// Without the dashes and open brackets a cut leaves behind.
fn trim_ends<'a, 'b>(words: &'a [&'b str]) -> &'a [&'b str] {
    let mut words = words;
    while let Some((last, before)) = words.split_last().filter(|(last, _)| !last.contains(char::is_alphanumeric)) {
        let _ = last;
        words = before;
    }
    words
}

fn is_surely_making(word: &str) -> bool {
    is_making(word) && !MAYBE_TITLE.contains(&trimmed(word).as_str())
}

/// `Some Film [2019]`.
fn bracketed_year(name: &str) -> Option<u32> {
    name.split('[').skip(1).filter_map(|rest| rest.split(']').next()).find_map(year)
}

fn tokens(name: &str) -> Vec<String> {
    name.to_lowercase().split(|c: char| !c.is_alphanumeric()).filter(|word| !word.is_empty()).map(str::to_owned).collect()
}

fn resolution(listed: &str) -> Option<&'static str> {
    let words = tokens(stem_or_all(listed));
    let has = |names: &[&str]| words.iter().any(|word| names.contains(&word.as_str()));
    let known: [(&'static str, &[&str]); 6] = [("2160p", &["2160p", "4k", "uhd"]), ("1440p", &["1440p"]), ("1080p", &["1080p", "1080i"]), ("720p", &["720p"]), ("576p", &["576p"]), ("480p", &["480p"])];
    // A number says more than `4K`: `4K.Remaster.1080p`.
    let said = known.iter().find(|(name, _)| has(&[name]));
    said.or_else(|| known.iter().find(|(_, names)| has(names))).map(|(name, _)| *name)
}

fn hdr(listed: &str) -> Option<&'static str> {
    let name = stem_or_all(listed).to_lowercase();
    let words = tokens(&name);
    let has = |word: &str| words.iter().any(|known| known == word);
    let after = |first: &str, second: &str| words.windows(2).any(|pair| matches!(pair, [a, b] if a == first && b == second));
    if has("dv") || has("dovi") || after("dolby", "vision") {
        Some("Dolby Vision")
    } else if name.contains("hdr10+") || has("hdr10plus") || has("hdr10p") {
        Some("HDR10+")
    } else if has("hdr10") {
        Some("HDR10")
    } else if has("hdr") {
        Some("HDR")
    } else {
        has("hlg").then_some("HLG")
    }
}

/// A download's name has no ending to take off, a file's has.
fn stem_or_all(listed: &str) -> &str {
    let name = name_of(listed);
    match name.rsplit_once('.') {
        Some((stem, ending)) if !stem.is_empty() && ending.len() <= 5 => stem,
        _ => name,
    }
}

/// `TR`, `Turkish`, `TR-EN`: short ones only in capitals.
fn languages(words: &[&str]) -> Vec<&'static str> {
    let of = |word: &str| {
        let short = word.len() <= 2;
        let known = word.to_lowercase();
        let (code, _) = LANGUAGES.iter().find(|(_, names)| names.contains(&known.as_str()))?;
        (!short || word.chars().all(char::is_uppercase)).then_some(*code)
    };
    let mut found = Vec::new();
    for word in words {
        let parts: Vec<&str> = word.split(['-', '+', '&', '/']).map(|part| part.trim_matches(|c: char| !c.is_alphanumeric())).filter(|part| !part.is_empty()).collect();
        // `x265-TR` ends with a group.
        let Some(codes) = parts.iter().map(|part| of(part)).collect::<Option<Vec<_>>>() else { continue };
        for code in codes {
            if !found.contains(&code) {
                found.push(code);
            }
        }
    }
    found
}

// ── Languages ─────────────────────────────────────────────────────────────

/// As people and tools write them; the same list as `file-roles.ts`, in the
/// player's own two letters.
pub const LANGUAGES: &[(&str, &[&str])] = &[
    ("en", &["en", "eng", "english"]),
    ("tr", &["tr", "tur", "turkish"]),
    ("ru", &["ru", "rus", "russian"]),
    ("de", &["de", "ger", "deu", "german"]),
    ("fr", &["fr", "fre", "fra", "french"]),
    ("it", &["it", "ita", "italian"]),
    ("pt", &["pt", "por", "br", "portuguese", "brazilian"]),
    ("es", &["es", "spa", "spanish"]),
    ("pl", &["pl", "pol", "polish"]),
    ("ja", &["ja", "jpn", "japanese"]),
    ("ko", &["ko", "kor", "korean"]),
    ("zh", &["zh", "chi", "zho", "chinese"]),
    ("cs", &["cs", "cze", "ces", "czech"]),
    ("uk", &["uk", "ukr", "ukrainian"]),
    ("hu", &["hu", "hun", "hungarian"]),
    ("ar", &["ar", "ara", "arabic"]),
    ("th", &["th", "tha", "thai"]),
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn titles_say_what_somebody_would_call_it() {
        for (listed, title) in [
            ("x/The.Show.S01E02.Name.of.It.2160p.WEB-DL.DV.HDR.H265-ABC.mkv", "The Show S01E02"),
            ("The Show - S01E02 - Name.mkv", "The Show - S01E02"),
            ("The.Show.1x02.mkv", "The Show 1x02"),
            ("S01E02.mkv", "Show Name S01E02"),
            ("Show.Name.S01E01-E02.mkv", "Show Name S01E01-E02"),
            ("Some.Film.2019.2160p.BluRay.x265-ABC.mkv", "Some Film (2019)"),
            ("Some Film (2019) [1080p].mkv", "Some Film (2019)"),
            ("2001.A.Space.Odyssey.1968.1080p.mkv", "2001 A Space Odyssey (1968)"),
            ("1917.2019.mkv", "1917 (2019)"),
            ("Some.Film.1080p.mkv", "Some Film"),
            ("[Group] Some Show - 02 [1080p].mkv", "Some Show - 02"),
            ("Mr. Somebody.mkv", "Mr. Somebody"),
            ("[1080p].mkv", "[1080p]"),
            ("Bölüm 2.mkv", "Bölüm 2"),
            ("Sintel.mkv", "Sintel"),
        ] {
            assert_eq!(title_of("Show.Name.S01.1080p.WEB-DL", listed), title, "{listed}");
        }
    }

    #[test]
    fn a_film_has_a_folder_of_its_own() {
        for (dir, home) in [
            ("", ""),
            ("Films/Some Film (2019)", "Films/Some Film (2019)"),
            ("Show/Season 1", "Show"),
            ("Show/2. Sezon", "Show"),
            ("Show/S01 1080p", "Show"),
            ("Show/Season 1/Özel Bölümler", "Show"),
            ("Show/Subs/Show.S01E01", "Show"),
            ("Show/Season 1/Altyazı", "Show"),
            ("Film/Extras/Talks", "Film"),
            ("Show S01", "Show S01"),
            ("Season 1", ""),
            ("Season of the Fox (2011)", "Season of the Fox (2011)"),
        ] {
            assert_eq!(home_of(dir), home, "{dir}");
        }
    }

    #[test]
    fn a_home_video_is_not_called_like_a_film() {
        for (listed, sure) in [("Some.Film.2019.mkv", true), ("Some.Film.1080p.mkv", true), ("Show S01E02.mkv", true), ("Holiday.mp4", false), ("VID_20190412_101112.mp4", false), ("01 - Giriş.mp4", false)] {
            assert_eq!(read("Videos", listed, false).sure, sure, "{listed}");
        }
    }

    /// Places of films hang on these for good: they were taken before this file was made.
    #[test]
    fn a_files_name_for_good_never_changes() {
        assert_eq!(id_of("ab", "S01/E01.mkv"), "104a224e38fbec861855484176054555e6e5c050c5d3bbaad0e2966afc96b0c3");
        assert_eq!(hashed("series", "the show"), "f5dea0adf661a51c03b59548512714449ec52f696036f81da19328f32f331e27");
    }

    fn told(pack: &str, listed: &str, alone: bool) -> String {
        let Named { title, year, season, episode, episode_to, .. } = read(pack, listed, alone);
        let number = |mark: &str, number: Option<u32>| number.map(|number| format!(" {mark}{number}")).unwrap_or_default();
        format!("{title}{}{}{}{}", number("y", year), number("s", season), number("e", episode), number("-", episode_to))
    }

    #[test]
    fn episodes_are_read_from_their_names_and_from_what_is_around_them() {
        let pack = "Show.Name.S01.1080p.WEB-DL";
        for (listed, expected) in [
            ("The.Show.S01E02.Name.of.It.2160p.WEB-DL.DV.HDR.H265-ABC.mkv", "The Show s1 e2"),
            ("The.Show.S01E02.mkv/The.Show.S01E02.mkv", "The Show s1 e2"),
            ("The Show - S01E02 - Name.mkv", "The Show s1 e2"),
            ("The Show S01 E02.mkv", "The Show s1 e2"),
            ("Show.2019.S01E02.mkv", "Show y2019 s1 e2"),
            ("Show (2019) - S01E02.mkv", "Show y2019 s1 e2"),
            ("The.Show.1x02.mkv", "The Show s1 e2"),
            ("S02E03.mkv", "Show Name s2 e3"),
            ("Season 2/E03.mkv", "Show Name s2 e3"),
            ("Season 2/03 - Name of It.mkv", "Show Name s2 e3"),
            ("Another Show/Season 2/03.mkv", "Another Show s2 e3"),
            ("Another Show (2011)/2. Sezon/3. Bölüm.mkv", "Another Show y2011 s2 e3"),
            ("Show.Name.S01E01-E02.mkv", "Show Name s1 e1 -2"),
            ("Show.Name.S01E01E02E03.mkv", "Show Name s1 e1 -3"),
            ("Show.Name.S01E05-1080p.mkv", "Show Name s1 e5"),
            ("Show.Name.S00E01.mkv", "Show Name s0 e1"),
            ("Bölüm 2.mkv", "Show Name s1 e2"),
            ("Show S2 - 05 [1080p].mkv", "Show s2 e5"),
        ] {
            assert_eq!(told(pack, listed, false), expected, "{listed}");
        }
        for (pack, listed, expected) in [
            ("[Grp] Ad", "[Grp] Ad - 28v2 [1080p].mkv", "Ad e28"),
            ("Show Name 1. Sezon 1080p", "03.mkv", "Show Name s1 e3"),
            ("Show Name (2020) S01-S03 1080p", "S02/Show.Name.S02E01.mkv", "Show Name s2 e1"),
            ("Show Name (2020) S01-S03 1080p", "E01.mkv", "Show Name y2020 e1"),
            ("Show Name S01 1080p", "Specials/Show Name - 01.mkv", "Show Name s0 e1"),
            ("Show Name S01 1080p", "Season 1/Özel Bölümler/02 - Name of It.mkv", "Show Name s0 e2"),
            ("Show Name S01 1080p", "OVA/01.mkv", "Show Name s0 e1"),
            ("Show Name S01 1080p", "Specials/Show.Name.S01E05.mkv", "Show Name s1 e5"),
        ] {
            assert_eq!(told(pack, listed, false), expected, "{listed}");
        }
    }

    #[test]
    fn films_keep_the_numbers_of_their_titles() {
        for (listed, expected) in [
            ("Some.Film.2019.2160p.BluRay.x265-ABC.mkv", "Some Film y2019"),
            ("Some Film (2019) [1080p].mkv", "Some Film y2019"),
            ("Some Film [2019] [1080p].mkv", "Some Film y2019"),
            ("2001.A.Space.Odyssey.1968.1080p.mkv", "2001 A Space Odyssey y1968"),
            ("1917.2019.mkv", "1917 y2019"),
            ("300.mkv", "300"),
            ("Charlotte's Web 2006.mkv", "Charlotte's Web y2006"),
            ("Charlottes.Web.1080p.mkv", "Charlottes"),
            ("Some.Film.EXTENDED.1080p.mkv", "Some Film"),
            ("Star Wars Episode 4 A New Hope 1977.mkv", "Star Wars Episode 4 A New Hope y1977"),
            ("Kill Bill - 2 (2004).mkv", "Kill Bill - 2 y2004"),
            ("Blade Runner 2049 (2017).mkv", "Blade Runner 2049 y2017"),
            ("Mr. Somebody.mkv", "Mr. Somebody"),
            ("Kıyı Feneri.mkv", "Kıyı Feneri"),
            ("[1080p].mkv", "[1080p]"),
        ] {
            assert_eq!(told("x", listed, true), expected, "{listed}");
        }
        assert_eq!(told("Some.Film.2019.1080p.BluRay", "abc.mkv", true), "Some Film y2019", "the file says nothing");
        assert_eq!(told("Movies 2024", "Some.Film.1080p.mkv", true), "Some Film", "the folder says nothing of it");
        assert_eq!(told("Some Film (2019)", "Some.Film.1080p.mkv", false), "Some Film y2019", "another copy lies beside it");
        for (name, expected) in [("90.Day.Show.S05.Tell.All.1080p.WEB", "90 Day Show S05 Tell All"), ("3.Seasons.in.Town.2009.1080p", "3 Seasons in Town y2009")] {
            assert_eq!(told(name, &format!("{name}.mkv"), true), expected, "its own number");
        }
        assert_eq!(told("Show Name S02", "01 - Pilot.mkv", true), "Show Name s2 e1");
        assert_eq!(told("Three.Films.1999-2003", "First.Film.1999.mkv", false), "First Film y1999");
    }

    #[test]
    fn quality_and_languages_are_only_what_the_name_says() {
        let of = |pack: &str, listed: &str| {
            let Named { resolution, hdr, languages, .. } = read(pack, listed, true);
            (resolution.unwrap_or("-"), hdr.unwrap_or("-"), languages.join(","))
        };
        let own = |resolution: &'static str, hdr: &'static str, languages: &str| (resolution, hdr, languages.to_owned());
        assert_eq!(of("x", "Film.2019.2160p.DV.HDR10+.TR.EN.x265-ABC.mkv"), own("2160p", "Dolby Vision", "tr,en"));
        assert_eq!(of("x", "Film.2019.4K.Remaster.1080p.TUR-ENG.mkv"), own("1080p", "-", "tr,en"));
        assert_eq!(of("Film.2019.2160p.HDR10.x265", "film.mkv"), own("2160p", "HDR10", ""));
        assert_eq!(of("x", "The.Show.S01E02.The.French.Affair.720p.WEB-DL.Turkish.mkv"), own("720p", "-", "tr"));
        assert_eq!(of("x", "It.2017.mkv"), own("-", "-", ""), "a title is no language");
    }
}
