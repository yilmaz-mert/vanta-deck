//! The program's answer to `list` → entries of the catalog. Pure.
//! The form is described in `docs/watch-source.md`.
//!
//! An entry that does not fit is left out and the others stay. A part without
//! a usable magnet is only listed.

use std::collections::HashSet;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::model::{Kind, Offer};
use crate::core::clock::timestamp;
use crate::core::source_tool::answer::{Unreadable, head, items};
use crate::core::{magnet, net};

const MAX_ENTRIES: usize = 50_000;
const MAX_ID_BYTES: usize = 200;
const MAX_NAME_CHARS: usize = 300;
const MAX_SUMMARY_CHARS: usize = 4_000;
const MAX_GENRES: usize = 12;
const MAX_GENRE_CHARS: usize = 40;
const MAX_SEASONS: usize = 200;
/// Of one season.
const MAX_EPISODES: usize = 2_000;
const MAX_NUMBER: u32 = 99_999;
const MAX_MINUTES: u32 = 24 * 60;
const MAX_QUALITY_CHARS: usize = 16;
/// A season of one download is at most this large: 4 TB.
const MAX_BYTES: u64 = 1 << 42;

#[derive(Debug)]
pub struct List {
    pub cursor: String,
    pub entries: Vec<Entry>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Entry {
    pub id: String,
    pub kind: Kind,
    pub anime: bool,
    pub name: String,
    pub original_name: Option<String>,
    pub year: Option<u32>,
    pub genres: Vec<String>,
    pub seconds: Option<u32>,
    pub summary: Option<String>,
    pub cover_url: Option<String>,
    /// Unix seconds; now, when the program does not say it.
    pub added_at: Option<i64>,
    pub magnet: Option<String>,
    pub seasons: Vec<Season>,
}

/// As it is stored, too (`watch_entries.seasons`). What came later is
/// `default`: seasons stored before it are read as they are.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Season {
    pub number: u32,
    pub magnet: Option<String>,
    /// The episodes the season's one magnet holds, if the program said so.
    #[serde(default)]
    pub span: Option<Span>,
    pub episodes: Vec<Episode>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Span {
    pub first: u32,
    pub last: u32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Episode {
    pub number: u32,
    pub name: Option<String>,
    pub seconds: Option<u32>,
    pub magnet: Option<String>,
    /// Unix seconds: when its download came out.
    #[serde(default)]
    pub released_at: Option<i64>,
    /// `1080p`.
    #[serde(default)]
    pub quality: Option<String>,
    #[serde(default)]
    pub bytes: Option<u64>,
}

#[derive(Deserialize)]
struct Given {
    id: String,
    kind: Kind,
    #[serde(default)]
    anime: bool,
    name: String,
    original_name: Option<String>,
    year: Option<u32>,
    #[serde(default)]
    genres: Vec<String>,
    runtime_minutes: Option<u32>,
    summary: Option<String>,
    cover_url: Option<String>,
    added_at: Option<String>,
    magnet: Option<String>,
    #[serde(default)]
    seasons: Vec<GivenSeason>,
}

#[derive(Deserialize)]
struct GivenSeason {
    number: u32,
    magnet: Option<String>,
    magnet_span: Option<Span>,
    #[serde(default)]
    episodes: Vec<GivenEpisode>,
}

#[derive(Deserialize)]
struct GivenEpisode {
    number: u32,
    name: Option<String>,
    runtime_minutes: Option<u32>,
    magnet: Option<String>,
    released_at: Option<String>,
    quality: Option<String>,
    size: Option<u64>,
}

pub fn read(list: &[u8], now: i64) -> Result<List, Unreadable> {
    let head = head(list)?;
    if !head.complete {
        return Err(Unreadable::Unfinished);
    }
    let given: Vec<Value> = items(list)?;
    let (all, mut ids, mut entries) = (given.len(), HashSet::new(), Vec::new());
    for (at, value) in given.into_iter().take(MAX_ENTRIES).enumerate() {
        match serde_json::from_value::<Given>(value) {
            Ok(given) => entries.extend(entry(given, now).filter(|entry| ids.insert(entry.id.clone()))),
            // Serde quotes what it cannot read: for whoever writes the program, in a log of their own.
            Err(err) if cfg!(debug_assertions) => tracing::warn!(at, error = %err, "an entry of the watch catalog's program does not fit"),
            Err(_) => {}
        }
    }
    if entries.len() < all {
        tracing::warn!(all, kept = entries.len(), "the watch catalog's program lists entries that do not fit");
    }
    // A list without an entry is none: it would empty the catalog.
    if entries.is_empty() { Err(Unreadable::Broken) } else { Ok(List { cursor: head.cursor, entries }) }
}

/// On one line, cut; `None` when nothing is left.
fn line(text: &str, max: usize) -> Option<String> {
    let text: String = text.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(max).collect();
    (!text.is_empty()).then_some(text)
}

/// Its paragraphs stay.
fn paragraphs(text: &str) -> Option<String> {
    let text: String = text.replace("\r\n", "\n").trim().chars().take(MAX_SUMMARY_CHARS).collect();
    (!text.is_empty()).then_some(text)
}

fn seconds(minutes: Option<u32>) -> Option<u32> {
    minutes.filter(|minutes| (1..=MAX_MINUTES).contains(minutes)).map(|minutes| minutes * 60)
}

fn usable(link: Option<String>) -> Option<String> {
    link.and_then(|link| magnet::parse_listed(&link).ok())
}

fn entry(given: Given, now: i64) -> Option<Entry> {
    if given.id.is_empty() || given.id.len() > MAX_ID_BYTES || given.id.chars().any(char::is_control) {
        return None;
    }
    let name = line(&given.name, MAX_NAME_CHARS).filter(|name| name.chars().any(char::is_alphanumeric))?;
    let mut genres: Vec<String> = Vec::new();
    for genre in given.genres.iter().filter_map(|genre| line(genre, MAX_GENRE_CHARS)) {
        if genres.len() < MAX_GENRES && !genres.contains(&genre) {
            genres.push(genre);
        }
    }
    Some(Entry {
        original_name: given.original_name.as_deref().and_then(|original| line(original, MAX_NAME_CHARS)).filter(|original| *original != name),
        year: given.year.filter(|year| (1870..=2200).contains(year)),
        genres,
        seconds: seconds(given.runtime_minutes),
        summary: given.summary.as_deref().and_then(paragraphs),
        cover_url: given.cover_url.as_deref().and_then(|url| net::parse_https_url(url).ok()).map(|url| url.to_string()),
        // One of tomorrow would stay the newest for ever.
        added_at: given.added_at.as_deref().and_then(timestamp).map(|at| at.min(now)),
        magnet: usable(given.magnet),
        seasons: if given.kind == Kind::Film { Vec::new() } else { seasons(given.seasons, now) },
        id: given.id,
        kind: given.kind,
        anime: given.anime,
        name,
    })
}

/// In the order of their numbers, each number once.
fn seasons(given: Vec<GivenSeason>, now: i64) -> Vec<Season> {
    let mut seasons: Vec<Season> = given
        .into_iter()
        .filter(|season| season.number <= MAX_NUMBER)
        .take(MAX_SEASONS)
        .map(|season| {
            let mut episodes: Vec<Episode> = season
                .episodes
                .into_iter()
                .filter(|episode| episode.number <= MAX_NUMBER)
                .take(MAX_EPISODES)
                .map(|episode| Episode {
                    number: episode.number,
                    name: episode.name.as_deref().and_then(|name| line(name, MAX_NAME_CHARS)),
                    seconds: seconds(episode.runtime_minutes),
                    released_at: episode.released_at.as_deref().and_then(timestamp).map(|at| at.min(now)),
                    quality: episode.quality.as_deref().and_then(|quality| line(quality, MAX_QUALITY_CHARS)),
                    bytes: episode.size.filter(|bytes| (1..=MAX_BYTES).contains(bytes)),
                    magnet: usable(episode.magnet),
                })
                .collect();
            episodes.sort_by_key(|episode| episode.number);
            episodes.dedup_by_key(|episode| episode.number);
            let magnet = usable(season.magnet);
            // A span without its magnet says nothing; a backwards one is not believed.
            let span = season.magnet_span.filter(|span| magnet.is_some() && span.first <= span.last && span.last <= MAX_NUMBER);
            Season { number: season.number, magnet, span, episodes }
        })
        .collect();
    seasons.sort_by_key(|season| season.number);
    seasons.dedup_by_key(|season| season.number);
    seasons
}

/// Every part that can be downloaded by itself: season, episode, magnet.
fn parts(seasons: &[Season]) -> impl Iterator<Item = (u32, Option<u32>, &str)> {
    seasons.iter().flat_map(|season| {
        let whole = season.magnet.as_deref().map(|magnet| (season.number, None, magnet));
        whole.into_iter().chain(season.episodes.iter().filter_map(|episode| Some((season.number, Some(episode.number), episode.magnet.as_deref()?))))
    })
}

pub fn offer(magnet: Option<&str>, seasons: &[Season]) -> Offer {
    match (magnet, parts(seasons).take(2).count()) {
        (Some(_), _) | (None, 1) => Offer::One,
        (None, 0) => Offer::None,
        (None, _) => Offer::Parts,
    }
}

/// The magnet of what was asked for, and what it is called behind the name
/// (`S01`, `S01E02`). Without a season: the whole, or the only part there is.
pub fn wanted<'a>(magnet: Option<&'a str>, seasons: &'a [Season], season: Option<u32>, episode: Option<u32>) -> Option<(&'a str, String)> {
    let named = |(season, episode, magnet): (u32, Option<u32>, &'a str)| (magnet, episode.map_or_else(|| format!("S{season:02}"), |episode| format!("S{season:02}E{episode:02}")));
    match season {
        Some(season) => parts(seasons).find(|part| (part.0, part.1) == (season, episode)).map(named),
        None if magnet.is_some() => magnet.map(|magnet| (magnet, String::new())),
        None => {
            let mut parts = parts(seasons);
            parts.next().filter(|_| parts.next().is_none()).map(named)
        }
    }
}
