//! The list and the pages as somebody sees them: what the library keeps, how
//! the files are now, and where one stands in them. Pure.

use std::cmp::Reverse;
use std::collections::{BTreeMap, HashMap, HashSet};

use super::group::{Told, told};
use super::model::{Ask, Kind, LanguageFrom, MediaList, SameAs, Season, TitleCard, TitleEpisode, TitlePage, TrackLanguage, Version, VersionState, Watchable, Why};
use super::repo::{FileRow, Kept, Pack, Title};
use crate::core::playable::{PlayFile, PlayFileState, PlayRole, Playable};
use crate::core::title::plain_key;
use crate::modules::media::names::name_of;
use crate::modules::media::player::episodes::{self, is_begun};
use crate::modules::media::player::Place;

/// How the files are and where one stands in them.
pub struct Now<'a> {
    pub ready: bool,
    pub states: &'a HashMap<String, VersionState>,
    pub places: &'a HashMap<String, Place>,
}

/// One video of a title.
struct Entry<'a> {
    told: Told<'a>,
    state: VersionState,
    place: Option<&'a Place>,
    numbers: Option<Numbers>,
}

/// An episode: with its season, or counted from the very first one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Numbers {
    season: Option<u32>,
    episode: u32,
    to: Option<u32>,
}

impl Numbers {
    /// Seasons, then what is counted without one, then the specials.
    fn order(self) -> (u8, u32, u32) {
        match self.season {
            Some(0) => (2, 0, self.episode),
            Some(season) => (0, season, self.episode),
            None => (1, 0, self.episode),
        }
    }
}

impl<'a> Entry<'a> {
    fn new(told: Told<'a>, now: &Now<'a>) -> Self {
        let file = told.file;
        let state = if file.gone_at.is_some() {
            VersionState::Gone
        } else {
            // Before the first look: what was whole still is.
            now.states.get(&file.id).copied().unwrap_or(if file.whole { VersionState::Ready } else { VersionState::Waiting })
        };
        let numbers = if file.by_user {
            // Where its name says the same, it also says how many there are in it.
            let to = told.named.episode_to.filter(|_| (told.named.season, told.named.episode) == (file.season, file.episode));
            file.episode.map(|episode| Numbers { season: file.season, episode, to })
        } else {
            told.named.episode.map(|episode| Numbers { season: told.named.season, episode, to: told.named.episode_to })
        };
        Self { state, place: now.places.get(&file.id), numbers, told }
    }

    fn is_listed(&self) -> bool {
        self.state != VersionState::Gone
    }

    fn opens(&self) -> bool {
        matches!(self.state, VersionState::Ready | VersionState::Arriving)
    }

    fn begun(&self) -> Option<&'a Place> {
        self.place.filter(|place| is_begun(place))
    }

    fn watched(&self) -> bool {
        self.place.is_some_and(|place| place.watched)
    }

    /// As the player measured it, else as the file says.
    fn length(&self) -> Option<f64> {
        self.place.and_then(|place| place.duration).or_else(|| self.told.file.seconds.filter(|seconds| *seconds > 0).map(f64::from))
    }

    /// The better one first.
    fn order(&self) -> impl Ord + use<'a> {
        let state = match self.state {
            VersionState::Ready => 0,
            VersionState::Arriving => 1,
            VersionState::Checking | VersionState::Waiting => 2,
            VersionState::Away => 3,
            VersionState::Gone => 4,
        };
        (state, Reverse(self.height()), Reverse(self.told.file.bytes), self.told.file.listed.as_str())
    }

    fn height(&self) -> u32 {
        self.told.named.resolution.and_then(|resolution| resolution.trim_end_matches('p').parse().ok()).unwrap_or(0)
    }

    fn shown(&self, subtitles: Vec<TrackLanguage>) -> Version {
        let (file, named) = (self.told.file, &self.told.named);
        Version {
            file_id: file.id.clone(),
            pack: file.pack.clone(),
            file_name: name_of(&file.listed).to_owned(),
            bytes: file.bytes,
            state: self.state,
            resolution: named.resolution,
            hdr: named.hdr,
            audio: by_name(named.languages.iter().map(|code| (*code).to_owned())),
            subtitles,
            position: self.begun().map(|place| place.position),
            duration: self.length(),
            watched: self.watched(),
        }
    }
}

fn by_name(codes: impl Iterator<Item = String>) -> Vec<TrackLanguage> {
    let mut languages: Vec<TrackLanguage> = Vec::new();
    for code in codes {
        if !languages.iter().any(|known| known.code == code) {
            languages.push(TrackLanguage { code, from: LanguageFrom::Name });
        }
    }
    languages
}

/// The files of one film or episode, the better ones first.
struct Group<'e, 'a>(Vec<&'e Entry<'a>>);

impl<'e, 'a> Group<'e, 'a> {
    fn of(mut entries: Vec<&'e Entry<'a>>) -> Self {
        entries.sort_by_key(|entry| entry.order());
        Self(entries)
    }

    /// What "watch" opens of it: the one that was begun, else the best one.
    fn main(&self) -> Option<&'e Entry<'a>> {
        let begun = self.0.iter().filter(|entry| entry.opens()).filter_map(|entry| Some((entry, entry.begun()?.at))).max_by_key(|(_, at)| *at);
        begun.map(|(entry, _)| *entry).or_else(|| self.0.iter().copied().find(|entry| entry.opens()))
    }

    fn last(&self) -> Option<&'a Place> {
        self.0.iter().filter_map(|entry| entry.place).max_by_key(|place| place.at)
    }

    fn is_listed(&self) -> bool {
        self.0.iter().any(|entry| entry.is_listed())
    }

    fn watched(&self) -> bool {
        self.0.iter().any(|entry| entry.watched())
    }

    fn arriving(&self) -> bool {
        let states = || self.0.iter().map(|entry| entry.state);
        states().any(|state| state == VersionState::Arriving) && !states().any(|state| state == VersionState::Ready)
    }

    fn why(&self) -> Option<Why> {
        let main = self.main()?;
        if main.begun().is_some() {
            return Some(Why::Begun);
        }
        let others = || self.0.iter().filter(|entry| entry.opens() && entry.told.file.id != main.told.file.id);
        (others().count() > 0 && others().all(|other| other.told.file.bytes < main.told.file.bytes)).then_some(Why::Size)
    }
}

/// Everything of one title.
struct Whole<'a> {
    title: &'a Title,
    /// Without the extras.
    videos: Vec<Entry<'a>>,
    extras: Vec<Entry<'a>>,
}

fn all<'a>(kept: &'a Kept, now: &Now<'a>) -> Vec<Whole<'a>> {
    let mut of: HashMap<&str, (Vec<Entry<'a>>, Vec<Entry<'a>>)> = HashMap::new();
    for told in told(kept).into_iter().flatten() {
        let Some(title) = told.file.title.as_deref() else { continue };
        let (videos, extras) = of.entry(title).or_default();
        if told.extra { extras } else { videos }.push(Entry::new(told, now));
    }
    kept.titles.iter().filter_map(|title| of.remove(title.id.as_str()).map(|(videos, extras)| Whole { title, videos, extras })).collect()
}

impl<'a> Whole<'a> {
    /// A title without a file is not in the list.
    fn is_listed(&self) -> bool {
        self.listed().next().is_some()
    }

    /// The files that are there. The extras only where there never was anything
    /// else, or where somebody said that is what they are: nobody could get to
    /// them any more. What is left of a film that was deleted does not count.
    fn listed(&self) -> impl Iterator<Item = &Entry<'a>> {
        let (none, never) = (!self.videos.iter().any(Entry::is_listed), self.videos.is_empty());
        self.videos.iter().chain(self.extras.iter().filter(move |entry| none && (never || entry.told.file.by_user))).filter(|entry| entry.is_listed())
    }

    /// A film is one group; of a series every episode is, in order.
    fn groups(&self) -> Vec<(Option<Numbers>, Group<'_, 'a>)> {
        if self.title.kind == Kind::Film {
            return vec![(None, Group::of(self.videos.iter().collect()))];
        }
        let mut episodes: BTreeMap<(u8, u32, u32), (Numbers, Vec<&Entry<'a>>)> = BTreeMap::new();
        for entry in &self.videos {
            if let Some(numbers) = entry.numbers {
                let (known, entries) = episodes.entry(numbers.order()).or_insert_with(|| (numbers, Vec::new()));
                known.to = known.to.max(numbers.to);
                entries.push(entry);
            }
        }
        episodes.into_values().map(|(numbers, entries)| (Some(numbers), Group::of(entries))).collect()
    }

    fn unplaced(&self) -> Vec<&Entry<'a>> {
        let all = self.videos.iter().filter(|entry| self.title.kind == Kind::Series && entry.numbers.is_none() && entry.is_listed());
        all.collect()
    }

    /// What "watch" opens: [`up_next`], and a file nobody could place where that
    /// is the last one begun, or where there is nothing else left to see.
    fn next<'w>(&'w self, groups: &[Grouped<'w, 'a>]) -> Option<(Option<Numbers>, &'w Entry<'a>)> {
        let placed = up_next(groups);
        let mut loose: Vec<&Entry<'a>> = self.unplaced().into_iter().filter(|entry| entry.opens()).collect();
        loose.sort_by_key(|entry| entry.told.file.listed.as_str());
        let seen = groups.iter().filter_map(|(_, group)| group.last()).map(|place| place.at).max();
        let begun = loose.iter().filter_map(|entry| Some((entry, entry.begun()?.at))).filter(|(_, at)| seen.is_none_or(|seen| *at > seen)).max_by_key(|(_, at)| *at);
        if let Some((entry, _)) = begun {
            return Some((None, entry));
        }
        // Seen in another copy is seen.
        let unseen = |entry: &Entry<'_>| groups.iter().any(|(_, group)| !group.watched() && group.0.iter().any(|one| one.told.file.id == entry.told.file.id));
        if placed.is_some_and(|(_, entry)| entry.begun().is_some() || unseen(entry)) {
            return placed;
        }
        loose.iter().find(|entry| !entry.watched()).map(|entry| (None, *entry)).or(placed).or_else(|| loose.first().map(|entry| (None, *entry)))
    }

    fn card(&self, kept: &Kept, same: Option<&Title>) -> TitleCard {
        let Title { id, kind, anime, name, year, .. } = self.title.clone();
        let groups = self.groups();
        let next = self.next(&groups).or_else(|| self.listed().filter(|entry| entry.opens()).min_by_key(|entry| entry.order()).map(|entry| (None, entry)));
        let (begun, duration) = next.map_or((None, None), |(_, entry)| (entry.begun(), entry.length()));
        let unplaced = self.unplaced();
        let listed = || self.listed();
        // The specials are no part of "everything".
        let regular: Vec<_> = regular(&groups).filter(|(_, group)| group.is_listed()).collect();
        let mut names: Vec<String> = kept.names.iter().filter(|name| name.title == id).map(|name| name.key.clone()).chain([plain_key(&name)]).collect();
        names.sort();
        names.dedup();
        TitleCard {
            names,
            cover_path: None,
            added_at: listed().map(|entry| entry.told.file.added_at).max().unwrap_or(self.title.added_at),
            seen_at: self.videos.iter().filter_map(|entry| entry.place).map(|place| place.at).filter(|at| *at > 0).max(),
            videos: listed().count(),
            state: next.map(|(_, entry)| entry).or_else(|| listed().min_by_key(|entry| entry.order())).map_or(VersionState::Gone, |entry| entry.state),
            watched: (!regular.is_empty() || !unplaced.is_empty()) && regular.iter().all(|(_, group)| group.watched() && !group.arriving()) && unplaced.iter().all(|entry| entry.watched()),
            seconds: duration,
            left: duration.map(|duration| (duration - begun.map_or(0.0, |place| place.position)).max(0.0)),
            goes_on: begun.is_some(),
            on_disk: self.videos.iter().chain(&self.extras).filter(|entry| entry.is_listed()).all(|entry| kept.packs.iter().any(|pack| pack.on_disk && pack.id == entry.told.file.pack)),
            up_next: next.map(|(numbers, entry)| Watchable {
                pack: entry.told.file.pack.clone(),
                file_id: entry.told.file.id.clone(),
                season: numbers.and_then(|numbers| numbers.season),
                episode: numbers.filter(|numbers| numbers.season.is_some()).map(|numbers| numbers.episode),
                absolute: numbers.filter(|numbers| numbers.season.is_none()).map(|numbers| numbers.episode),
            }),
            ask: if same.is_some() { Some(Ask::SameFilm) } else { (!unplaced.is_empty()).then_some(Ask::Episode) },
            id,
            kind,
            anime,
            name,
            year,
        }
    }
}

type Grouped<'e, 'a> = (Option<Numbers>, Group<'e, 'a>);

/// Without the specials, unless there is nothing else.
fn regular<'g, 'e, 'a>(groups: &'g [Grouped<'e, 'a>]) -> impl Iterator<Item = &'g Grouped<'e, 'a>> {
    let special = |numbers: &Option<Numbers>| numbers.is_some_and(|numbers| numbers.season == Some(0));
    let only = groups.iter().all(|(numbers, _)| special(numbers));
    groups.iter().filter(move |(numbers, _)| only || !special(numbers))
}

/// As `player::episodes::up_next`, over every file there is of an episode:
/// where one stopped, else the next one that can be opened and was not
/// watched, else the first.
fn up_next<'e, 'a>(groups: &[Grouped<'e, 'a>]) -> Option<(Option<Numbers>, &'e Entry<'a>)> {
    let main = |(numbers, group): &Grouped<'e, 'a>| Some((*numbers, group.main()?));
    let last = groups.iter().enumerate().filter_map(|(at, (_, group))| Some((at, group.last()?))).max_by_key(|(_, place)| place.at);
    let order: Vec<&Grouped<'e, 'a>> = regular(groups).collect();
    let unwatched = |from: usize| order.iter().filter(|(_, group)| !group.watched()).filter(|one| groups.iter().position(|(numbers, _)| *numbers == one.0).is_some_and(|at| at >= from)).find_map(|one| main(one));
    if let Some((at, place)) = last {
        // One that was seen before and only looked into is not begun again.
        if !place.finished
            && (is_begun(place) || !place.watched)
            && let Some(this) = groups.get(at).and_then(main)
        {
            return Some(this);
        }
        if let Some(next) = unwatched(at + 1) {
            return Some(next);
        }
    }
    unwatched(0).or_else(|| order.iter().find_map(|one| main(one)))
}

/// Of a film without a year: the one of the list that has its name and one.
fn same_film<'a>(whole: &Whole<'a>, all: &[Whole<'a>], kept: &Kept) -> Option<&'a Title> {
    let title = whole.title;
    if title.kind != Kind::Film || title.by_user || title.year.is_some() {
        return None;
    }
    let keys = |id: &str, name: &str| -> Vec<String> { kept.names.iter().filter(|known| known.title == id).map(|known| known.key.clone()).chain([plain_key(name)]).collect() };
    let own = keys(&title.id, &title.name);
    let alike = |other: &&Whole<'a>| other.title.kind == Kind::Film && other.title.year.is_some() && other.is_listed() && keys(&other.title.id, &other.title.name).iter().any(|key| own.contains(key));
    all.iter().filter(alike).map(|other| other.title).max_by_key(|other| other.year)
}

pub fn list(kept: &Kept, now: &Now<'_>) -> MediaList {
    let all = all(kept, now);
    let titles = all.iter().filter(|whole| whole.is_listed()).map(|whole| whole.card(kept, same_film(whole, &all, kept))).collect();
    MediaList { ready: now.ready, titles }
}

/// `files`, and the deleted ones of the same film or episode: the page does not
/// show those, and they still say it was seen, or begun.
pub fn with_gone(kept: &Kept, files: &HashSet<String>) -> HashSet<String> {
    let (states, places) = (HashMap::new(), HashMap::new());
    let all = all(kept, &Now { ready: true, states: &states, places: &places });
    let mut found = files.clone();
    for (_, group) in all.iter().flat_map(Whole::groups) {
        let ids = || group.0.iter().map(|entry| &entry.told.file.id);
        if ids().any(|id| files.contains(id)) {
            found.extend(group.0.iter().filter(|entry| !entry.is_listed()).map(|entry| entry.told.file.id.clone()));
        }
    }
    found
}

/// `None`: there is no such title, or nothing of it was ever here.
pub fn page(kept: &Kept, now: &Now<'_>, id: &str) -> Option<TitlePage> {
    let all = all(kept, now);
    let whole = all.iter().find(|whole| whole.title.id == id)?;
    let subtitles = subtitles_of(kept, whole);
    let shown = |entry: &Entry<'_>| entry.shown(subtitles.get(&entry.told.file.id).cloned().unwrap_or_default());
    // A file that went is told of only where nothing took its place.
    let versions = |group: &Group<'_, '_>| -> Vec<Version> {
        let here = group.is_listed();
        // One that was seen and deleted was still seen, whatever file is there now.
        let seen = here && group.0.iter().any(|entry| !entry.is_listed() && entry.watched());
        let files = group.0.iter().filter(|entry| entry.is_listed() || !here).map(|entry| shown(entry));
        files.map(|version| Version { watched: version.watched || seen, ..version }).collect()
    };
    let groups = whole.groups();
    let same = same_film(whole, &all, kept);
    let card = whole.card(kept, same);
    let why = card.up_next.as_ref().and_then(|next| groups.iter().find(|(_, group)| group.0.iter().any(|entry| entry.told.file.id == next.file_id))?.1.why());
    let (mut seasons, mut films): (Vec<Season>, Vec<Version>) = Default::default();
    for (numbers, group) in &groups {
        let Some(numbers) = numbers else {
            films = versions(group);
            continue;
        };
        // An episode that was watched stays watched without its file.
        if !group.is_listed() && !group.watched() {
            continue;
        }
        let episode = TitleEpisode {
            season: numbers.season,
            number: numbers.season.map(|_| numbers.episode),
            number_to: numbers.to,
            absolute: if numbers.season.is_none() { Some(numbers.episode) } else { None },
            name: None,
            summary: None,
            air_day: None,
            air_at: None,
            runtime: None,
            versions: versions(group),
        };
        match seasons.last_mut().filter(|season| season.number == numbers.season) {
            Some(season) => season.episodes.push(episode),
            None => seasons.push(Season { number: numbers.season, episodes: vec![episode] }),
        }
    }
    Some(TitlePage {
        card,
        source: None,
        original_name: None,
        country: None,
        summary: None,
        status: None,
        seasons,
        unplaced: whole.unplaced().into_iter().map(&shown).collect(),
        extras: whole.extras.iter().filter(|entry| entry.is_listed()).map(&shown).collect(),
        versions: films,
        candidates: Vec::new(),
        same_as: same.map(|title| SameAs { id: title.id.clone(), name: title.name.clone(), year: title.year }),
        why,
    })
}

/// The languages of the subtitle files beside every video of `whole`.
fn subtitles_of(kept: &Kept, whole: &Whole<'_>) -> HashMap<String, Vec<TrackLanguage>> {
    let mut found = HashMap::new();
    let mut packs: Vec<&str> = whole.videos.iter().chain(&whole.extras).map(|entry| entry.told.file.pack.as_str()).collect();
    packs.sort_unstable();
    packs.dedup();
    for pack in packs {
        let Some(pack) = kept.packs.iter().find(|known| known.id == pack) else { continue };
        let files: Vec<&FileRow> = kept.files.iter().filter(|file| file.pack == pack.id && file.gone_at.is_none()).collect();
        if !files.iter().any(|file| file.role == PlayRole::Subtitle) {
            continue;
        }
        let playable = playable(pack, files.into_iter(), |file| if file.whole { PlayFileState::Ready } else { PlayFileState::Arriving });
        let videos = episodes::videos(&playable);
        for video in &videos {
            let languages = by_name(episodes::subtitles(video, &videos, &playable.files, &[]).into_iter().filter_map(|side| side.language));
            found.insert(video.id.clone(), languages);
        }
    }
    found
}

/// A pack as the player knows one.
pub fn playable<'a>(pack: &Pack, files: impl Iterator<Item = &'a FileRow>, state: impl Fn(&FileRow) -> PlayFileState) -> Playable {
    let files = files.map(|file| PlayFile { listed: file.listed.clone(), path: file.path.clone(), bytes: file.bytes, role: file.role, state: state(file) });
    Playable { info_hash: pack.id.clone(), name: pack.name.clone(), shares_folder: pack.shares_folder, files: files.collect() }
}
