//! The library against downloads that are made up and real, tiny files.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};

use super::model::{Ask, FilePlace, Kind, PlaceTo, TitleCard, TitleFacts, TitlePage, VersionState, Why};
use super::service::{Library, Stands};
use crate::core::db::Db;
use crate::core::error::{AppError, AppResult};
use crate::core::held_folders::Hold;
use crate::core::playable::{Arrival, DownloadRef, FileRef, Listing, PlayFile, PlayFileState, PlayRole, Playable, PlayableFiles, Shelf, Supply, Wish};
use crate::core::folder_move::resolved_or_gone;
use crate::core::test_support::{junction, scratch};
use crate::modules::media::names::id_of;
use crate::modules::media::player::Place;

pub(super) type Shared<T> = Arc<Mutex<T>>;

pub(super) fn of<T>(shared: &Shared<T>) -> std::sync::MutexGuard<'_, T> {
    shared.lock().unwrap_or_else(PoisonError::into_inner)
}

struct Downloads(Shared<AppResult<Listing>>);

impl Supply for Downloads {
    fn of(&self, _: &DownloadRef) -> AppResult<Playable> {
        Err(AppError::NotFound("x".into()))
    }
    fn all(&self) -> AppResult<Listing> {
        of(&self.0).as_ref().map(Clone::clone).map_err(|_| AppError::Cancelled)
    }
    fn arrival(&self, _: &FileRef) -> AppResult<Arrival> {
        Err(AppError::Cancelled)
    }
    fn want(&self, _: Option<Wish>) {}
}

struct Player(Shared<HashMap<String, Place>>);

impl Stands for Player {
    fn places(&self, files: &[String]) -> AppResult<HashMap<String, Place>> {
        Ok(of(&self.0).iter().filter(|(id, _)| files.contains(id)).map(|(id, place)| (id.clone(), place.clone())).collect())
    }

    fn mark(&self, files: &[String], watched: bool) -> AppResult<()> {
        let mut places = of(&self.0);
        for file in files {
            if watched {
                places.entry(file.clone()).and_modify(|place| (place.finished, place.watched) = (true, true)).or_insert(Place { position: 0.0, duration: None, finished: true, watched, at: 0 });
            } else {
                places.remove(file);
            }
        }
        Ok(())
    }

    fn carry(&self, from: &str, to: &str) -> AppResult<()> {
        let mut places = of(&self.0);
        if let Some(place) = places.get(from).cloned() {
            places.entry(to.into()).or_insert(place);
        }
        Ok(())
    }
}

pub(super) struct Bench {
    pub(super) folder: PathBuf,
    pub(super) db: Db,
    pub(super) downloads: Shared<AppResult<Listing>>,
    pub(super) places: Shared<HashMap<String, Place>>,
    pub(super) films: PlayableFiles,
    pub(super) library: Library,
    /// The last look through a folder.
    pub(super) scanned: Mutex<String>,
}

impl Bench {
    pub(super) fn new() -> AppResult<Self> {
        let folder = scratch("media")?;
        let db = Db::open_in_memory()?;
        let (films, downloads, places) = (PlayableFiles::default(), Arc::new(Mutex::new(Ok(Listing { ready: true, ..Listing::default() }))), Shared::<HashMap<String, Place>>::default());
        films.answer_with(Downloads(downloads.clone()));
        let library = Library::open(db.clone(), films.clone(), Player(places.clone()), Box::new(|| 100))?;
        films.keep_with(library.clone());
        Ok(Self { folder, db, downloads, places, films, library, scanned: Mutex::default() })
    }

    /// A download with files that are there; `~` before a name: it still arrives.
    pub(super) fn downloads(&self, packs: &[(&str, &str, &[&str])]) -> AppResult<()> {
        let mut films = Vec::new();
        for (hash, name, listed) in packs {
            let mut files = Vec::new();
            for listed in *listed {
                let (state, listed) = listed.strip_prefix('~').map_or((PlayFileState::Ready, *listed), |listed| (PlayFileState::Arriving, listed));
                let path = self.folder.join(name).join(listed.replace('/', "\\"));
                std::fs::create_dir_all(path.parent().unwrap_or(&self.folder))?;
                std::fs::write(&path, b"film")?;
                let role = if Path::new(listed).extension().is_some_and(|ext| ext == "srt") { PlayRole::Subtitle } else { PlayRole::Video };
                files.push(PlayFile { listed: listed.into(), path, bytes: 4, role, state });
            }
            films.push(Playable { info_hash: (*hash).into(), name: (*name).into(), shares_folder: false, files });
        }
        *of(&self.downloads) = Ok(Listing { films, ready: true, ..Listing::default() });
        Ok(())
    }

    pub(super) async fn look(&self) {
        let missing = self.library.sync(Vec::new()).await;
        if !missing.is_empty() {
            self.library.sync(missing).await;
        }
    }

    pub(super) fn stands(&self, hash: &str, listed: &str, position: f64, watched: bool, at: i64) {
        of(&self.places).insert(id_of(hash, listed), Place { position, duration: Some(3000.0), finished: watched, watched, at });
    }

    pub(super) async fn cards(&self) -> AppResult<Vec<TitleCard>> {
        let mut cards = self.library.list().await?.titles;
        cards.sort_by(|a, b| (&a.name, a.year).cmp(&(&b.name, b.year)));
        Ok(cards)
    }

    pub(super) async fn names(&self) -> AppResult<Vec<String>> {
        Ok(self.cards().await?.iter().map(|card| format!("{}{}", card.name, card.year.map(|year| format!(" ({year})")).unwrap_or_default())).collect())
    }

    pub(super) async fn page(&self, name: &str) -> AppResult<TitlePage> {
        let card = self.cards().await?.into_iter().find(|card| card.name == name).ok_or_else(|| AppError::NotFound(name.into()))?;
        self.library.title(card.id).await
    }

    /// `S1E2`, `E28` or the file's name.
    pub(super) async fn next(&self, name: &str) -> AppResult<Option<String>> {
        let next = self.page(name).await?.card.up_next;
        Ok(next.map(|next| match (next.season, next.episode, next.absolute) {
            (Some(season), Some(episode), _) => format!("S{season}E{episode}"),
            (_, _, Some(absolute)) => format!("E{absolute}"),
            _ => next.file_id,
        }))
    }

    pub(super) fn end(self) -> AppResult<()> {
        Ok(std::fs::remove_dir_all(&self.folder)?)
    }
}

#[tokio::test]
async fn a_title_with_nothing_but_an_extra_can_still_be_reached() -> AppResult<()> {
    let bench = Bench::new()?;
    bench.downloads(&[("a", "Film.2019", &["Film.2019.mkv"])])?;
    bench.look().await;
    let page = bench.page("Film").await?;
    let (title, file) = (page.card.id, page.versions[0].file_id.clone());
    bench.library.place(file.clone(), FilePlace { to: PlaceTo::Title { id: title }, season: None, episode: None, extra: true, alike: false }).await?;
    let page = bench.page("Film").await?;
    assert_eq!((page.versions.len(), page.extras.len(), page.card.state, page.card.up_next.map(|next| next.file_id)), (0, 1, VersionState::Ready, Some(file)));
    bench.end()
}

#[tokio::test]
async fn a_film_that_was_deleted_does_not_stay_for_its_trailer() -> AppResult<()> {
    let bench = Bench::new()?;
    bench.downloads(&[("a", "Film.2019", &["Film.2019.mkv", "Extras/Trailer.mkv"])])?;
    bench.look().await;
    *of(&bench.downloads) = Ok(Listing { ready: true, ..Listing::default() });
    std::fs::remove_file(bench.folder.join("Film.2019").join("Film.2019.mkv"))?;
    bench.look().await;
    assert!(bench.names().await?.is_empty());
    bench.end()
}

#[tokio::test]
async fn a_better_copy_of_what_was_seen_was_seen_and_can_be_started_over() -> AppResult<()> {
    let bench = Bench::new()?;
    bench.downloads(&[("a", "Show.S01.1080p", &["Show.S01E01.1080p.mkv", "Show.S01E02.1080p.mkv"])])?;
    bench.look().await;
    for (listed, at) in [("Show.S01E01.1080p.mkv", 5), ("Show.S01E02.1080p.mkv", 6)] {
        bench.stands("a", listed, 2990.0, true, at);
    }
    std::fs::remove_dir_all(bench.folder.join("Show.S01.1080p"))?;
    bench.downloads(&[("b", "Show.S01.2160p", &["Show.S01E01.2160p.mkv", "Show.S01E02.2160p.mkv"])])?;
    bench.look().await;
    let page = bench.page("Show").await?;
    let files: Vec<_> = page.seasons[0].episodes.iter().flat_map(|episode| &episode.versions).collect();
    assert!(page.card.watched && files.len() == 2 && files.iter().all(|file| file.watched && file.pack == "b"));
    bench.library.mark(files.iter().map(|file| file.file_id.clone()).collect(), false).await?;
    assert!(of(&bench.places).is_empty());
    bench.stands("b", "Show.S01E01.2160p.mkv", 2990.0, true, 9);
    assert_eq!(bench.next("Show").await?.as_deref(), Some("S1E2"));
    bench.end()
}

#[tokio::test]
async fn a_deleted_copy_holds_nobody_up() -> AppResult<()> {
    let bench = Bench::new()?;
    bench.downloads(&[("a", "Show.S01.1080p", &["Show.S01E01.1080p.mkv", "Show.S01E02.1080p.mkv"])])?;
    bench.look().await;
    bench.stands("a", "Show.S01E01.1080p.mkv", 1200.0, false, 5);
    std::fs::remove_dir_all(bench.folder.join("Show.S01.1080p"))?;
    bench.downloads(&[("b", "Show.S01.2160p", &["Show.S01E01.2160p.mkv", "Show.S01E02.2160p.mkv", "Show - Last Night.mkv"])])?;
    bench.look().await;
    bench.library.mark(vec![id_of("b", "Show.S01E01.2160p.mkv")], true).await?;
    assert_eq!(bench.next("Show").await?.as_deref(), Some("S1E2"), "begun there, and seen since");
    bench.stands("a", "Show.S01E02.1080p.mkv", 2990.0, true, 6);
    assert_eq!(bench.next("Show").await?, Some(id_of("b", "Show - Last Night.mkv")), "the one that is left");
    bench.end()
}

#[tokio::test]
async fn a_file_that_holds_two_episodes_keeps_both_when_it_is_sent_elsewhere() -> AppResult<()> {
    let bench = Bench::new()?;
    bench.downloads(&[("a", "Shw.S01", &["Shw.S01E01-E02.mkv", "Shw.S01E03.mkv"])])?;
    bench.look().await;
    let page = bench.page("Shw").await?;
    let first = &page.seasons[0].episodes[0];
    let (file, two) = (first.versions[0].file_id.clone(), |page: &TitlePage| page.seasons[0].episodes[0].number_to);
    assert_eq!(two(&page), Some(2));
    bench.library.place(file.clone(), in_season(&page.card.id, Some(1), false)).await?;
    assert_eq!(two(&bench.page("Shw").await?), Some(2));
    bench.library.place(file, in_season(&page.card.id, Some(4), false)).await?;
    assert_eq!(bench.page("Shw").await?.seasons[0].episodes[1].number_to, None, "the user says it is another one");
    bench.end()
}

#[tokio::test]
async fn a_film_that_cannot_be_read_now_is_read_another_day() -> AppResult<()> {
    let bench = Bench::new()?;
    bench.downloads(&[("a", "Film.2019", &["Film.2019.mkv"])])?;
    bench.look().await;
    let path = bench.folder.join("Film.2019").join("Film.2019.mkv");
    std::fs::remove_file(&path)?;
    let seconds = || bench.db.run_blocking(|c| Ok(c.query_row("SELECT seconds FROM media_files", [], |r| r.get::<_, Option<u32>>(0))?));
    assert!(bench.library.measure().await && !bench.library.measure().await, "it is asked once");
    assert_eq!(seconds()?, None);
    // A look finds it gone, and the next one back.
    *of(&bench.downloads) = Ok(Listing { ready: true, ..Listing::default() });
    bench.library.sync(Vec::new()).await;
    std::fs::write(&path, b"film")?;
    bench.library.sync(Vec::new()).await;
    assert!(bench.library.measure().await && !bench.library.measure().await);
    assert_eq!(seconds()?, Some(0), "it was read, and says nothing");
    bench.end()
}

#[tokio::test]
async fn a_film_written_down_through_a_link_follows_too() -> AppResult<()> {
    let bench = Bench::new()?;
    bench.downloads(&[("a", "Real", &["Film/Film.2019.mkv"])])?;
    let (real, link) = (bench.folder.join("Real"), bench.folder.join("Link"));
    junction(&link, &real)?;
    if let Ok(listing) = of(&bench.downloads).as_mut() {
        for file in listing.films.iter_mut().flat_map(|film| &mut film.files) {
            file.path = link.join("Film").join("Film.2019.mkv");
        }
    }
    bench.look().await;
    *of(&bench.downloads) = Ok(Listing { ready: true, ..Listing::default() });
    bench.look().await;
    let (source, dest) = (resolved_or_gone(&real.join("Film")), bench.folder.join("Films").join("Film"));
    let spellings = bench.films.spellings(&source);
    assert_eq!(spellings, [(link.join("Film"), PathBuf::new())]);
    std::fs::create_dir_all(bench.folder.join("Films"))?;
    std::fs::rename(&source, &dest)?;
    for (stored, _) in &spellings {
        bench.films.moved(stored, &dest);
    }
    bench.look().await;
    assert_eq!(bench.names().await?, ["Film (2019)"]);
    std::fs::remove_dir(&link)?;
    bench.end()
}

fn numbers(page: &TitlePage) -> Vec<(Option<u32>, Vec<u32>)> {
    page.seasons.iter().map(|season| (season.number, season.episodes.iter().filter_map(|episode| episode.number.or(episode.absolute)).collect())).collect()
}

fn in_season(to: &str, episode: Option<u32>, alike: bool) -> FilePlace {
    FilePlace { to: PlaceTo::Title { id: to.into() }, season: Some(1), episode, extra: false, alike }
}

pub(super) fn facts(name: &str, year: Option<u32>, kind: Kind) -> TitleFacts {
    TitleFacts { name: name.into(), year, kind, anime: None }
}

#[tokio::test]
async fn episodes_from_several_downloads_are_one_page() -> AppResult<()> {
    let bench = Bench::new()?;
    bench.downloads(&[
        ("aa", "The.Show.S01E02.2160p", &["The.Show.S01E02.2160p.HDR10.mkv"]),
        ("bb", "The.Show.S01.1080p", &["The.Show.S01E01.1080p.mkv", "The.Show.S01E01.1080p.tr.srt", "The.Show.S01E02.1080p.mkv", "~The.Show.S01E10.1080p.mkv", "Extras/Making of.mkv"]),
        ("cc", "Some.Film.2019.1080p", &["Some.Film.2019.1080p.mkv"]),
    ])?;
    bench.look().await;
    assert_eq!(bench.names().await?, ["Some Film (2019)", "The Show"]);
    let page = bench.page("The Show").await?;
    assert_eq!(numbers(&page), [(Some(1), vec![1, 2, 10])]);
    assert_eq!((page.card.videos, page.card.state, page.extras.len(), page.unplaced.len()), (4, VersionState::Ready, 1, 0));
    let second = page.seasons.first().and_then(|season| season.episodes.get(1)).map(|episode| episode.versions.iter().map(|version| (version.resolution, version.hdr)).collect::<Vec<_>>());
    assert_eq!(second, Some(vec![(Some("2160p"), Some("HDR10")), (Some("1080p"), None)]), "the better one first");
    let first = page.seasons.first().and_then(|season| season.episodes.first()).and_then(|episode| episode.versions.first()).map(|version| version.subtitles.iter().map(|language| language.code.as_str()).collect::<Vec<_>>());
    assert_eq!(first, Some(vec!["tr"]));
    bench.end()
}

#[tokio::test]
async fn watching_goes_on_over_downloads() -> AppResult<()> {
    let bench = Bench::new()?;
    bench.downloads(&[("aa", "Show.S01E01", &["Show.S01E01.mkv"]), ("bb", "Show.S01E02", &["Show.S01E02.mkv"]), ("cc", "Show.S01E03", &["~Show.S01E03.mkv"]), ("dd", "Show.S00E01", &["Show.S00E01.mkv"])])?;
    bench.look().await;
    assert_eq!(bench.next("Show").await?.as_deref(), Some("S1E1"), "the specials come last");
    bench.stands("aa", "Show.S01E01.mkv", 1200.0, false, 1);
    let card = bench.page("Show").await?.card;
    assert!(card.goes_on && card.left == Some(1800.0) && card.seen_at == Some(1));
    bench.stands("aa", "Show.S01E01.mkv", 2990.0, true, 2);
    assert_eq!(bench.next("Show").await?.as_deref(), Some("S1E2"));
    bench.stands("bb", "Show.S01E02.mkv", 2990.0, true, 3);
    let card = bench.page("Show").await?.card;
    assert_eq!((bench.next("Show").await?.as_deref(), card.watched, card.goes_on, card.state), (Some("S1E3"), false, false, VersionState::Arriving), "on its way, and can be asked for");
    bench.stands("cc", "Show.S01E03.mkv", 2990.0, true, 4);
    bench.downloads(&[("aa", "Show.S01E01", &["Show.S01E01.mkv"]), ("bb", "Show.S01E02", &["Show.S01E02.mkv"]), ("cc", "Show.S01E03", &["Show.S01E03.mkv"])])?;
    bench.look().await;
    assert!(bench.page("Show").await?.card.watched, "all there is, and the special went");
    assert_eq!(bench.next("Show").await?.as_deref(), Some("S1E1"));
    bench.end()
}

#[tokio::test]
async fn a_file_without_a_place_can_be_watched_all_the_same() -> AppResult<()> {
    let bench = Bench::new()?;
    bench.downloads(&[("aa", "Show.S01", &["Show.S01E01.mkv", "Show.S01E02.mkv", "Show.S01E03.mkv", "Show - Last Night.mkv", "Show - Another.mkv"])])?;
    bench.look().await;
    assert_eq!(bench.next("Show").await?.as_deref(), Some("S1E1"));
    for episode in ["Show.S01E01.mkv", "Show.S01E02.mkv", "Show.S01E03.mkv"] {
        bench.stands("aa", episode, 2990.0, true, 1);
    }
    let another = id_of("aa", "Show - Another.mkv");
    let card = bench.page("Show").await?.card;
    assert_eq!((card.watched, card.up_next.map(|next| next.file_id)), (false, Some(another.clone())), "nothing else is left");
    bench.stands("aa", "Show - Last Night.mkv", 600.0, false, 2);
    assert_eq!(bench.next("Show").await?, Some(id_of("aa", "Show - Last Night.mkv")), "the one that was begun last");
    bench.library.mark(vec![another, id_of("aa", "Show - Last Night.mkv"), "x".into()], true).await?;
    assert_eq!((bench.page("Show").await?.card.watched, bench.next("Show").await?.as_deref()), (true, Some("S1E1")));
    bench.end()
}

#[tokio::test]
async fn somebody_says_what_they_saw_elsewhere() -> AppResult<()> {
    let bench = Bench::new()?;
    bench.downloads(&[("aa", "Show", &["Show.S01E01.mkv", "Show.S01E02.mkv", "Show.S01E03.mkv"])])?;
    bench.look().await;
    bench.library.mark(vec![id_of("aa", "Show.S01E01.mkv"), id_of("aa", "Show.S01E02.mkv")], true).await?;
    let card = bench.page("Show").await?.card;
    assert_eq!((bench.next("Show").await?.as_deref(), card.seen_at, card.watched), (Some("S1E3"), None, false), "nobody knows when");
    bench.library.mark(vec![id_of("aa", "Show.S01E01.mkv")], false).await?;
    assert_eq!(bench.next("Show").await?.as_deref(), Some("S1E3"), "one goes on from the last one seen");
    assert!(matches!(bench.library.mark(vec!["x".into()], true).await, Err(AppError::NotFound(_))));
    bench.end()
}

/// A Matroska file that says nothing but its length.
fn matroska(seconds: f64) -> Vec<u8> {
    let info = [&[0x2A, 0xD7, 0xB1, 0x83, 0x0F, 0x42, 0x40, 0x44, 0x89, 0x88][..], &(seconds * 1000.0).to_be_bytes()].concat();
    let info = [&[0x15, 0x49, 0xA9, 0x66, 0x80 | u8::try_from(info.len()).unwrap_or(0)][..], &info].concat();
    [&[0x1A, 0x45, 0xDF, 0xA3, 0x80, 0x18, 0x53, 0x80, 0x67, 0x80 | u8::try_from(info.len()).unwrap_or(0)][..], &info].concat()
}

#[tokio::test]
async fn a_film_nobody_opened_says_how_long_it_is() -> AppResult<()> {
    let bench = Bench::new()?;
    bench.downloads(&[("aa", "Film.2019", &["Film.2019.mkv"]), ("bb", "Silent.2020", &["Silent.2020.mkv"])])?;
    if let Ok(listing) = of(&bench.downloads).as_mut() {
        for file in listing.films.iter_mut().take(1).flat_map(|film| &mut film.files) {
            std::fs::write(&file.path, matroska(5400.0))?;
            file.bytes = std::fs::metadata(&file.path)?.len();
        }
    }
    bench.look().await;
    assert_eq!(bench.page("Film").await?.card.seconds, None);
    assert!(bench.library.measure().await && !bench.library.measure().await, "each is read once, also one that says nothing");
    let page = bench.page("Film").await?;
    assert_eq!((page.card.seconds, page.card.left, page.versions.first().and_then(|version| version.duration)), (Some(5400.0), Some(5400.0), Some(5400.0)));
    assert_eq!(bench.page("Silent").await?.card.seconds, None);
    bench.look().await;
    assert!(!bench.library.measure().await, "and not again after the next look");
    bench.end()
}

#[tokio::test]
async fn a_merge_can_be_undone_file_by_file() -> AppResult<()> {
    let bench = Bench::new()?;
    bench.downloads(&[("aa", "Dune", &["Dune.mkv"]), ("bb", "Dune.2021", &["Dune.2021.mkv"])])?;
    bench.look().await;
    let cards = bench.cards().await?;
    let id = |year: Option<u32>| cards.iter().find(|card| card.year == year).map(|card| card.id.clone()).unwrap_or_default();
    bench.library.merge(id(None), id(Some(2021))).await?;
    let old = FilePlace { to: PlaceTo::New { name: "Dune".into(), year: Some(1984), title: Kind::Film }, season: None, episode: None, extra: false, alike: false };
    bench.library.place(id_of("aa", "Dune.mkv"), old).await?;
    bench.look().await;
    assert_eq!(bench.names().await?, ["Dune (1984)", "Dune (2021)"]);
    bench.end()
}

#[tokio::test]
async fn the_file_that_was_begun_goes_on_and_not_the_better_one() -> AppResult<()> {
    let bench = Bench::new()?;
    bench.downloads(&[("aa", "Film.2019.1080p", &["Film.2019.1080p.mkv"]), ("bb", "Film.2019.2160p", &["Film.2019.2160p.mkv"])])?;
    bench.look().await;
    let page = bench.page("Film").await?;
    assert_eq!((bench.next("Film").await?, page.why, page.versions.len()), (Some(id_of("bb", "Film.2019.2160p.mkv")), None, 2), "both are as large");
    bench.stands("aa", "Film.2019.1080p.mkv", 900.0, false, 1);
    assert_eq!((bench.next("Film").await?, bench.page("Film").await?.why), (Some(id_of("aa", "Film.2019.1080p.mkv")), Some(Why::Begun)));
    bench.end()
}

#[tokio::test]
async fn a_film_stays_when_its_download_leaves_the_list() -> AppResult<()> {
    let bench = Bench::new()?;
    bench.downloads(&[("aa", "Show.S01", &["Show.S01E01.mkv", "~Show.S01E02.mkv", "Show.S01E01.tr.srt"])])?;
    bench.look().await;
    assert!(bench.library.held().is_empty(), "the downloads hold their own");
    assert!(matches!(bench.films.of(&DownloadRef::Hash("aa".into())), Ok(film) if film.files.iter().any(|file| file.state == PlayFileState::Checking)), "nobody can tell");
    bench.downloads(&[])?;
    bench.look().await;
    let page = bench.page("Show").await?;
    assert_eq!(numbers(&page), [(Some(1), vec![1])], "the other one never was whole");
    let played = bench.films.of(&DownloadRef::Hash("aa".into()))?;
    assert!(played.files.len() == 2 && played.files.iter().all(|file| file.state == PlayFileState::Ready), "and it can be played");
    assert_eq!(bench.library.held().iter().map(|held| (held.folder.clone(), held.hold)).collect::<Vec<_>>(), [(bench.folder.join("Show.S01"), Hold::Own)]);

    // It is moved, and followed.
    let (from, to) = (bench.folder.join("Show.S01"), bench.folder.join("Elsewhere"));
    std::fs::rename(&from, &to)?;
    bench.library.moved(Path::new(&from.to_string_lossy().to_uppercase()), &to);
    bench.look().await;
    let played = bench.films.of(&DownloadRef::Hash("aa".into()))?;
    assert!(played.files.iter().all(|file| file.path.starts_with(&to) && file.state == PlayFileState::Ready));
    assert_eq!(bench.library.held().first().map(|held| held.folder.clone()), Some(to));
    bench.end()
}

#[tokio::test]
async fn what_was_deleted_leaves_the_list_and_is_remembered() -> AppResult<()> {
    let bench = Bench::new()?;
    let packs: &[(&str, &str, &[&str])] = &[("aa", "Show.S01", &["Show.S01E01.mkv", "Show.S01E02.mkv"]), ("bb", "Film.2019", &["Film.2019.mkv"])];
    bench.downloads(packs)?;
    bench.look().await;
    let film = bench.page("Film").await?.card.id;
    bench.library.rename(film.clone(), facts("Benim Filmim", Some(2019), Kind::Film)).await?;
    bench.stands("aa", "Show.S01E01.mkv", 2990.0, true, 1);
    bench.downloads(&[])?;
    std::fs::remove_file(bench.folder.join("Show.S01").join("Show.S01E01.mkv"))?;
    std::fs::remove_dir_all(bench.folder.join("Film.2019"))?;
    let missing = bench.library.sync(Vec::new()).await;
    assert_eq!((missing.len(), bench.names().await?.len()), (2, 2), "one look is not enough");
    bench.library.sync(missing).await;
    assert_eq!(bench.names().await?, ["Show"]);
    let page = bench.page("Show").await?;
    let states: Vec<_> = page.seasons.iter().flat_map(|season| &season.episodes).flat_map(|episode| &episode.versions).map(|version| (version.state, version.watched)).collect();
    assert_eq!(states, [(VersionState::Gone, true), (VersionState::Ready, false)], "the watched one stays watched");
    assert!(matches!(bench.films.of(&DownloadRef::Hash("bb".into())), Err(AppError::NotFound(_))));
    // Downloaded again, it is what it was.
    bench.downloads(packs)?;
    bench.look().await;
    assert_eq!(bench.names().await?, ["Benim Filmim (2019)", "Show"]);
    assert_eq!(bench.page("Benim Filmim").await?.card.id, film);
    bench.end()
}

#[tokio::test]
async fn nothing_is_lost_while_the_downloads_cannot_be_read() -> AppResult<()> {
    let bench = Bench::new()?;
    bench.downloads(&[("aa", "Film.2019", &["Film.2019.mkv", "~Other.Film.2020.mkv"])])?;
    bench.look().await;
    for listing in [Err(AppError::Cancelled), Ok(Listing::default()), Ok(Listing { waiting: vec!["aa".into()], ready: true, ..Listing::default() })] {
        let read = listing.is_ok();
        *of(&bench.downloads) = listing;
        bench.look().await;
        assert_eq!(bench.names().await?, ["Film (2019)", "Other Film (2020)"]);
        let waits = bench.page("Other Film").await?;
        assert_eq!(waits.versions.first().map(|version| version.state), Some(if read { VersionState::Waiting } else { VersionState::Arriving }));
        assert_eq!(waits.card.up_next.is_none(), read);
    }
    bench.end()
}

#[tokio::test]
async fn nothing_that_runs_by_itself_changes_what_somebody_said() -> AppResult<()> {
    let bench = Bench::new()?;
    let mut packs: Vec<(&str, &str, &[&str])> = vec![("aa", "Show.S01", &["Show.S01E01.mkv", "Show.S01E02.mkv", "Show - Last Night.mkv"]), ("bb", "Dune", &["Dune.mkv"]), ("cc", "Dune.2021", &["Dune.2021.mkv"])];
    bench.downloads(&packs)?;
    bench.look().await;
    let show = bench.page("Show").await?;
    assert_eq!((show.card.ask, show.unplaced.len()), (Some(Ask::Episode), 1));
    bench.library.rename(show.card.id.clone(), TitleFacts { anime: Some(true), ..facts("  Benim   Dizim ", Some(2020), Kind::Series) }).await?;
    let placed = bench.library.place(id_of("aa", "Show - Last Night.mkv"), in_season(&show.card.id, Some(7), false)).await?;
    assert_eq!(placed, show.card.id);

    // The film without a year is its own, somebody says.
    let dune = bench.library.list().await?.titles.into_iter().find(|card| card.name == "Dune" && card.year.is_none()).ok_or(AppError::Cancelled)?;
    let page = bench.library.title(dune.id.clone()).await?;
    assert_eq!((page.card.ask, page.same_as.and_then(|other| other.year)), (Some(Ask::SameFilm), Some(2021)));
    bench.library.rename(dune.id.clone(), facts("Dune", None, Kind::Film)).await?;

    packs.extend([("dd", "Show.S01E03", &["Show.S01E03.mkv"] as &[&str]), ("ee", "Dune again", &["Dune.mkv"])]);
    for round in 0..3 {
        // Gone, back, and with what is new.
        bench.downloads(if round == 1 { &[] } else { &packs })?;
        bench.look().await;
        let page = bench.library.title(show.card.id.clone()).await?;
        assert_eq!((page.card.name.as_str(), page.card.year, page.card.anime, page.card.ask), ("Benim Dizim", Some(2020), true, None), "{round}");
        assert_eq!(numbers(&page), [(Some(1), vec![1, 2, 3, 7])], "{round}");
        let page = bench.library.title(dune.id.clone()).await?;
        assert_eq!((page.card.ask, page.versions.len()), (None, 2), "{round}: the same name goes where somebody sent it");
    }
    bench.end()
}

#[tokio::test]
async fn two_entries_become_one() -> AppResult<()> {
    let bench = Bench::new()?;
    let packs: &[(&str, &str, &[&str])] = &[("aa", "Dune", &["Dune.mkv"]), ("bb", "Dune.2021", &["Dune.2021.mkv"]), ("cc", "Cöl", &["Çöl.2021.mkv"]), ("dd", "Show", &["Show.S01E01.mkv"])];
    bench.downloads(packs)?;
    bench.look().await;
    let cards = bench.library.list().await?.titles;
    let id = |name: &str, year: Option<u32>| cards.iter().find(|card| card.name == name && card.year == year).map(|card| card.id.clone()).unwrap_or_default();
    let (bare, dune) = (id("Dune", None), id("Dune", Some(2021)));
    assert!(matches!(bench.library.merge(dune.clone(), id("Show", None)).await, Err(AppError::InvalidInput(_))), "a film is no series");
    assert!(bench.library.merge(dune.clone(), dune.clone()).await.is_err() && bench.library.merge("x".into(), dune.clone()).await.is_err());
    assert_eq!(bench.library.merge(bare, dune.clone()).await?, dune);
    assert_eq!(bench.library.rename(id("Çöl", Some(2021)), facts("DUNE", Some(2021), Kind::Film)).await?, dune, "called so already");
    bench.look().await;
    assert_eq!(bench.names().await?, ["Dune (2021)", "Show"]);
    assert_eq!(bench.page("Dune").await?.versions.len(), 3);
    for name in ["", "  ", "!?"] {
        assert!(bench.library.rename(dune.clone(), facts(name, None, Kind::Film)).await.is_err());
    }
    bench.end()
}

#[tokio::test]
async fn what_somebody_calls_an_anime_stays_one() -> AppResult<()> {
    let bench = Bench::new()?;
    bench.downloads(&[("aa", "Show", &["Show.S01E01.mkv"]), ("bb", "Shw", &["Shw.S01E02.mkv"]), ("cc", "Third", &["Third.S01E03.mkv"])])?;
    bench.look().await;
    let (show, other, third) = (bench.page("Show").await?.card, bench.page("Shw").await?.card, bench.page("Third").await?.card);
    assert!(!show.anime);
    let called = |name: &str, anime| TitleFacts { anime, ..facts(name, None, Kind::Series) };
    bench.library.rename(show.id.clone(), called("Show", Some(true))).await?;
    bench.library.rename(show.id.clone(), called("Show Again", None)).await?;
    bench.look().await;
    assert!(bench.page("Show Again").await?.card.anime, "another name says nothing of that");

    // It goes along into an entry nobody said that of, and into no other.
    assert_eq!(bench.library.merge(show.id, other.id.clone()).await?, other.id);
    assert!(bench.page("Shw").await?.card.anime);
    bench.library.rename(third.id.clone(), called("Third", Some(false))).await?;
    bench.library.merge(other.id, third.id.clone()).await?;
    bench.look().await;
    assert!(!bench.library.title(third.id).await?.card.anime, "somebody said so of this one");
    bench.end()
}

#[tokio::test]
async fn what_was_called_an_anime_goes_along_with_its_files() -> AppResult<()> {
    let bench = Bench::new()?;
    bench.downloads(&[("aa", "Shw", &["Shw.S01E01.mkv", "Shw.S01E02.mkv"]), ("bb", "Show", &["Show.S01E03.mkv"])])?;
    bench.look().await;
    let (other, show) = (bench.page("Shw").await?.card.id, bench.page("Show").await?.card.id);
    bench.library.rename(other, TitleFacts { anime: Some(true), ..facts("Shw", None, Kind::Series) }).await?;
    let fresh = FilePlace { to: PlaceTo::New { name: "Shw Film".into(), year: None, title: Kind::Film }, season: None, episode: None, extra: false, alike: false };
    let film = bench.library.place(id_of("aa", "Shw.S01E02.mkv"), fresh).await?;
    assert!(bench.library.title(film).await?.card.anime, "a title of its own, out of an anime");
    assert!(!bench.library.title(show.clone()).await?.card.anime);
    bench.library.place(id_of("aa", "Shw.S01E01.mkv"), in_season(&show, Some(1), false)).await?;
    assert!(bench.library.title(show).await?.card.anime, "all of the other one is here now");
    bench.end()
}

#[tokio::test]
async fn a_name_that_is_taken_takes_over_what_was_said_with_it() -> AppResult<()> {
    let bench = Bench::new()?;
    bench.downloads(&[("aa", "Show", &["Show.S01E01.mkv"]), ("bb", "Shw", &["Shw.S01E02.mkv"])])?;
    bench.look().await;
    let (show, other) = (bench.page("Show").await?.card.id, bench.page("Shw").await?.card.id);
    bench.library.rename(show.clone(), TitleFacts { anime: Some(false), ..facts("Show", None, Kind::Series) }).await?;
    assert_eq!(bench.library.rename(other, TitleFacts { anime: Some(true), ..facts("Show", None, Kind::Series) }).await?, show);
    assert!(bench.library.title(show).await?.card.anime, "said last");
    bench.end()
}

#[tokio::test]
async fn a_file_goes_where_it_is_sent_and_its_like_with_it() -> AppResult<()> {
    let bench = Bench::new()?;
    bench.downloads(&[("aa", "Shw.S01", &["Shw.S01E01.mkv", "Shw.S01E02.mkv"]), ("bb", "Show.S01", &["Show.S01E03.mkv"])])?;
    bench.look().await;
    let show = bench.page("Show").await?.card.id;
    let (first, third) = (id_of("aa", "Shw.S01E01.mkv"), id_of("bb", "Show.S01E03.mkv"));
    bench.library.place(first.clone(), in_season(&show, Some(1), true)).await?;
    assert_eq!(bench.names().await?, ["Show"], "the other one is empty, and gone");
    assert_eq!(numbers(&bench.page("Show").await?), [(Some(1), vec![1, 2, 3])]);
    bench.downloads(&[("cc", "Shw.S01E04", &["Shw.S01E04.mkv"])])?;
    bench.look().await;
    assert_eq!(numbers(&bench.page("Show").await?), [(Some(1), vec![1, 2, 3, 4])], "also what comes later");

    let fresh = FilePlace { to: PlaceTo::New { name: "Kamera Arkası".into(), year: Some(2020), title: Kind::Film }, season: Some(1), episode: Some(4), extra: false, alike: false };
    let film = bench.library.place(third.clone(), fresh.clone()).await?;
    assert_eq!(bench.library.place(first.clone(), fresh).await?, film, "there is such a film now");
    let page = bench.library.title(film).await?;
    assert_eq!((page.card.kind, page.versions.len(), page.card.up_next.and_then(|next| next.episode)), (Kind::Film, 2, None));
    let extra = FilePlace { extra: true, ..in_season(&show, None, false) };
    bench.library.place(third, extra).await?;
    assert_eq!(bench.library.title(show.clone()).await?.extras.len(), 1);
    assert!(bench.library.place("x".into(), in_season(&show, None, false)).await.is_err());
    assert!(bench.library.place(first, in_season(&show, Some(10_000), false)).await.is_err());
    bench.end()
}

#[tokio::test]
async fn opening_it_again_knows_what_there_was() -> AppResult<()> {
    let bench = Bench::new()?;
    bench.downloads(&[("aa", "Ad", &["[Grp] Ad - 28v2 [1080p].mkv", "[Grp] Ad - 29 [1080p].mkv"])])?;
    bench.look().await;
    bench.downloads(&[])?;
    bench.look().await;
    let again = Library::open(bench.db.clone(), bench.films.clone(), Player(Shared::default()), Box::new(|| 200))?;
    assert_eq!(again.held().len(), 1, "before the first look");
    let list = again.list().await?;
    assert!(!list.ready && list.titles.iter().all(|card| card.up_next.is_some()), "it can be watched before the downloads are read");
    let page = again.title(list.titles.first().map(|card| card.id.clone()).unwrap_or_default()).await?;
    assert_eq!(numbers(&page), [(None, vec![28, 29])]);
    assert!(again.path_of(id_of("aa", "[Grp] Ad - 29 [1080p].mkv")).await?.is_file() && again.path_of("x".into()).await.is_err());
    bench.end()
}
