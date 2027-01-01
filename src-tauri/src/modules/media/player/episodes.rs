//! The videos of one download as somebody watches them: in order, with a
//! title, their subtitles and which one comes next. Pure.

use std::cmp::Ordering;
use std::collections::HashMap;

use super::contract::SideSubtitle;
use super::repo::Place;
use crate::core::playable::{PlayFile, PlayFileState, PlayRole, Playable};
use crate::modules::media::names::{LANGUAGES, digits, folders, hashed, id_of, is_aside, plain, show_and_episode, stem, title_of};

/// So far into a film it is worth going on; before that it starts over.
pub const BEGUN: f64 = 30.0;
/// Of one film; a request is one line.
const MOST_SUBTITLES: usize = 100;
/// Subtitles that come before the film: so many bytes and files of them.
const SUBTITLES_FIRST: u64 = 8 * 1024 * 1024;
const MOST_FIRST: usize = 60;

#[derive(Clone)]
pub struct Video {
    pub id: String,
    /// The same for every episode of a show, in whichever download it came; else the download's.
    pub series: String,
    pub title: String,
    pub file: PlayFile,
    /// A trailer, an interview…: after the episodes, and never the next one.
    pub extra: bool,
    /// [`Playable::shares_folder`].
    shared: bool,
}

fn series_of(download: &Playable, listed: &str) -> String {
    let show = show_and_episode(&download.name, &plain(stem(listed))).and_then(|(show, _)| show).unwrap_or_default();
    // `The Show - S01E02` is of `The Show`.
    match show.trim_matches(|c: char| !c.is_alphanumeric()) {
        "" => download.info_hash.clone(),
        show => hashed("series", show),
    }
}

/// In the order they are watched in.
pub fn videos(download: &Playable) -> Vec<Video> {
    let mut found: Vec<Video> = download
        .files
        .iter()
        .filter(|file| file.role == PlayRole::Video)
        .map(|file| Video {
            id: id_of(&download.info_hash, &file.listed),
            series: series_of(download, &file.listed),
            title: title_of(&download.name, &file.listed),
            extra: is_aside(&file.listed),
            shared: download.shares_folder,
            file: file.clone(),
        })
        .collect();
    if found.iter().all(|video| video.extra) {
        found.iter_mut().for_each(|video| video.extra = false);
    }
    // Two versions of one episode are told apart by their names.
    let mut times: HashMap<String, usize> = HashMap::new();
    for video in &found {
        *times.entry(video.title.clone()).or_default() += 1;
    }
    for video in found.iter_mut().filter(|video| times.get(&video.title).is_some_and(|times| *times > 1)) {
        video.title = stem(&video.file.listed).to_owned();
    }
    found.sort_by(|a, b| a.extra.cmp(&b.extra).then_with(|| natural(&a.file.listed, &b.file.listed)));
    found
}

/// The one after `id`, whether it is there or not. None is skipped.
pub fn following<'a>(videos: &'a [Video], id: &str) -> Option<&'a Video> {
    let mut rest = videos.iter().skip_while(|video| video.id != id);
    let this = rest.next()?;
    rest.next().filter(|next| !this.extra && !next.extra)
}

/// Whether it can be opened. `begun`: its first part is there while the rest arrives.
fn is_there(video: &Video, begun: impl Fn(&Video) -> bool) -> bool {
    match video.file.state {
        PlayFileState::Ready => true,
        PlayFileState::Arriving => begun(video),
        PlayFileState::Checking | PlayFileState::Missing => false,
    }
}

/// The one after `id`, once it can be opened.
pub fn after<'a>(videos: &'a [Video], id: &str, begun: impl Fn(&Video) -> bool) -> Option<&'a Video> {
    following(videos, id).filter(|next| is_there(next, begun))
}

pub fn is_begun(place: &Place) -> bool {
    !place.finished && place.position >= BEGUN
}

/// What "watch" means for the whole download: the one that was watched last if
/// it is not over, else the next one that can be opened and was not watched.
pub fn up_next<'a>(videos: &'a [Video], places: &HashMap<String, Place>, begun: impl Fn(&Video) -> bool) -> Option<&'a Video> {
    let ready = |video: &&Video| is_there(video, &begun);
    let unwatched = |video: &&Video| ready(video) && !video.extra && !places.get(&video.id).is_some_and(|place| place.watched);
    let last = videos.iter().enumerate().filter_map(|(index, video)| Some((index, places.get(&video.id)?))).max_by_key(|(_, place)| place.at);
    if let Some((index, place)) = last {
        // One that was seen before and only looked into is not begun again.
        if !place.finished && (is_begun(place) || !place.watched) && let Some(video) = videos.get(index).filter(|video| ready(video)) {
            return Some(video);
        }
        if let Some(video) = videos.iter().skip(index + 1).find(unwatched) {
            return Some(video);
        }
    }
    videos.iter().find(unwatched).or_else(|| videos.iter().find(ready))
}

/// Whether the file `listed` is called after a video: `Film.tr.srt` is after
/// `Film.mkv`, and so is everything in a folder called `Film`. `own`: the
/// video's [`stem`] in lower case.
pub fn is_named_after(listed: &str, own: &str) -> bool {
    follows(&stem(listed).to_lowercase(), own) || folders(listed).any(|folder| folder.to_lowercase() == own)
}

/// Whether the stem `name` is `own` or begins with it, as words.
pub fn follows(name: &str, own: &str) -> bool {
    name.strip_prefix(own).is_some_and(|rest| !rest.starts_with(char::is_alphanumeric))
}

/// Whether a subtitle file belongs to `video`, by its name in the download.
fn belongs_to(video: &Video, all: &[Video]) -> impl Fn(&str) -> bool {
    let own = stem(&video.file.listed).to_lowercase();
    let alone = all.iter().filter(|other| !other.extra).count() == 1 && !video.extra && !video.shared;
    move |listed: &str| alone || is_named_after(listed, &own)
}

/// The subtitle files of `video` that are still on their way: few and small,
/// so they come before the film. By their names in the download.
pub fn subtitles_to_come(video: &Video, all: &[Video], files: &[PlayFile]) -> Vec<String> {
    let belongs = belongs_to(video, all);
    let mut found: Vec<&PlayFile> = files.iter().filter(|file| file.role == PlayRole::Subtitle && file.state == PlayFileState::Arriving && belongs(&file.listed)).collect();
    found.sort_by_key(|file| file.bytes);
    let mut room = SUBTITLES_FIRST;
    let small = found.into_iter().take_while(|file| {
        room = room.saturating_sub(file.bytes);
        room > 0
    });
    small.take(MOST_FIRST).map(|file| file.listed.clone()).collect()
}

/// The subtitle files that belong to `video`. `beside`: what lies in the
/// video's folder and is not part of the download.
pub fn subtitles(video: &Video, all: &[Video], files: &[PlayFile], beside: &[std::path::PathBuf]) -> Vec<SideSubtitle> {
    let belongs = belongs_to(video, all);
    let listed = files.iter().filter(|file| file.role == PlayRole::Subtitle && file.state == PlayFileState::Ready && belongs(&file.listed));
    let mut found: Vec<(String, std::path::PathBuf)> = listed.map(|file| (file.listed.clone(), file.path.clone())).collect();
    for path in beside {
        let name = path.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default();
        if belongs(&name) && !found.iter().any(|(_, known)| known == path) {
            found.push((name, path.clone()));
        }
    }
    found.sort_by(|(a, _), (b, _)| natural(a, b));
    // The pictures of an `.idx` are in the `.sub` beside it.
    let pictures: Vec<_> = found.iter().filter(|(name, _)| has_extension(name, "idx")).map(|(_, path)| path.with_extension("")).collect();
    found.retain(|(name, path)| !has_extension(name, "sub") || !pictures.contains(&path.with_extension("")));
    found.truncate(MOST_SUBTITLES);
    found
        .into_iter()
        .map(|(name, path)| SideSubtitle { language: subtitle_language(&name, &video.file.listed), title: Some(stem(&name).to_owned()), path })
        .collect()
}

fn has_extension(name: &str, extension: &str) -> bool {
    name.rsplit_once('.').is_some_and(|(_, given)| given.eq_ignore_ascii_case(extension))
}

/// `E2` before `E10`, whatever the case; a folder before a longer name.
fn natural(a: &str, b: &str) -> Ordering {
    keys(a).cmp(&keys(b))
}

#[derive(PartialEq, Eq, PartialOrd, Ord)]
enum Key {
    FolderEnd,
    /// How many digits, and which; without leading zeros.
    Number(usize, String),
    Letter(char),
}

fn keys(text: &str) -> Vec<Key> {
    let mut keys = Vec::new();
    let mut rest = text;
    while let Some(c) = rest.chars().next() {
        let digits = digits(rest);
        let (now, then) = rest.split_at(if digits > 0 { digits } else { c.len_utf8() });
        rest = then;
        if digits > 0 {
            let number = now.trim_start_matches('0');
            keys.push(Key::Number(number.len(), number.to_owned()));
        } else if c == '/' {
            keys.push(Key::FolderEnd);
        } else {
            keys.extend(c.to_lowercase().map(Key::Letter));
        }
    }
    keys
}

// ── Languages of subtitle files ───────────────────────────────────────────

/// What may stand after the language.
const MARKS: &[&str] = &["forced", "sdh", "cc", "hi", "full", "default"];

fn words(listed: &str) -> Vec<String> {
    stem(listed).to_lowercase().split(|c: char| !c.is_alphanumeric()).filter(|word| !word.is_empty()).map(str::to_owned).collect()
}

/// Only the foreign speech, as its name says: nobody who wants subtitles wants just those.
pub fn is_forced(name: &str, video: &str) -> bool {
    let forced = |name: &str| words(name).iter().any(|word| word == "forced");
    forced(name) && !forced(video)
}

/// `subtitleLanguage` of `file-roles.ts`: `Film.tr.srt`, `2_Turkish.srt`,
/// `Film.eng.forced.srt`. What it shares with the video is the title:
/// `It.srt` beside `It.mkv` is no Italian.
fn subtitle_language(listed: &str, video: &str) -> Option<String> {
    let (all, title) = (words(listed), words(video));
    let shared = all.iter().zip(&title).take_while(|(a, b)| a == b).count();
    let mut rest = all.get(shared..)?;
    while let [before @ .., last] = rest
        && !before.is_empty()
        && (MARKS.contains(&last.as_str()) || (last.len() <= 3 && last.bytes().all(|b| b.is_ascii_digit())))
    {
        rest = before;
    }
    let last = rest.last()?;
    LANGUAGES.iter().find(|(_, names)| names.contains(&last.as_str())).map(|(code, _)| (*code).to_owned())
}

#[cfg(test)]
mod tests {
    use std::path::{Path, PathBuf};

    use super::*;
    use crate::core::film_files::is_subtitle;

    fn file(listed: &str, state: PlayFileState) -> PlayFile {
        let role = if is_subtitle(listed) { PlayRole::Subtitle } else { PlayRole::Video };
        PlayFile { listed: listed.into(), path: Path::new(r"Q:\Films").join(listed.replace('/', "\\")), bytes: 9, role, state }
    }

    fn pack(files: &[(&str, PlayFileState)]) -> Playable {
        Playable { info_hash: "ab".into(), name: "Show.Name.S01.1080p.WEB-DL".into(), shares_folder: false, files: files.iter().map(|(listed, state)| file(listed, *state)).collect() }
    }

    use PlayFileState::{Arriving, Missing, Ready};

    #[test]
    fn episodes_are_in_order_and_extras_come_last() {
        let videos = videos(&pack(&[("S01/Show.Name.S01E10.mkv", Ready), ("Extras/Making of.mkv", Ready), ("S01/Show.Name.S01E2.mkv", Arriving), ("S01/show.name.s01e01.mkv", Ready), ("S01/a.srt", Ready)]));
        let titles: Vec<_> = videos.iter().map(|video| (video.title.as_str(), video.extra)).collect();
        assert_eq!(titles, [("show name s01e01", false), ("Show Name S01E2", false), ("Show Name S01E10", false), ("Making of", true)]);
        assert!(!self::videos(&pack(&[("Bonus/a.mkv", Ready)])).iter().any(|video| video.extra), "there is nothing else");
        assert_eq!(id_of("ab", "S01/E01.mkv"), id_of("ab", "s01/e01.MKV"), "Windows does not tell them apart either");
        assert_ne!(id_of("ab", "E01.mkv"), id_of("ac", "E01.mkv"));
        assert_eq!(id_of("ab", "E01.mkv").len(), 64);
    }

    #[test]
    fn two_versions_are_told_apart_by_their_names() {
        let twice = videos(&pack(&[("Film.2019.1080p.mkv", Ready), ("Film.2019.2160p.mkv", Ready)]));
        assert_eq!(twice.iter().map(|video| video.title.as_str()).collect::<Vec<_>>(), ["Film.2019.1080p", "Film.2019.2160p"]);
    }

    #[test]
    fn episodes_that_came_one_by_one_are_of_one_series() {
        let series = |info_hash: &str, name: &str, listed: &str| series_of(&Playable { info_hash: info_hash.into(), name: name.into(), shares_folder: false, files: Vec::new() }, listed);
        let one = series("ab", "The.Show.S01E01.1080p", "The.Show.S01E01.1080p.mkv");
        for (name, listed) in [("The.Show.S01E02.2160p", "the show - S01E02.mkv"), ("The Show S02", "S02/S02E01.mkv")] {
            assert_eq!(series("cd", name, listed), one, "{listed}");
        }
        assert_ne!(series("ab", "x", "Another.Show.S01E01.mkv"), one);
        assert_eq!(series("ab", "Film.2019", "Film.2019.mkv"), "ab", "a film is its own");
    }

    fn place(position: f64, finished: bool, watched: bool, at: i64) -> Place {
        Place { position, duration: Some(3000.0), finished, watched, at }
    }

    #[test]
    fn what_comes_next_is_where_somebody_stopped() {
        let list = |second: PlayFileState| videos(&pack(&[("E01.mkv", Ready), ("E02.mkv", second), ("E03.mkv", Ready)]));
        let next = |videos: &[Video], places: &[(usize, Place)]| {
            let places = places.iter().filter_map(|(index, place)| Some((videos.get(*index)?.id.clone(), place.clone()))).collect();
            up_next(videos, &places, |_| false).map(|video| video.file.listed.clone())
        };
        let all = list(Ready);
        assert_eq!(next(&all, &[]).as_deref(), Some("E01.mkv"));
        assert_eq!(next(&all, &[(0, place(900.0, false, false, 5))]).as_deref(), Some("E01.mkv"));
        assert_eq!(next(&all, &[(0, place(2990.0, true, true, 5))]).as_deref(), Some("E02.mkv"));
        assert_eq!(next(&all, &[(1, place(2990.0, true, true, 5))]).as_deref(), Some("E03.mkv"), "from where one is, not from the start");
        assert_eq!(next(&all, &[(2, place(2990.0, true, true, 5))]).as_deref(), Some("E01.mkv"), "the first ones are left");
        assert_eq!(next(&all, &[(0, place(1.0, true, true, 5)), (1, place(1.0, true, true, 6)), (2, place(1.0, true, true, 7))]).as_deref(), Some("E01.mkv"));
        assert_eq!(next(&all, &[(0, place(100.0, false, true, 9)), (1, place(2990.0, true, true, 5))]).as_deref(), Some("E01.mkv"), "seen before, and begun again");
        assert_eq!(next(&all, &[(0, place(4.0, false, true, 9))]).as_deref(), Some("E02.mkv"), "seen before, and only looked into");
        assert_eq!(next(&list(Arriving), &[(0, place(2990.0, true, true, 5))]).as_deref(), Some("E03.mkv"), "what is there");
        assert_eq!(next(&list(Missing), &[(1, place(900.0, false, false, 5))]).as_deref(), Some("E03.mkv"));
        assert_eq!(next(&videos(&pack(&[("E01.mkv", Arriving)])), &[]), None);
        assert!(is_begun(&place(31.0, false, false, 1)) && !is_begun(&place(29.0, false, false, 1)) && !is_begun(&place(900.0, true, true, 1)));
    }

    #[test]
    fn no_episode_is_skipped_by_itself() {
        let id = |listed: &str| id_of("ab", listed);
        let videos = videos(&pack(&[("E01.mkv", Ready), ("E02.mkv", Ready), ("E03.mkv", Arriving), ("E04.mkv", Ready), ("Extras/a.mkv", Ready)]));
        assert_eq!(after(&videos, &id("E01.mkv"), |_| false).map(|video| video.id.clone()), Some(id("E02.mkv")));
        assert!(after(&videos, &id("E02.mkv"), |_| false).is_none(), "it is still on its way");
        assert!(after(&videos, &id("E04.mkv"), |_| true).is_none() && after(&videos, "x", |_| true).is_none());
    }

    #[test]
    fn subtitles_find_their_episode() {
        let of = |listed: &str, files: &[&str], beside: &[&str]| {
            let all: Vec<_> = files.iter().map(|listed| (*listed, Ready)).collect();
            let pack = pack(&all);
            let videos = videos(&pack);
            let beside: Vec<PathBuf> = beside.iter().map(PathBuf::from).collect();
            let Some(video) = videos.iter().find(|video| video.file.listed == listed) else { return Vec::new() };
            let found = subtitles(video, &videos, &pack.files, &beside);
            found.into_iter().map(|side| (side.path.to_string_lossy().replace("Q:\\Films\\", ""), side.language.unwrap_or_default())).collect::<Vec<_>>()
        };
        let own = |pairs: &[(&str, &str)]| pairs.iter().map(|(path, language)| ((*path).to_owned(), (*language).to_owned())).collect::<Vec<_>>();
        let files = ["Show.E1.mkv", "Show.E10.mkv", "Show.E1.tr.srt", "Show.E1.eng.forced.srt", "Show.E10.srt", "Subs/Show.E1/2_Turkish.srt", "Subs/Show.E10/3_French.srt"];
        assert_eq!(of("Show.E1.mkv", &files, &[]), own(&[("Show.E1.eng.forced.srt", "en"), ("Show.E1.tr.srt", "tr"), (r"Subs\Show.E1\2_Turkish.srt", "tr")]));
        assert_eq!(of("Show.E10.mkv", &files, &[r"Q:\Films\Show.E10.de.ass", r"Q:\Films\Show.E1.de.ass"]), own(&[("Show.E10.de.ass", "de"), ("Show.E10.srt", ""), (r"Subs\Show.E10\3_French.srt", "fr")]));
        assert_eq!(of("It.mkv", &["It.mkv", "It.srt", "Subs/tr.srt"], &[r"Q:\Films\It.srt"]), own(&[("It.srt", ""), (r"Subs\tr.srt", "tr")]), "one film has them all, once");
        assert_eq!(of("a.mkv", &["a.mkv", "a.idx", "a.sub", "b.sub"], &[]), own(&[("a.idx", ""), ("b.sub", "")]));
        let waiting = pack(&[("a.mkv", Ready), ("a.srt", Arriving)]);
        let videos = videos(&waiting);
        assert!(videos.first().is_some_and(|video| subtitles(video, &videos, &waiting.files, &[]).is_empty()), "nothing is in it yet");
    }
}
