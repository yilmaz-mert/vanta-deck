//! What the page is told of the films and series, and what it says back.
//! Mirrored in `src/lib/tauri.ts`. Names of files are in it, paths never.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Kind {
    Film,
    Series,
}

impl Kind {
    /// As it is stored.
    pub fn tag(self) -> &'static str {
        match self {
            Self::Film => "film",
            Self::Series => "series",
        }
    }

    pub fn from_tag(tag: &str) -> Self {
        if tag == "film" { Self::Film } else { Self::Series }
    }
}

/// What "watch" opens.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Watchable {
    /// The player's name for the download, also when it is none any more.
    pub pack: String,
    pub file_id: String,
    pub season: Option<u32>,
    pub episode: Option<u32>,
    /// Counted from the very first episode.
    pub absolute: Option<u32>,
}

/// What only the user can say. Mirrored by `TitleAsk`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Ask {
    /// Another film of the list has the same name, and a year.
    SameFilm,
    /// A file says nothing of its episode.
    Episode,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TitleCard {
    pub id: String,
    pub kind: Kind,
    pub anime: bool,
    pub name: String,
    /// Its other names, for the search.
    pub names: Vec<String>,
    pub year: Option<u32>,
    pub cover_path: Option<String>,
    pub added_at: i64,
    pub seen_at: Option<i64>,
    /// Videos that are here or on their way, without the extras.
    pub videos: usize,
    /// Of what "watch" opens; without it, of the best file.
    pub state: VersionState,
    /// Everything that is here.
    pub watched: bool,
    /// Of what "watch" opens, and what of it is left.
    pub seconds: Option<f64>,
    pub left: Option<f64>,
    /// It was begun.
    pub goes_on: bool,
    /// Nothing of it is in a download: the list can do without it.
    pub on_disk: bool,
    pub up_next: Option<Watchable>,
    pub ask: Option<Ask>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MediaList {
    /// The downloads were read: before that a film may be missing.
    pub ready: bool,
    pub titles: Vec<TitleCard>,
}

/// A folder the library reads: the film folder of the downloads, or one that was added.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MediaRoot {
    /// `None`: the film folder.
    pub id: Option<i64>,
    pub path: String,
    pub added_at: Option<i64>,
    /// Videos in it that are not called like a film and that nobody added; `None`: not read yet.
    pub unknown: Option<usize>,
    /// It is not there now: its drive is away, or it was deleted.
    pub missing: bool,
    /// Somebody said that what lies in it is anime.
    pub anime: bool,
    /// Folders in it that somebody said that of, as they are written from there.
    pub anime_below: Vec<String>,
}

/// One title that was found in a folder and is not in the list.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ScanGroup {
    pub id: usize,
    pub name: String,
    pub kind: Kind,
    pub year: Option<u32>,
    /// It is called like a film or a show.
    pub sure: bool,
    /// Somebody did not want it before.
    pub unwanted: bool,
    pub videos: usize,
    pub bytes: u64,
    /// Below the folder; empty: in the folder itself.
    pub folder: String,
}

/// What is in a folder. Nothing of it is written down until it is added.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MediaScan {
    pub token: String,
    pub groups: Vec<ScanGroup>,
    /// Videos that are in the list already.
    pub known: usize,
    /// Copies of film discs, which are left alone.
    pub discs: usize,
    /// There is more in it than was looked at.
    pub cut: bool,
    /// The library reads this folder already.
    pub reads: bool,
    /// Somebody said that what lies in it is anime.
    pub anime: bool,
}

/// How far the look through a folder is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct ScanSeen {
    pub files: usize,
    pub videos: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct ScanAdded {
    pub titles: usize,
    pub files: usize,
}

/// So far only a file's name says it. Mirrored by `TrackLanguage`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct TrackLanguage {
    pub code: String,
    pub from: LanguageFrom,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum LanguageFrom {
    Name,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum VersionState {
    Ready,
    Arriving,
    Checking,
    /// Its download is not loaded.
    Waiting,
    Gone,
    /// Its drive is not connected.
    Away,
}

/// One file of a film or an episode.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Version {
    pub file_id: String,
    pub pack: String,
    pub file_name: String,
    pub bytes: u64,
    pub state: VersionState,
    pub resolution: Option<&'static str>,
    pub hdr: Option<&'static str>,
    /// Empty: nobody said.
    pub audio: Vec<TrackLanguage>,
    pub subtitles: Vec<TrackLanguage>,
    /// Where one would go on.
    pub position: Option<f64>,
    pub duration: Option<f64>,
    pub watched: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TitleEpisode {
    pub season: Option<u32>,
    pub number: Option<u32>,
    /// The last one of a file that holds several.
    pub number_to: Option<u32>,
    pub absolute: Option<u32>,
    pub name: Option<String>,
    pub summary: Option<String>,
    pub air_day: Option<String>,
    pub air_at: Option<i64>,
    pub runtime: Option<u32>,
    pub versions: Vec<Version>,
}

/// `number: None`: episodes counted from the very first one.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Season {
    pub number: Option<u32>,
    pub episodes: Vec<TitleEpisode>,
}

/// Why "watch" opens this file and not another.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Why {
    Begun,
    Size,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct SameAs {
    pub id: String,
    pub name: String,
    pub year: Option<u32>,
}

/// A title's own page. What a guide would tell stays empty until there is one.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TitlePage {
    pub card: TitleCard,
    pub source: Option<String>,
    pub original_name: Option<String>,
    pub country: Option<String>,
    pub summary: Option<String>,
    pub status: Option<String>,
    pub seasons: Vec<Season>,
    /// Episodes nobody could place.
    pub unplaced: Vec<Version>,
    pub extras: Vec<Version>,
    /// Of a film.
    pub versions: Vec<Version>,
    pub candidates: Vec<String>,
    pub same_as: Option<SameAs>,
    pub why: Option<Why>,
}

/// What the user says a title is.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct TitleFacts {
    pub name: String,
    pub year: Option<u32>,
    pub kind: Kind,
    /// `None`: nobody touched that; the folder its files lie in says it.
    pub anime: Option<bool>,
}

/// Where a file belongs.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct FilePlace {
    pub to: PlaceTo,
    pub season: Option<u32>,
    pub episode: Option<u32>,
    pub extra: bool,
    /// Everything that comes with this name goes there too.
    pub alike: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase", deny_unknown_fields)]
pub enum PlaceTo {
    Title { id: String },
    New { name: String, year: Option<u32>, title: Kind },
}
