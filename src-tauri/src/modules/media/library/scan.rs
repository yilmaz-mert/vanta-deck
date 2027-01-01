//! Films that lie in a folder and were in no download: what is there, and
//! which of it belongs together. Nothing is written here and no film is read.
//!
//! # Interface
//! - [`walk`]: every video and subtitle below a folder, by name and size.
//!   Bounded ([`MAX_DEPTH`], [`MAX_ENTRIES`]), links are not entered. Blocking.
//! - [`sort`]: what of it is new, whose it is, and which known film it is that
//!   somebody moved. Pure but for the looks at files, which are handed in.
//!
//! A film or a show has its folder for itself when nothing else lies there;
//! then every subtitle in it is its own. Where several lie side by side each is
//! a pack of its own, and only what is named after it goes along.
//!
//! A video that is not called like a film (`Holiday.mp4`) is found, and never
//! taken over unless somebody says so. The cutscenes of a game are not found at
//! all: what lies below a program counts only if most of it is film, or if it
//! has a folder of its own that is called like one.

use std::collections::{HashMap, HashSet, VecDeque};
use std::os::windows::fs::MetadataExt;
use std::path::{Component, Path, PathBuf};
use std::time::UNIX_EPOCH;

use super::group::{Called, Standing, called, is_same};
use super::model::Kind;
use super::repo::FileRow;
use crate::core::film_files::{self, Content, DISC_FOLDERS, content_of, is_subtitle, is_video};
use crate::core::links::is_link;
use crate::core::playable::PlayRole;
use crate::modules::media::names::{Named, bare_number, folders, home_of, id_of, is_aside, is_called_after, name_of, read, season_folder, stem};
use crate::modules::media::player::episodes::is_named_after;

const MAX_DEPTH: usize = 8;
const MAX_ENTRIES: usize = 50_000;
const HIDDEN_OR_SYSTEM: u32 = 0x2 | 0x4;
/// Programs and games only; every one of them has videos of its own.
const NO_FILMS: &[&str] = &["windows", "windows.old", "program files", "program files (x86)", "windowsapps", "steamapps", "xboxgames", "node_modules"];

/// A video or a subtitle.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Seen {
    /// Its parts below the folder, with `/`.
    pub below: String,
    pub path: PathBuf,
    pub bytes: u64,
    /// When it came to this drive.
    pub since: i64,
}

#[derive(Debug, Default)]
pub struct Walk {
    pub files: Vec<Seen>,
    /// Copies of film discs: they play only as a whole.
    pub discs: usize,
    /// There is more than was looked at.
    pub cut: bool,
}

/// `skips`: folders (by their path below `root`) that are not entered. `tell`
/// hears how many files and videos there were so far; `false` from it ends the
/// walk. `None`: it was ended.
pub fn walk(root: &Path, skips: &dyn Fn(&str) -> bool, tell: &mut dyn FnMut(usize, usize) -> bool) -> Option<Walk> {
    let mut found = Walk::default();
    let mut programs: Vec<String> = Vec::new();
    let mut all: Vec<Seen> = Vec::new();
    let (mut left, mut videos) = (MAX_ENTRIES, 0);
    let mut open = VecDeque::from([(root.to_path_buf(), String::new(), 0_usize)]);
    'folders: while let Some((dir, below, depth)) = open.pop_front() {
        if !tell(all.len(), videos) {
            return None;
        }
        let Ok(entries) = std::fs::read_dir(&dir) else { continue };
        let mut program = false;
        for entry in entries.filter_map(Result::ok) {
            if left == 0 {
                found.cut = true;
                break 'folders;
            }
            left -= 1;
            // Of a link this is the link itself.
            let Ok(meta) = entry.metadata() else { continue };
            let name = entry.file_name().to_string_lossy().into_owned();
            let lower = name.to_lowercase();
            let below = if below.is_empty() { name } else { format!("{below}/{name}") };
            if is_link(&meta) || meta.file_attributes() & HIDDEN_OR_SYSTEM != 0 {
                continue;
            }
            if meta.is_dir() {
                if DISC_FOLDERS.contains(&lower.as_str()) {
                    found.discs += 1;
                } else if !NO_FILMS.contains(&lower.as_str()) && !skips(&below) {
                    if depth < MAX_DEPTH {
                        open.push_back((entry.path(), below, depth + 1));
                    } else {
                        found.cut = true;
                    }
                }
                continue;
            }
            program |= lower.ends_with(".exe") || lower.ends_with(".dll");
            videos += usize::from(is_video(&lower, meta.len()));
            let since = meta.created().or_else(|_| meta.modified()).ok().and_then(|at| at.duration_since(UNIX_EPOCH).ok());
            all.push(Seen { below, path: entry.path(), bytes: meta.len(), since: since.and_then(|since| i64::try_from(since.as_secs()).ok()).unwrap_or(0) });
        }
        // What lies beside films in the folder itself makes no game of them.
        if program && !below.is_empty() {
            programs.push(below);
        }
    }
    // The outer ones come first.
    for program in &programs {
        if is_film(&all, program) {
            continue;
        }
        // `Downloads` with an installer in it, and the folder of a film.
        let own: HashSet<String> = all.iter().filter_map(|file| Some(below_of(&file.below, program)?.split_once('/')?.0.to_owned())).collect();
        let films: Vec<String> = own.into_iter().filter(|name| read(name, &format!("{name}.x"), true).sure).map(|name| format!("{program}/{name}")).collect();
        let films: Vec<String> = films.into_iter().filter(|film| !programs.iter().any(|program| program == film || below_of(program, film).is_some()) && is_film(&all, film)).collect();
        all.retain(|file| below_of(&file.below, program).is_none() || films.iter().any(|film| below_of(&file.below, film).is_some()));
    }
    all.retain(|file| file.bytes > 0 && (is_video(&file.below.to_lowercase(), file.bytes) || is_subtitle(&file.below)));
    found.files = all;
    Some(found)
}

fn below_of<'a>(path: &'a str, folder: &str) -> Option<&'a str> {
    path.strip_prefix(folder)?.strip_prefix('/')
}

/// Most of what lies below `folder` is film; also when nothing does.
fn is_film(all: &[Seen], folder: &str) -> bool {
    let inside = || all.iter().filter(|file| below_of(&file.below, folder).is_some()).map(|file| (file.below.as_str(), file.bytes));
    inside().next().is_none() || content_of(inside()) == Some(Content::Video)
}

/// How a file that is known is known.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Known {
    Listed,
    /// Its folder was taken off the list.
    Left,
    /// Somebody did not want it in the list.
    Unwanted,
    /// Its download left the list half done. What lies there now has its full
    /// length either way: nobody can tell whether it is the film.
    Half,
}

/// A file that comes into the library.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct New {
    /// What it is called in its pack.
    pub listed: String,
    pub path: PathBuf,
    pub bytes: u64,
    pub since: i64,
    pub role: PlayRole,
}

/// New files of one film or show in one folder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Bundle {
    /// The pack there is already; `None`: a new one.
    pub pack: Option<String>,
    pub name: String,
    pub shares_folder: bool,
    pub files: Vec<New>,
    /// Below the folder that was looked through.
    pub home: String,
}

/// Everything new that is one title.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Group {
    pub name: String,
    /// The name as it is compared.
    pub key: String,
    pub kind: Kind,
    pub year: Option<u32>,
    /// It is called like a film or a show, or was in the list until its folder was taken off.
    pub sure: bool,
    /// Somebody did not want it in the list before.
    pub unwanted: bool,
    /// It may be what a download left behind ([`Known::Half`]).
    pub half: bool,
    pub bundles: Vec<Bundle>,
}

impl Group {
    pub fn called(&self) -> Called {
        Called { key: self.key.clone(), kind: self.kind, year: self.year }
    }

    fn news(&self) -> impl Iterator<Item = &New> {
        self.bundles.iter().flat_map(|bundle| &bundle.files).filter(|file| file.role == PlayRole::Video)
    }

    pub fn videos(&self) -> usize {
        self.news().count()
    }

    pub fn bytes(&self) -> u64 {
        self.news().map(|file| file.bytes).sum()
    }
}

#[derive(Debug, Default)]
pub struct Sorted {
    pub groups: Vec<Group>,
    /// Subtitles that came to films that are known.
    pub along: Vec<Bundle>,
    /// Films that are known and were moved here, by their ids.
    pub moved: Vec<(String, PathBuf)>,
    /// Videos that are in the library already.
    pub known: usize,
    /// Known packs, and whether other films lie beside them now.
    pub shares: HashMap<String, bool>,
}

/// What the library knows, and what it knows it under.
pub struct Library<'a> {
    pub files: &'a [(FileRow, Known)],
    /// The place of a path, however it is spelled.
    pub place: &'a dyn Fn(&Path) -> String,
    /// A file is not where it was, though its drive is there.
    pub lost: &'a dyn Fn(&FileRow) -> bool,
    /// Which titles are in the list and which were taken off it, also by what
    /// lies in other folders or nowhere any more.
    pub standing: &'a Standing<'a>,
}

/// `root`: the folder that was looked through; `files`: what is in it.
pub fn sort(root: &Path, files: Vec<Seen>, library: &Library<'_>) -> Sorted {
    let mut sorted = Sorted::default();
    let mut known: HashMap<String, (&FileRow, Known)> = HashMap::new();
    for (file, how) in library.files {
        let place = (library.place)(&file.path);
        let better = match known.get(&place) {
            None => true,
            // One that is gone may have come back under another name's row.
            Some((other, as_what)) => file.gone_at.is_none() && (other.gone_at.is_some() || *as_what != Known::Listed),
        };
        if better {
            known.insert(place, (file, *how));
        }
    }
    let mut places: HashMap<PathBuf, String> = files.iter().map(|file| (file.path.clone(), (library.place)(&file.path))).collect();
    follow(&files, library, &mut known, &mut places, &mut sorted.moved);

    let mut homes: Vec<(String, Vec<Seen>)> = Vec::new();
    let mut at: HashMap<String, usize> = HashMap::new();
    for file in files {
        let home = home_of(file.below.rsplit_once('/').map_or("", |(dir, _)| dir)).to_owned();
        let index = *at.entry(home.clone()).or_insert_with(|| {
            homes.push((home, Vec::new()));
            homes.len() - 1
        });
        if let Some((_, files)) = homes.get_mut(index) {
            files.push(file);
        }
    }
    let ids: HashMap<&str, &Path> = library.files.iter().map(|(file, _)| (file.id.as_str(), file.path.as_path())).collect();
    let is_video = |file: &(Seen, PlayRole)| file.1 == PlayRole::Video;
    // Titles of which something in here is or was in the list.
    let mut here: Vec<Called> = Vec::new();
    // And whether somebody took the title off the list.
    let mut groups: Vec<(Group, bool)> = Vec::new();
    for (home, files) in homes {
        for part in parts_of(root, &home, files) {
            let of = |file: &(Seen, PlayRole)| places.get(&file.0.path).and_then(|place| known.get(place)).copied();
            let how = |file: &(Seen, PlayRole)| of(file).map(|(_, how)| how);
            let count = |wanted: Option<Known>| part.files.iter().filter(|file| is_video(file) && how(file) == wanted).count();
            let (listed, back) = (count(Some(Known::Listed)), count(Some(Known::Left)) > 0);
            let stand = library.standing.of(&part.called);
            if listed > 0 || back {
                here.push(part.called.clone());
            }
            sorted.known += listed;
            for (row, _) in part.files.iter().filter_map(of) {
                sorted.shares.insert(row.pack.clone(), part.shared);
            }
            // It was in the list, whatever it is called.
            let sure = part.sure || back;
            let barred = !stand.listed && !stand.out.is_empty();
            let (unwanted, half) = (count(Some(Known::Unwanted)) > 0, count(Some(Known::Half)) > 0);
            // Not wanted is the whole of it, unless some of it is in the list:
            // then only what was left out stays out.
            let pieces = if listed > 0 || back || stand.listed || !stand.seasons.is_empty() || (half && !unwanted && count(None) > 0) {
                pieces_of(root, &home, part, stand.seasons, &how)
            } else {
                vec![(part, unwanted || half, half)]
            };
            for (part, unwanted, half) in pieces {
                let bundles = bundles_of(root, &home, &part, &of, &ids);
                if bundles.iter().flat_map(|bundle| &bundle.files).all(|file| file.role == PlayRole::Subtitle) {
                    if listed > 0 && !unwanted {
                        sorted.along.extend(bundles);
                    }
                    continue;
                }
                let Called { key, kind, year } = part.called;
                groups.push((Group { name: part.title, key, kind, year, sure, unwanted, half, bundles }, barred));
            }
        }
    }
    for (group, barred) in &mut groups {
        group.unwanted |= *barred && group.sure && !here.iter().any(|known| is_same(known, &group.called()));
    }
    sorted.groups = joined(groups.into_iter().map(|(group, _)| group).collect());
    sorted
}

/// A part of which something stays in the list: that with what is new, what
/// somebody did not want, and what a download may have left half done. With each
/// whether it is not wanted, and whether it is half. `refused`: seasons nobody wanted.
fn pieces_of(root: &Path, home: &str, part: Part, mut refused: HashSet<u32>, how: &impl Fn(&(Seen, PlayRole)) -> Option<Known>) -> Vec<(Part, bool, bool)> {
    let name = folder_name(root, home);
    let season = |file: &(Seen, PlayRole)| read(&name, in_home(home, &file.0), false).season;
    for file in part.files.iter().filter(|file| file.1 == PlayRole::Video && matches!(how(file), Some(Known::Listed | Known::Left))) {
        if let Some(season) = season(file) {
            refused.remove(&season);
        }
    }
    let Part { called, title, sure, shared, files } = part;
    let (mut rest, mut out, mut half) = (Vec::new(), Vec::new(), Vec::new());
    for file in files {
        let to = match how(&file) {
            Some(Known::Unwanted) => &mut out,
            Some(Known::Half) => &mut half,
            None if season(&file).is_some_and(|season| refused.contains(&season)) => &mut out,
            _ => &mut rest,
        };
        to.push(file);
    }
    // Subtitles alone are no film: they stay with the one they came with.
    if !rest.iter().any(|(_, role)| *role == PlayRole::Video) {
        if out.is_empty() { &mut half } else { &mut out }.append(&mut rest);
    }
    let piece = |files, unwanted, half| (Part { called: called.clone(), title: title.clone(), sure, shared, files }, unwanted, half);
    [piece(rest, false, false), piece(out, true, false), piece(half, true, true)].into_iter().filter(|(part, ..)| !part.files.is_empty()).collect()
}

/// One line for each title, and another for what of it is not wanted.
fn joined(mut groups: Vec<Group>) -> Vec<Group> {
    // A show without a year goes to the one that has one, if there is only one.
    groups.sort_by_key(|group| group.year.is_none());
    let mut lines: Vec<Group> = Vec::new();
    for group in groups {
        let called = group.called();
        let alike = |other: &Group| group.sure && other.sure && (group.unwanted, group.half) == (other.unwanted, other.half);
        match one_of(&called, lines.iter().enumerate().filter(|(_, other)| alike(other)).map(|(at, other)| (at, other.called()))) {
            Some(at) => lines.get_mut(at).into_iter().for_each(|line| line.bundles.extend(group.bundles.iter().cloned())),
            None => lines.push(group),
        }
    }
    lines
}

/// Which of these is the same title; not if it may be several.
fn one_of(called: &Called, others: impl Iterator<Item = (usize, Called)>) -> Option<usize> {
    let same: Vec<(usize, Called)> = others.filter(|(_, other)| is_same(called, other)).collect();
    same.iter().find(|(_, other)| other.year == called.year).or(if same.len() == 1 { same.first() } else { None }).map(|(at, _)| *at)
}

/// A known film that is gone and a new one of its name and length are the same,
/// as long as there is one of each; and so is one of its length that says the same
/// with another name. A name that says something else is meant to. What a
/// download left half done is no more whole elsewhere; what came to the drive
/// after that is another file.
fn follow<'a>(files: &[Seen], library: &'a Library<'_>, known: &mut HashMap<String, (&'a FileRow, Known)>, places: &mut HashMap<PathBuf, String>, moved: &mut Vec<(String, PathBuf)>) {
    let called = |name: &str, bytes: u64| (name_of(name).to_lowercase(), bytes);
    let mut new: HashMap<(String, u64), Vec<&Seen>> = HashMap::new();
    for file in files.iter().filter(|file| places.get(&file.path).is_none_or(|place| !known.contains_key(place))) {
        new.entry(called(&file.below, file.bytes)).or_default().push(file);
    }
    let mut lost: HashMap<(String, u64), Vec<&(FileRow, Known)>> = HashMap::new();
    for one in library.files.iter().filter(|(file, how)| file.whole || *how == Known::Half) {
        let name = called(&one.0.path.to_string_lossy().replace('\\', "/"), one.0.bytes);
        if new.contains_key(&name) && (library.lost)(&one.0) {
            lost.entry(name).or_default().push(one);
        }
    }
    for (name, rows) in lost {
        let Some([file]) = new.get(&name).map(Vec::as_slice) else { continue };
        let rows: Vec<_> = rows.into_iter().filter(|(row, _)| row.whole || row.gone_at.is_some_and(|gone| file.since <= gone)).collect();
        if let [(row, how)] = rows.as_slice() {
            known.remove(&(library.place)(&row.path));
            // By its new path from now on.
            if let Some(place) = places.get(&file.path) {
                known.insert(place.clone(), (row, *how));
            }
            moved.push((row.id.clone(), file.path.clone()));
        }
    }
    let done: HashSet<&PathBuf> = moved.iter().map(|(_, path)| path).collect();
    let mut new: HashMap<u64, Vec<&Seen>> = HashMap::new();
    for file in files.iter().filter(|file| !done.contains(&file.path) && !is_subtitle(&file.below) && places.get(&file.path).is_none_or(|place| !known.contains_key(place))) {
        new.entry(file.bytes).or_default().push(file);
    }
    let followed: HashSet<String> = moved.iter().map(|(id, _)| id.clone()).collect();
    let mut lost: HashMap<u64, Vec<&(FileRow, Known)>> = HashMap::new();
    for one in library.files.iter().filter(|(file, _)| file.whole && file.role == PlayRole::Video && new.contains_key(&file.bytes) && !followed.contains(&file.id)) {
        if (library.lost)(&one.0) {
            lost.entry(one.0.bytes).or_default().push(one);
        }
    }
    for (bytes, rows) in lost {
        if let ([(row, how)], Some([file])) = (rows.as_slice(), new.get(&bytes).map(Vec::as_slice))
            && (row.by_user || says(&row.path) == says(&file.path))
        {
            known.remove(&(library.place)(&row.path));
            if let Some(place) = places.get(&file.path) {
                known.insert(place.clone(), (row, *how));
            }
            moved.push((row.id.clone(), file.path.clone()));
        }
    }
    moved.sort();
}

/// Whose it is and which episode, by its own name and its folder's.
fn says(path: &Path) -> (Called, Option<u32>, Option<u32>) {
    let name = |path: Option<&std::ffi::OsStr>| path.map(|name| name.to_string_lossy().into_owned()).unwrap_or_default();
    let (folder, file) = (name(path.parent().and_then(Path::file_name)), name(path.file_name()));
    let named = read(&folder, &file, true);
    (called(&named, &file), named.season, named.episode)
}

/// One film or show in one folder, with what is known of it too.
struct Part {
    called: Called,
    title: String,
    sure: bool,
    shared: bool,
    files: Vec<(Seen, PlayRole)>,
}

fn in_home<'a>(home: &str, file: &'a Seen) -> &'a str {
    if home.is_empty() { &file.below } else { file.below.get(home.len() + 1..).unwrap_or(&file.below) }
}

/// What a folder is called; the one that was looked through too. Of `Season 1`
/// alone the show is asked for further up.
fn folder_name(root: &Path, home: &str) -> String {
    if !home.is_empty() {
        return name_of(home).to_owned();
    }
    let mut names = root.ancestors().map_while(Path::file_name).map(|name| name.to_string_lossy().into_owned());
    let own = names.next().unwrap_or_default();
    let Some(season) = season_folder(&own) else { return own };
    names.find(|name| season_folder(name).is_none()).map_or(own, |show| format!("{show} {season}"))
}

fn parts_of(root: &Path, home: &str, files: Vec<Seen>) -> Vec<Part> {
    let real = film_files::videos(files.iter().map(|file| (in_home(home, file), file.bytes)));
    let (mut videos, mut extras, mut subtitles) = (Vec::new(), Vec::new(), Vec::new());
    for (index, file) in files.into_iter().enumerate() {
        if is_subtitle(&file.below) {
            subtitles.push(file);
        } else if real.contains(&index) {
            if is_aside(in_home(home, &file)) { &mut extras } else { &mut videos }.push(file);
        }
    }
    if videos.is_empty() {
        std::mem::swap(&mut videos, &mut extras);
    }
    let (name, alone) = (folder_name(root, home), videos.len() == 1);
    let mut told: Vec<(Seen, Named, Called)> = videos
        .into_iter()
        .map(|file| {
            let named = read(&name, in_home(home, &file), alone);
            let called = called(&named, in_home(home, &file));
            (file, named, called)
        })
        .collect();
    // `300.mkv` and `21.mkv` among other films are no episodes of the folder.
    let bare = |file: &Seen| bare_number(in_home(home, file)).filter(|_| read(&name, in_home(home, file), true).episode.is_none());
    let mut numbers: Vec<u32> = told.iter().filter_map(|(file, ..)| bare(file)).collect();
    numbers.sort_unstable();
    let counted = numbers.len() > 1 && (numbers.windows(2).any(|pair| matches!(pair, [a, b] if b - a == 1)) || told.iter().any(|(file, ..)| name_of(&file.below).starts_with('0') && bare(file).is_some()));
    if !counted && numbers.len() < told.len() {
        for (file, named, own) in &mut told {
            if bare(file).is_some() {
                let listed = in_home(home, file);
                *named = read(stem(listed), listed, true);
                *own = called(named, listed);
            }
        }
    }
    let mut parts: Vec<Part> = Vec::new();
    let episodes = told.iter().filter(|(_, named, _)| named.episode.is_some()).count();
    // `The Show - Special.mkv` among the episodes of a season. In a folder for
    // everything a film lies beside them too: that is no part of the show.
    let mut shows: HashMap<&str, usize> = HashMap::new();
    for (_, _, called) in told.iter().filter(|(_, named, _)| named.episode.is_some()) {
        *shows.entry(called.key.as_str()).or_default() += 1;
    }
    let show = shows.into_iter().max_by_key(|(key, count)| (*count, std::cmp::Reverse(*key))).map(|(key, _)| key.to_owned()).unwrap_or_default();
    let its_folder = is_called_after(&name, &show);
    let stray = |file: &Seen, named: &Named| {
        let (after, most) = (is_called_after(&named.title, &show), episodes > told.len() - episodes);
        let beside = most && (its_folder || after || folders(in_home(home, file)).any(|folder| season_folder(folder).is_some()));
        named.episode.is_none() && named.year.is_none() && episodes > 1 && (beside || (after && !named.sure))
    };
    let (strays, told): (Vec<_>, Vec<_>) = told.iter().cloned().partition(|(file, named, _)| stray(file, named));
    for (file, named, called) in told {
        match parts.iter_mut().find(|part| part.called == called) {
            Some(part) => {
                part.sure |= named.sure;
                part.files.push((file, PlayRole::Video));
            }
            None => parts.push(Part { called, title: named.title, sure: named.sure, shared: false, files: vec![(file, PlayRole::Video)] }),
        }
    }
    // Of a show one file may say the year and another may not.
    for at in (0..parts.len()).rev() {
        let others = parts.iter().enumerate().filter(|(other, _)| *other != at).map(|(at, part)| (at, part.called.clone()));
        let to = parts.get(at).filter(|part| part.called.year.is_none()).and_then(|part| one_of(&part.called, others));
        if let Some(to) = to {
            let part = parts.remove(at);
            if let Some(whole) = parts.get_mut(to - usize::from(to > at)) {
                whole.sure |= part.sure;
                whole.files.extend(part.files);
            }
        }
    }
    if let Some(most) = parts.iter_mut().filter(|part| strays.is_empty() || part.called.key == show).max_by_key(|part| part.files.len()) {
        most.files.extend(strays.into_iter().map(|(file, ..)| (file, PlayRole::Video)));
    }
    if let [only] = parts.as_mut_slice() {
        only.files.extend(extras.into_iter().map(|file| (file, PlayRole::Video)).chain(subtitles.into_iter().map(|file| (file, PlayRole::Subtitle))));
        return parts;
    }
    for part in &mut parts {
        part.shared = true;
    }
    // Nobody can tell whose the extras are.
    for file in subtitles {
        let listed = in_home(home, &file);
        let fits = |part: &Part| part.files.iter().filter(|(_, role)| *role == PlayRole::Video).map(|(video, _)| stem(&video.below).to_lowercase()).filter(|own| is_named_after(listed, own)).map(|own| own.len()).max();
        // `Film Two.srt` is after `Film Two.mkv` and not after `Film.mkv`.
        let best = parts.iter().enumerate().filter_map(|(at, part)| Some((fits(part)?, at))).max_by_key(|(length, _)| *length);
        if let Some(part) = best.and_then(|(_, at)| parts.get_mut(at)) {
            part.files.push((file, PlayRole::Subtitle));
        }
    }
    parts
}

/// What is left of `path` below `folder`, whatever the case; `None`: it lies somewhere else.
pub fn rest_of(path: &Path, folder: &Path) -> Option<PathBuf> {
    let same = |a: Component<'_>, b: Component<'_>| a.as_os_str().to_string_lossy().to_lowercase() == b.as_os_str().to_string_lossy().to_lowercase();
    let mut rest = path.components();
    for part in folder.components() {
        if !rest.next().is_some_and(|own| same(own, part)) {
            return None;
        }
    }
    Some(rest.as_path().to_path_buf())
}

/// The folder the names of a pack's files begin in: as far up from `path` as
/// its folders are still those it is listed with.
pub fn base_of(path: &Path, listed: &str) -> Option<PathBuf> {
    let mut at = path.parent()?;
    let folders: Vec<&str> = listed.split('/').rev().skip(1).collect();
    for folder in &folders {
        if at.file_name().is_none_or(|name| name.to_string_lossy().to_lowercase() != folder.to_lowercase()) {
            return path.parent().map(Path::to_path_buf);
        }
        at = at.parent()?;
    }
    Some(at.to_path_buf())
}

/// What is new of a part, by the pack it goes into. A file that was in the list
/// once goes back into its own: places and corrections hang on it.
fn bundles_of<'a>(root: &Path, home: &str, part: &Part, of: &impl Fn(&(Seen, PlayRole)) -> Option<(&'a FileRow, Known)>, ids: &HashMap<&str, &Path>) -> Vec<Bundle> {
    // A film among others is called after itself: the folder is not its own.
    // Episodes are read with the folder's name again: it may say their season.
    let name = match (part.shared, part.called.kind) {
        (true, Kind::Film) => {
            let listed = part.files.first().map(|(file, _)| in_home(home, file)).unwrap_or_default();
            let own = stem(listed).to_owned();
            // `Film.mkv` has its year from the folder, also beside its trailer.
            if called(&read(&own, listed, true), listed) == part.called { own } else { folder_name(root, home) }
        }
        _ => folder_name(root, home),
    };
    let bundle = |pack: Option<String>, files: Vec<New>| Bundle { pack, name: name.clone(), shares_folder: part.shared, files, home: home.to_owned() };
    let new = |file: &(Seen, PlayRole), listed: String| New { listed, path: file.0.path.clone(), bytes: file.0.bytes, since: file.0.since, role: file.1 };
    // Where most of it is already, and what its names are counted from.
    let mut packs: Vec<(&str, Option<PathBuf>, usize)> = Vec::new();
    let mut bundles: Vec<Bundle> = Vec::new();
    let mut fresh: Vec<&(Seen, PlayRole)> = Vec::new();
    for file in &part.files {
        let Some((row, how)) = of(file) else {
            fresh.push(file);
            continue;
        };
        match packs.iter_mut().find(|(pack, ..)| *pack == row.pack) {
            Some((_, _, count)) => *count += 1,
            None => packs.push((&row.pack, base_of(&row.path, &row.listed), 1)),
        }
        if how == Known::Listed {
            continue;
        }
        let back = new(file, row.listed.clone());
        match bundles.iter_mut().find(|bundle| bundle.pack.as_deref() == Some(row.pack.as_str())) {
            Some(bundle) => bundle.files.push(back),
            None => bundles.push(bundle(Some(row.pack.clone()), vec![back])),
        }
    }
    if fresh.is_empty() {
        return bundles;
    }
    packs.sort_by_key(|(_, _, count)| std::cmp::Reverse(*count));
    let named_from = |base: &Path, pack: Option<&str>| -> Option<Vec<New>> {
        let named = fresh.iter().map(|file| {
            let listed = rest_of(&file.0.path, base)?.to_string_lossy().replace('\\', "/");
            // Another file has that name in the pack, somewhere else by now.
            let taken = pack.is_some_and(|pack| ids.get(id_of(pack, &listed).as_str()).is_some_and(|known| *known != file.0.path));
            (!listed.is_empty() && !taken).then(|| new(file, listed))
        });
        named.collect()
    };
    let joined = packs.into_iter().find_map(|(pack, base, _)| Some((pack.to_owned(), named_from(&base?, Some(pack))?)));
    match joined {
        Some((pack, files)) => match bundles.iter_mut().find(|bundle| bundle.pack.as_deref() == Some(pack.as_str())) {
            Some(bundle) => bundle.files.extend(files),
            None => bundles.push(bundle(Some(pack), files)),
        },
        // Subtitles make no pack.
        None if fresh.iter().any(|file| file.1 == PlayRole::Video) => bundles.push(bundle(None, named_from(&root.join(home.replace('/', "\\")), None).unwrap_or_default())),
        None => {}
    }
    bundles
}

/// The folder all of a group lies in, below the one that was looked through.
pub fn common<'a>(homes: impl Iterator<Item = &'a str>) -> String {
    homes
        .map(|home| home.split('/').collect::<Vec<_>>())
        .reduce(|a, b| a.iter().zip(&b).take_while(|(a, b)| a == b).map(|(a, _)| *a).collect())
        .unwrap_or_default()
        .join("/")
}
