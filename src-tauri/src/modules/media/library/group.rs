//! Whose a file is, by what its name says: an exact name that is known, else a
//! title of its own. Pure. Nothing here moves a file that belongs somewhere.

use std::collections::{HashMap, HashSet};

use super::model::Kind;
use super::repo::{FileRow, Kept, Name, Pack, Title};
use super::scan::Known;
use crate::core::playable::PlayRole;
use crate::core::title::plain_key;
use crate::modules::media::names::{Named, is_aside, read};

/// A file's name, as it is compared.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Called {
    pub key: String,
    pub kind: Kind,
    pub year: Option<u32>,
}

/// A video of the library with what its name says.
pub struct Told<'a> {
    pub file: &'a FileRow,
    pub named: Named,
    /// Made about the film.
    pub extra: bool,
}

impl Told<'_> {
    pub fn called(&self) -> Called {
        called(&self.named, &self.file.listed)
    }
}

pub fn called(named: &Named, listed: &str) -> Called {
    let key = plain_key(&named.title);
    let key = if key.is_empty() { listed.to_lowercase() } else { key };
    Called { key, kind: if named.episode.is_some() { Kind::Series } else { Kind::Film }, year: named.year }
}

/// Two names of one title, as far as they say: a show's may leave the year out.
pub fn is_same(a: &Called, b: &Called) -> bool {
    (&a.key, a.kind) == (&b.key, b.kind) && (a.year == b.year || (a.kind == Kind::Series && (a.year.is_none() || b.year.is_none())))
}

/// Every video, pack after pack.
pub fn told(kept: &Kept) -> Vec<Vec<Told<'_>>> {
    told_of(&kept.packs, kept.files.iter())
}

/// `files`: ordered by their packs.
fn told_of<'a>(packs: &[Pack], files: impl Iterator<Item = &'a FileRow>) -> Vec<Vec<Told<'a>>> {
    let names: HashMap<&str, &str> = packs.iter().map(|pack| (pack.id.as_str(), pack.name.as_str())).collect();
    let mut packs: Vec<Vec<&'a FileRow>> = Vec::new();
    for file in files.filter(|file| file.role == PlayRole::Video) {
        match packs.last_mut().filter(|pack| pack.first().is_some_and(|first| first.pack == file.pack)) {
            Some(pack) => pack.push(file),
            None => packs.push(vec![file]),
        }
    }
    let of_pack = |files: Vec<&'_ FileRow>| {
        let only_extras = files.iter().all(|file| is_aside(&file.listed));
        let aside = |file: &FileRow| !only_extras && is_aside(&file.listed);
        let alone = files.iter().filter(|file| !aside(file)).count() == 1;
        let pack = files.first().and_then(|file| names.get(file.pack.as_str())).copied().unwrap_or_default();
        files.iter().map(|file| (read(pack, &file.listed, alone), if file.by_user { file.extra } else { aside(file) })).collect::<Vec<_>>()
    };
    let with_names = |files: Vec<&'a FileRow>| {
        let said = of_pack(files.clone());
        files.into_iter().zip(said).map(|(file, (named, extra))| Told { file, named, extra }).collect()
    };
    packs.into_iter().map(with_names).collect()
}

/// How a title stands in the list, whichever folder its files are in.
#[derive(Debug, Default)]
pub struct Stand<'a> {
    /// Some of it is in the list and there.
    pub listed: bool,
    /// What of it somebody did not want.
    pub out: Vec<&'a FileRow>,
    /// Seasons somebody did not want, and nothing of which is in the list.
    pub seasons: HashSet<u32>,
}

/// Every video that is known, by the title it has or would get.
pub struct Standing<'a> {
    names: &'a [Name],
    /// How it is known, its season and what it is called.
    rows: Vec<(&'a FileRow, Known, Option<u32>, Called)>,
    by_title: HashMap<&'a str, Vec<usize>>,
    /// Those nobody gave a title to.
    by_key: HashMap<String, Vec<usize>>,
}

impl<'a> Standing<'a> {
    pub fn of_all(names: &'a [Name], packs: &[Pack], files: &'a [(FileRow, Known)]) -> Self {
        let hows: HashMap<&str, Known> = files.iter().map(|(file, how)| (file.id.as_str(), *how)).collect();
        let mut ordered: Vec<&FileRow> = files.iter().map(|(file, _)| file).collect();
        ordered.sort_by_key(|file| &file.pack);
        let mut standing = Self { names, rows: Vec::new(), by_title: HashMap::new(), by_key: HashMap::new() };
        for told in told_of(packs, ordered.into_iter()).into_iter().flatten() {
            let (file, called) = (told.file, told.called());
            let Some(how) = hows.get(file.id.as_str()) else { continue };
            let at = standing.rows.len();
            match &file.title {
                Some(title) => standing.by_title.entry(title).or_default().push(at),
                None if told.extra => continue,
                None => standing.by_key.entry(called.key.clone()).or_default().push(at),
            }
            standing.rows.push((file, *how, if file.by_user { file.season } else { told.named.season }, called));
        }
        standing
    }

    pub fn of(&self, called: &Called) -> Stand<'a> {
        let titled = known(self.names, called).and_then(|title| self.by_title.get(title.as_str()));
        let loose = self.by_key.get(&called.key).into_iter().flatten().filter(|at| self.rows.get(**at).is_some_and(|(.., own)| is_same(own, called)));
        let (mut stand, mut listed) = (Stand::default(), HashSet::<u32>::new());
        for (file, how, season, _) in titled.into_iter().flatten().chain(loose).filter_map(|at| self.rows.get(*at)) {
            if *how == Known::Unwanted {
                stand.out.push(file);
                stand.seasons.extend(season);
            } else if *how == Known::Listed && file.gone_at.is_none() {
                stand.listed = true;
                listed.extend(season);
            }
        }
        stand.seasons.retain(|season| !listed.contains(season));
        stand
    }
}

#[derive(Debug, Default)]
pub struct Grouped {
    pub titles: Vec<(Title, Name)>,
    /// File and title.
    pub placed: Vec<(String, String)>,
}

/// A place for every file that has none.
pub fn group(kept: &Kept, now: i64, mut new_id: impl FnMut() -> String) -> Grouped {
    let mut grouped = Grouped::default();
    let mut names = kept.names.clone();
    for pack in told(kept) {
        let mut titles: HashMap<&str, String> = pack.iter().filter_map(|told| Some((told.file.id.as_str(), told.file.title.clone()?))).collect();
        let waits = |told: &&Told<'_>| told.file.title.is_none() && !told.file.by_user && told.file.gone_at.is_none();
        let episodes = pack.iter().filter(|told| told.named.episode.is_some() && !told.extra).count();
        let films = pack.iter().filter(|told| told.named.episode.is_none() && !told.extra).count();
        // `The Show - Special.mkv` among the episodes of a season.
        let stray = |told: &Told<'_>| told.named.episode.is_none() && told.named.year.is_none() && episodes > films && episodes > 1;
        for told in pack.iter().filter(waits).filter(|told| !told.extra && !stray(told)) {
            let called = told.called();
            let title = known(&names, &called).unwrap_or_else(|| {
                let id = new_id();
                let name = Name { key: called.key, kind: called.kind, year: called.year, title: id.clone() };
                names.push(name.clone());
                let title = Title { id: id.clone(), kind: called.kind, anime: false, anime_by_user: false, name: told.named.title.clone(), year: called.year, by_user: false, added_at: now };
                grouped.titles.push((title, name));
                id
            });
            titles.insert(&told.file.id, title.clone());
            grouped.placed.push((told.file.id.clone(), title));
        }
        // The rest goes where most of its pack is.
        let mut counts: Vec<(&String, usize)> = Vec::new();
        for title in pack.iter().filter(|told| !told.extra).filter_map(|told| titles.get(told.file.id.as_str())) {
            match counts.iter_mut().find(|(known, _)| *known == title) {
                Some((_, count)) => *count += 1,
                None => counts.push((title, 1)),
            }
        }
        let Some(most) = counts.iter().rev().max_by_key(|(_, count)| *count).map(|(title, _)| (*title).clone()) else { continue };
        grouped.placed.extend(pack.iter().filter(waits).filter(|told| !titles.contains_key(told.file.id.as_str())).map(|told| (told.file.id.clone(), most.clone())));
    }
    grouped
}

/// The title a file called so belongs to. Films are told apart by their years
/// (`Dune`, 1984 and 2021); of a show one of the two names may leave it out, as
/// long as there is only one such show.
fn known(names: &[Name], called: &Called) -> Option<String> {
    let alike = || names.iter().filter(|name| name.key == called.key && name.kind == called.kind);
    if let Some(name) = alike().find(|name| name.year == called.year) {
        return Some(name.title.clone());
    }
    if called.kind == Kind::Film || (called.year.is_some() && alike().any(|name| name.year.is_some())) {
        return None;
    }
    let titles: HashSet<&str> = alike().map(|name| name.title.as_str()).collect();
    titles.iter().next().filter(|_| titles.len() == 1).map(|title| (*title).to_owned())
}

#[cfg(test)]
mod tests {
    use super::super::repo::Pack;
    use super::*;

    fn library(packs: &[(&str, &str, &[&str])]) -> Kept {
        let mut kept = Kept::default();
        for (id, name, files) in packs {
            kept.packs.push(Pack { id: (*id).into(), name: (*name).into(), ..Pack::default() });
            kept.files.extend(files.iter().map(|listed| FileRow {
                id: format!("{id}/{listed}"),
                pack: (*id).into(),
                listed: (*listed).into(),
                path: std::path::PathBuf::new(),
                bytes: 1,
                role: PlayRole::Video,
                whole: true,
                title: None,
                by_user: false,
                season: None,
                episode: None,
                extra: false,
                added_at: 1,
                gone_at: None,
                seconds: None,
            }));
        }
        kept
    }

    fn apply(kept: &mut Kept) -> usize {
        let mut count = kept.titles.len();
        let Grouped { titles, placed } = group(kept, 1, || {
            count += 1;
            format!("t{count}")
        });
        let new = titles.len();
        for (title, name) in titles {
            kept.titles.push(title);
            kept.names.push(name);
        }
        for (id, title) in placed {
            for file in kept.files.iter_mut().filter(|file| file.id == id) {
                file.title = Some(title.clone());
            }
        }
        new
    }

    fn shown(kept: &Kept) -> Vec<String> {
        let name = |id: &Option<String>| kept.titles.iter().find(|title| Some(&title.id) == id.as_ref()).map(|title| format!("{}{}", title.name, title.year.map(|year| format!(" {year}")).unwrap_or_default()));
        kept.files.iter().map(|file| name(&file.title).unwrap_or_default()).collect()
    }

    #[test]
    fn episodes_of_two_downloads_are_one_show() {
        let mut kept = library(&[
            ("a", "The.Show.S01E01.1080p", &["The.Show.S01E01.1080p.mkv"]),
            ("b", "The Show S01E02 2160p", &["the show - S01E02.mkv"]),
            ("c", "The Show (2019) S02", &["S02E01.mkv", "S02E02.mkv", "The Show - Special.mkv", "Extras/Making of.mkv"]),
        ]);
        assert_eq!(apply(&mut kept), 1);
        assert!(shown(&kept).iter().all(|name| name == "The Show"), "{:?}", shown(&kept));
        assert_eq!(apply(&mut kept), 0, "nothing is left to do");
    }

    #[test]
    fn films_of_one_name_are_told_apart_by_their_years() {
        let mut kept = library(&[
            ("a", "Dune.1984", &["Dune.1984.mkv"]),
            ("b", "Dune.2021.1080p", &["Dune.2021.1080p.mkv"]),
            ("c", "Dune.2021.2160p", &["Dune.2021.2160p.mkv"]),
            ("d", "Dune", &["Dune.mkv"]),
        ]);
        assert_eq!(apply(&mut kept), 3);
        assert_eq!(shown(&kept), ["Dune 1984", "Dune 2021", "Dune 2021", "Dune"]);
    }

    #[test]
    fn shows_with_two_years_take_no_guess() {
        let mut kept = library(&[("a", "x", &["Show.2004.S01E01.mkv"]), ("b", "x", &["Show.2019.S01E01.mkv"]), ("c", "x", &["Show.S01E02.mkv"])]);
        assert_eq!(apply(&mut kept), 3);
        assert_eq!(shown(&kept), ["Show 2004", "Show 2019", "Show"]);
    }

    #[test]
    fn a_film_and_a_show_of_one_name_are_two() {
        let mut kept = library(&[("a", "Fargo.1996", &["Fargo.1996.mkv"]), ("b", "Fargo.S01", &["Fargo.S01E01.mkv"]), ("c", "Collection", &["One.1999.mkv", "Two.2003.mkv"])]);
        assert_eq!(apply(&mut kept), 4);
        assert_eq!(shown(&kept), ["Fargo 1996", "Fargo", "One 1999", "Two 2003"]);
    }

    #[test]
    fn a_name_somebody_gave_a_place_keeps_it() {
        let mut kept = library(&[("a", "x", &["Show.S01E01.mkv"])]);
        kept.titles.push(Title { id: "mine".into(), kind: Kind::Series, anime: true, anime_by_user: true, name: "Gösteri".into(), year: Some(2001), by_user: true, added_at: 0 });
        kept.names.push(Name { key: "show".into(), kind: Kind::Series, year: None, title: "mine".into() });
        assert_eq!(apply(&mut kept), 0);
        assert_eq!(shown(&kept), ["Gösteri 2001"]);
    }
}
