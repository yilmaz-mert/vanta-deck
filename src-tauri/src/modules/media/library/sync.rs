//! What the downloads hold now against what the library knows. Pure but for
//! the looks at files, which are handed in.
//!
//! - A download that left the list: its whole files stay in the library, as
//!   files on the disk. Those that never were whole go at once: the engine
//!   gives a file its full length at the start, so their size says nothing.
//! - Nothing goes because nobody could tell: not before the list of downloads
//!   was read, not while a download waits to be loaded, and not while the
//!   drive of a file is away.
//! - A file that is not there counts as gone only once two looks agree, and is
//!   looked at (`Checking`) until then. Another length makes it another film
//!   (somebody took a sound track out of it): how long it runs is read again.
//! - A film that comes once more, into another folder, does not take the place
//!   of the whole one until it is whole itself: that download may be dropped.

use std::collections::{HashMap, HashSet};
use std::path::Path;

use super::model::VersionState;
use super::repo::{FileRow, Kept, Pack};
use crate::core::playable::{Listing, PlayFileState};
use crate::modules::media::names::id_of;

/// How the packs are called that were in no download.
pub const FOUND: &str = "disk:";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Look {
    There,
    /// There, and this long now.
    Other(u64),
    Gone,
    /// Its drive is not connected.
    Away,
}

#[derive(Debug, Default)]
pub struct Changes {
    /// Only what differs from what is known.
    pub packs: Vec<Pack>,
    pub files: Vec<FileRow>,
    /// Not there at this look, which was the first.
    pub missing: Vec<String>,
    /// How every file is now, by its id; gone ones are left out.
    pub states: HashMap<String, VersionState>,
}

/// `missing`: what was not there at the last look.
pub fn plan(kept: &Kept, listing: &Listing, missing: &HashSet<String>, look: &dyn Fn(&Path, u64) -> Look, now: i64) -> Changes {
    let mut plan = Plan { changes: Changes::default(), known: kept.files.iter().map(|file| (file.id.as_str(), file)).collect(), missing, now };
    let packs: HashMap<&str, &Pack> = kept.packs.iter().map(|pack| (pack.id.as_str(), pack)).collect();
    let mut of_pack: HashMap<&str, Vec<&FileRow>> = HashMap::new();
    for file in &kept.files {
        of_pack.entry(&file.pack).or_default().push(file);
    }

    for film in &listing.films {
        let pack = Pack { id: film.info_hash.clone(), name: film.name.clone(), ..Pack::default() };
        if packs.get(pack.id.as_str()) != Some(&&pack) {
            plan.changes.packs.push(pack);
        }
        let mut listed = HashSet::new();
        for file in &film.files {
            let id = id_of(&film.info_hash, &file.listed);
            listed.insert(id.clone());
            let old = plan.known.get(id.as_str()).copied();
            let mut row = FileRow {
                id,
                pack: film.info_hash.clone(),
                listed: file.listed.clone(),
                path: file.path.clone(),
                bytes: file.bytes,
                role: file.role,
                whole: true,
                gone_at: None,
                ..old.cloned().unwrap_or(FileRow { added_at: now, ..FileRow::default() })
            };
            row.seconds = row.seconds.filter(|_| old.is_some_and(|old| old.bytes == file.bytes));
            let comes = match file.state {
                PlayFileState::Arriving => Some(VersionState::Arriving),
                PlayFileState::Checking => Some(VersionState::Checking),
                PlayFileState::Ready | PlayFileState::Missing => None,
            };
            if let (Some(state), Some(old)) = (comes, old.filter(|old| old.whole && old.gone_at.is_none() && old.path != file.path))
                && matches!(look(&old.path, old.bytes), Look::There | Look::Other(_))
            {
                plan.is(old.clone(), state);
                continue;
            }
            match file.state {
                PlayFileState::Ready => plan.is(row, VersionState::Ready),
                PlayFileState::Arriving => {
                    row.whole = false;
                    plan.is(row, VersionState::Arriving);
                }
                PlayFileState::Checking => {
                    row.whole = old.is_some_and(|old| old.whole);
                    plan.is(row, VersionState::Checking);
                }
                PlayFileState::Missing => match look(&file.path, file.bytes) {
                    Look::There => plan.is(row, VersionState::Ready),
                    Look::Other(bytes) => {
                        let seconds = old.filter(|old| old.bytes == bytes).and_then(|old| old.seconds);
                        plan.is(FileRow { bytes, seconds, ..row }, VersionState::Ready);
                    }
                    Look::Away => plan.is(row, VersionState::Away),
                    // It went before the library knew it.
                    Look::Gone if old.is_none() => {}
                    Look::Gone => {
                        row.gone_at = old.and_then(|old| old.gone_at);
                        plan.is_missing(row);
                    }
                },
            }
        }
        // What the download does not offer any more: the user left it out, for example.
        for file in of_pack.get(film.info_hash.as_str()).into_iter().flatten().filter(|file| !listed.contains(&file.id)) {
            plan.on_disk(file, look);
        }
    }

    // One place is one film: a download's own row comes before one that was found.
    let mut places: HashSet<String> = listing.films.iter().flat_map(|film| &film.files).map(|file| place_of(&file.path)).collect();
    let mut live = places.clone();
    live.extend(kept.files.iter().filter(|file| file.gone_at.is_none()).map(|file| place_of(&file.path)));
    let mut left: Vec<&Pack> = kept.packs.iter().filter(|pack| !listing.films.iter().any(|film| film.info_hash == pack.id)).collect();
    left.sort_by_key(|pack| pack.id.starts_with(FOUND));
    for pack in left {
        let files = of_pack.get(pack.id.as_str()).map(Vec::as_slice).unwrap_or_default();
        if !listing.ready || listing.waiting.contains(&pack.id) {
            for file in files.iter().filter(|file| file.gone_at.is_none()) {
                let state = if !file.whole {
                    VersionState::Waiting
                } else {
                    match look(&file.path, file.bytes) {
                        Look::There | Look::Other(_) => VersionState::Ready,
                        Look::Away => VersionState::Away,
                        Look::Gone => VersionState::Checking,
                    }
                };
                plan.changes.states.insert(file.id.clone(), state);
            }
            continue;
        }
        if !pack.on_disk {
            plan.changes.packs.push(Pack { on_disk: true, ..pack.clone() });
        }
        for file in files {
            let place = place_of(&file.path);
            if file.gone_at.is_none() {
                if !places.insert(place) {
                    plan.put(FileRow { gone_at: Some(now), ..(*file).clone() });
                    continue;
                }
            } else if live.contains(&place) {
                // One that went before does not come back to a place another one has.
                continue;
            }
            plan.on_disk(file, look);
        }
    }
    plan.changes
}

fn place_of(path: &Path) -> String {
    path.to_string_lossy().to_lowercase()
}

struct Plan<'a> {
    changes: Changes,
    known: HashMap<&'a str, &'a FileRow>,
    missing: &'a HashSet<String>,
    now: i64,
}

impl Plan<'_> {
    fn put(&mut self, row: FileRow) {
        if self.known.get(row.id.as_str()).is_none_or(|old| **old != row) {
            self.changes.files.push(row);
        }
    }

    fn is(&mut self, row: FileRow, state: VersionState) {
        self.changes.states.insert(row.id.clone(), state);
        self.put(row);
    }

    fn is_missing(&mut self, mut row: FileRow) {
        if row.gone_at.is_none() && !self.missing.contains(&row.id) {
            self.changes.missing.push(row.id.clone());
            self.is(row, VersionState::Checking);
            return;
        }
        row.gone_at = row.gone_at.or(Some(self.now));
        self.put(row);
    }

    /// A file that is in no download any more.
    fn on_disk(&mut self, file: &FileRow, look: &dyn Fn(&Path, u64) -> Look) {
        let row = file.clone();
        if !file.whole {
            self.put(FileRow { gone_at: file.gone_at.or(Some(self.now)), ..row });
            return;
        }
        match look(&file.path, file.bytes) {
            Look::There => self.is(FileRow { gone_at: None, ..row }, VersionState::Ready),
            Look::Other(bytes) => self.is(FileRow { gone_at: None, bytes, seconds: None, ..row }, VersionState::Ready),
            Look::Away if file.gone_at.is_none() => self.is(row, VersionState::Away),
            Look::Away => {}
            Look::Gone => self.is_missing(row),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::playable::{PlayFile, PlayRole, Playable};

    fn film(hash: &str, files: &[(&str, PlayFileState)]) -> Playable {
        let files = files.iter().map(|(listed, state)| PlayFile { listed: (*listed).into(), path: Path::new(r"Q:\Films").join(listed), bytes: 9, role: PlayRole::Video, state: *state });
        Playable { info_hash: hash.into(), name: "A Film".into(), shares_folder: false, files: files.collect() }
    }

    fn listing(films: Vec<Playable>) -> Listing {
        Listing { films, ready: true, ..Listing::default() }
    }

    /// The library after `changes`.
    fn after(kept: &Kept, changes: &Changes) -> Kept {
        let mut files: Vec<FileRow> = kept.files.iter().filter(|old| !changes.files.iter().any(|new| new.id == old.id)).cloned().collect();
        files.extend(changes.files.iter().cloned());
        let mut packs: Vec<Pack> = kept.packs.iter().filter(|old| !changes.packs.iter().any(|new| new.id == old.id)).cloned().collect();
        packs.extend(changes.packs.iter().cloned());
        Kept { files, packs, ..Kept::default() }
    }

    const THERE: &dyn Fn(&Path, u64) -> Look = &|_, _| Look::There;
    const GONE: &dyn Fn(&Path, u64) -> Look = &|_, _| Look::Gone;
    const AWAY: &dyn Fn(&Path, u64) -> Look = &|_, _| Look::Away;

    fn first() -> Kept {
        let listing = listing(vec![film("ab", &[("a.mkv", PlayFileState::Ready), ("b.mkv", PlayFileState::Arriving)])]);
        after(&Kept::default(), &plan(&Kept::default(), &listing, &HashSet::new(), THERE, 5))
    }

    fn gone(kept: &Kept) -> Vec<(String, bool)> {
        let mut gone: Vec<_> = kept.files.iter().map(|file| (file.listed.clone(), file.gone_at.is_some())).collect();
        gone.sort();
        gone
    }

    #[test]
    fn a_download_that_left_keeps_what_was_whole() {
        let kept = first();
        let changes = plan(&kept, &listing(Vec::new()), &HashSet::new(), THERE, 9);
        let now = after(&kept, &changes);
        assert_eq!(gone(&now), [("a.mkv".into(), false), ("b.mkv".into(), true)], "the other has its length, and nothing in it");
        assert!(now.packs.iter().all(|pack| pack.on_disk));
        let back = plan(&now, &listing(vec![film("ab", &[("a.mkv", PlayFileState::Checking), ("b.mkv", PlayFileState::Arriving)])]), &HashSet::new(), THERE, 12);
        let back = after(&now, &back);
        assert_eq!(gone(&back), [("a.mkv".into(), false), ("b.mkv".into(), false)]);
        assert!(back.packs.iter().all(|pack| !pack.on_disk) && back.files.iter().all(|file| file.added_at == 5), "the same files as before");
        assert!(back.files.iter().find(|file| file.listed == "a.mkv").is_some_and(|file| file.whole), "nobody can tell now: as before");
    }

    #[test]
    fn nothing_goes_while_nobody_can_tell() {
        let kept = first();
        let waiting = Listing { waiting: vec!["ab".into()], ready: true, ..Listing::default() };
        for (name, listing) in [("not read", Listing::default()), ("not loaded", waiting)] {
            let changes = plan(&kept, &listing, &HashSet::new(), GONE, 9);
            assert!(changes.files.is_empty() && changes.packs.is_empty() && changes.missing.is_empty(), "{name}");
            let mut states: Vec<_> = changes.states.values().map(|state| format!("{state:?}")).collect();
            states.sort();
            assert_eq!(states, ["Checking", "Waiting"], "{name}: no word of a drive that is there");
        }
        let on_disk = after(&kept, &plan(&kept, &listing(Vec::new()), &HashSet::new(), THERE, 9));
        let changes = plan(&on_disk, &listing(Vec::new()), &HashSet::new(), AWAY, 10);
        assert!(changes.files.is_empty() && changes.missing.is_empty());
        assert_eq!(changes.states.values().collect::<Vec<_>>(), [&VersionState::Away]);
    }

    #[test]
    fn a_file_is_gone_after_two_looks_and_comes_back() {
        let kept = first();
        let kept = after(&kept, &plan(&kept, &listing(Vec::new()), &HashSet::new(), THERE, 9));
        let once = plan(&kept, &listing(Vec::new()), &HashSet::new(), GONE, 10);
        assert!(once.files.is_empty() && once.missing.len() == 1);
        assert_eq!(once.states.values().collect::<Vec<_>>(), [&VersionState::Checking]);
        let twice = plan(&kept, &listing(Vec::new()), &once.missing.into_iter().collect(), GONE, 12);
        assert!(twice.states.is_empty());
        let now = after(&kept, &twice);
        assert_eq!(now.files.iter().find(|file| file.listed == "a.mkv").and_then(|file| file.gone_at), Some(12));
        let again = plan(&now, &listing(Vec::new()), &HashSet::new(), GONE, 20);
        assert!(again.files.is_empty() && again.missing.is_empty(), "it is known to be gone");
        let back = after(&now, &plan(&now, &listing(Vec::new()), &HashSet::new(), THERE, 30));
        assert_eq!(gone(&back), [("a.mkv".into(), false), ("b.mkv".into(), true)]);
    }

    #[test]
    fn a_finished_download_without_its_files_brings_nothing() {
        let listed = listing(vec![film("ab", &[("a.mkv", PlayFileState::Missing)])]);
        assert!(plan(&Kept::default(), &listed, &HashSet::new(), GONE, 1).files.is_empty());
        let away = plan(&Kept::default(), &listed, &HashSet::new(), AWAY, 1);
        assert_eq!((away.files.len(), away.states.values().next()), (1, Some(&VersionState::Away)));
        let kept = after(&Kept::default(), &away);
        assert!(plan(&kept, &listed, &HashSet::new(), AWAY, 2).files.is_empty(), "nothing is written that is known");
    }

    #[test]
    fn a_film_that_was_changed_is_still_there() {
        let kept = first();
        let changed: &dyn Fn(&Path, u64) -> Look = &|_, bytes| if bytes == 7 { Look::There } else { Look::Other(7) };
        let mut kept = after(&kept, &plan(&kept, &listing(Vec::new()), &HashSet::new(), THERE, 9));
        for file in &mut kept.files {
            file.seconds = Some(60);
        }
        let changes = plan(&kept, &listing(Vec::new()), &HashSet::new(), changed, 10);
        assert_eq!(changes.states.values().collect::<Vec<_>>(), [&VersionState::Ready]);
        assert_eq!(changes.files.iter().map(|file| (file.bytes, file.seconds)).collect::<Vec<_>>(), [(7, None)]);
        assert!(plan(&after(&kept, &changes), &listing(Vec::new()), &HashSet::new(), changed, 11).files.is_empty());
    }

    #[test]
    fn one_that_comes_again_elsewhere_does_not_take_the_old_ones_place() {
        let kept = first();
        let kept = after(&kept, &plan(&kept, &listing(Vec::new()), &HashSet::new(), THERE, 9));
        let elsewhere = |state| Playable { files: film("ab", &[("a.mkv", state)]).files.into_iter().map(|file| PlayFile { path: r"R:\a.mkv".into(), ..file }).collect(), ..film("ab", &[]) };
        let again = plan(&kept, &listing(vec![elsewhere(PlayFileState::Arriving)]), &HashSet::new(), THERE, 10);
        assert_eq!(again.states.values().filter(|state| **state == VersionState::Arriving).count(), 1);
        let during = after(&kept, &again);
        let dropped = after(&during, &plan(&during, &listing(Vec::new()), &HashSet::new(), THERE, 11));
        assert!(dropped.files.iter().any(|file| file.path == Path::new(r"Q:\Films\a.mkv") && file.whole && file.gone_at.is_none()), "that download was dropped");
        let whole = after(&during, &plan(&during, &listing(vec![elsewhere(PlayFileState::Ready)]), &HashSet::new(), THERE, 12));
        assert!(whole.files.iter().any(|file| file.path == Path::new(r"R:\a.mkv")));
        let lost = after(&kept, &plan(&kept, &listing(vec![elsewhere(PlayFileState::Arriving)]), &HashSet::new(), GONE, 10));
        assert!(lost.files.iter().any(|file| file.path == Path::new(r"R:\a.mkv") && !file.whole), "the old one is not there");
    }

    #[test]
    fn one_place_is_one_film() {
        let mut kept = first();
        kept.packs.push(Pack { id: format!("{FOUND}x"), on_disk: true, name: "A Film".into(), ..Pack::default() });
        kept.files.push(FileRow { id: "f".into(), pack: format!("{FOUND}x"), listed: "a.mkv".into(), path: r"q:\films\A.mkv".into(), bytes: 9, whole: true, added_at: 1, ..FileRow::default() });
        let here = listing(vec![film("ab", &[("a.mkv", PlayFileState::Ready), ("b.mkv", PlayFileState::Ready)])]);
        let now = after(&kept, &plan(&kept, &here, &HashSet::new(), THERE, 9));
        let gone_at = |kept: &Kept, id: &str| kept.files.iter().find(|file| file.id == id).and_then(|file| file.gone_at);
        assert_eq!(gone_at(&now, "f"), Some(9), "the download's own row stays");
        let now = after(&now, &plan(&now, &listing(Vec::new()), &HashSet::new(), THERE, 12));
        assert!(gone_at(&now, "f").is_some() && gone_at(&now, &id_of("ab", "a.mkv")).is_none(), "also without the download");
        assert!(plan(&now, &listing(Vec::new()), &HashSet::new(), THERE, 13).files.is_empty());
    }

    #[test]
    fn what_was_decided_goes_along_untouched() {
        let mut kept = first();
        for file in &mut kept.files {
            (file.title, file.by_user, file.season, file.episode, file.seconds) = (Some("t".into()), true, Some(2), Some(3), Some(60));
        }
        let moved = Playable { files: film("ab", &[("a.mkv", PlayFileState::Ready)]).files.into_iter().map(|file| PlayFile { path: r"R:\a.mkv".into(), ..file }).collect(), ..film("ab", &[]) };
        let now = plan(&kept, &listing(vec![moved]), &HashSet::new(), THERE, 9);
        assert!(now.files.iter().all(|file| file.by_user && file.episode == Some(3)) && now.files.iter().any(|file| file.path == Path::new(r"R:\a.mkv") && file.seconds == Some(60)));
        let longer = Playable { files: film("ab", &[("a.mkv", PlayFileState::Ready)]).files.into_iter().map(|file| PlayFile { bytes: 10, ..file }).collect(), ..film("ab", &[]) };
        let now = plan(&kept, &listing(vec![longer]), &HashSet::new(), THERE, 9);
        assert!(now.files.iter().any(|file| file.listed == "a.mkv" && file.by_user && file.seconds.is_none()), "another film of the same name");
    }
}
