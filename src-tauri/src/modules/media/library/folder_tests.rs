//! Folders against the library: made-up trees of tiny files.

use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, PoisonError};

use super::model::{Kind, MediaScan, ScanGroup, TitleFacts};
use super::scan::walk;
use super::tests::{Bench, facts, of};
use crate::core::error::{AppError, AppResult};
use crate::core::held_folders::Hold;
use crate::core::playable::{DownloadRef, Listing, PlayFile, PlayFileState, PlayRole, Playable, Shelf};
use crate::core::test_support::{junction, scratch};
use crate::modules::media::names::name_of;
use crate::modules::media::player::episodes;

/// Files in `folder`, each of another length.
fn put(folder: &Path, files: &[&str]) -> AppResult<()> {
    for (at, file) in files.iter().enumerate() {
        let path = folder.join(file.replace('/', "\\"));
        std::fs::create_dir_all(path.parent().unwrap_or(folder))?;
        std::fs::write(path, vec![1; 100 + at])?;
    }
    Ok(())
}

fn shown(scan: &MediaScan) -> Vec<String> {
    let line = |group: &ScanGroup| format!("{}{} {} {}", group.name, group.year.map(|year| format!(" ({year})")).unwrap_or_default(), group.videos, if group.sure { if group.unwanted { "unwanted" } else { "sure" } } else { "?" });
    let mut lines: Vec<String> = scan.groups.iter().map(line).collect();
    lines.sort();
    lines
}

impl Bench {
    async fn scan(&self, folder: &Path) -> AppResult<MediaScan> {
        let token = uuid::Uuid::new_v4().to_string();
        self.scanned.lock().unwrap_or_else(PoisonError::into_inner).clone_from(&token);
        self.library.scan(folder.to_string_lossy().into_owned(), token, |_| ()).await
    }

    /// Adds what is called like a film or is named here.
    async fn add(&self, folder: &Path, also: &[&str], without: &[&str]) -> AppResult<()> {
        let scan = self.scan(folder).await?;
        let chosen = scan.groups.iter().filter(|group| (group.sure || also.contains(&group.name.as_str())) && !without.contains(&group.name.as_str())).map(|group| group.id).collect();
        self.library.add_found(scan.token, chosen, scan.anime).await?;
        self.look().await;
        Ok(())
    }

    /// Says of a folder whether what lies in it is anime, and takes nothing new in.
    async fn say_anime(&self, folder: &Path, anime: bool) -> AppResult<()> {
        let token = self.scan(folder).await?.token;
        self.library.add_found(token, vec![], anime).await?;
        self.look().await;
        Ok(())
    }

    async fn anime(&self) -> AppResult<Vec<String>> {
        let titles = self.library.list().await?.titles;
        let mut names: Vec<String> = titles.into_iter().filter(|card| card.anime).map(|card| card.name).collect();
        names.sort();
        Ok(names)
    }

    fn close(&self) {
        self.library.cancel_scan(&self.scanned.lock().unwrap_or_else(PoisonError::into_inner));
    }

    /// The page is opened.
    async fn visit(&self) {
        // No window is open beside it.
        self.close();
        self.library.visit();
        self.look().await;
        if self.library.is_to_read() {
            self.library.read_folders().await;
            self.look().await;
        }
    }

    /// The folders are read, however long the last time is ago.
    async fn read_again(&self) {
        self.library.read_folders().await;
        self.look().await;
    }

    fn film_folder(&self, folder: &Path) {
        *of(&self.downloads) = Ok(Listing { ready: true, film_folder: Some(folder.to_path_buf()), ..Listing::default() });
    }

    /// The subtitles the player would get for a film, by their names.
    async fn subtitles(&self, name: &str) -> AppResult<Vec<String>> {
        let next = self.page(name).await?.card.up_next.ok_or(AppError::Cancelled)?;
        let pack = self.films.of(&DownloadRef::Hash(next.pack))?;
        let videos = episodes::videos(&pack);
        let video = videos.iter().find(|video| video.id == next.file_id).ok_or(AppError::Cancelled)?;
        let beside = crate::modules::media::player::beside(&video.file.path, &pack);
        let mut found: Vec<String> = episodes::subtitles(video, &videos, &pack.files, &beside).into_iter().map(|side| side.path.file_name().unwrap_or_default().to_string_lossy().into_owned()).collect();
        found.sort();
        Ok(found)
    }
}

#[tokio::test]
async fn nothing_of_a_folder_is_written_down_before_it_is_added() -> AppResult<()> {
    let bench = Bench::new()?;
    let films = bench.folder.join("Films");
    put(&films, &["Dune (2021)/Dune.2021.1080p.mkv", "Dune (2021)/tr.srt", "Show/Season 1/Show.S01E01.mkv", "Show/Season 1/Show.S01E02.mkv", "Show/Season 2/Show.S02E01.mkv", "Holiday.mp4", "notes.txt"])?;
    bench.look().await;
    let scan = bench.scan(&films).await?;
    assert_eq!(shown(&scan), ["Dune (2021) 1 sure", "Holiday 1 ?", "Show 3 sure"]);
    assert_eq!((scan.known, scan.reads, scan.cut, scan.discs), (0, false, false, 0));
    assert!(scan.groups.iter().any(|group| group.name == "Show" && group.folder == "Show" && group.kind == Kind::Series));
    bench.look().await;
    assert!(bench.names().await?.is_empty() && bench.library.roots().await?.is_empty() && bench.library.held().is_empty());

    let chosen = scan.groups.iter().filter(|group| group.sure).map(|group| group.id).collect();
    let added = bench.library.add_found(scan.token.clone(), chosen, false).await?;
    assert_eq!((added.titles, added.files), (2, 4));
    assert!(matches!(bench.library.add_found(scan.token, vec![0], false).await, Err(AppError::NotFound(_))), "only once");
    bench.look().await;
    assert_eq!(bench.names().await?, ["Dune (2021)", "Show"]);
    assert_eq!((bench.next("Show").await?.as_deref(), bench.subtitles("Dune").await?), (Some("S1E1"), vec!["tr.srt".into()]), "its folder is its own");
    let roots = bench.library.roots().await?;
    assert_eq!(roots.iter().map(|root| (root.id.is_some(), root.unknown, root.missing)).collect::<Vec<_>>(), [(true, Some(1), false)]);
    assert!(bench.library.held().iter().any(|held| held.folder == films && held.hold == Hold::Shared));
    assert!(bench.library.held().iter().any(|held| held.folder == films.join("Show").join("Season 1").join("Show.S01E01.mkv") && held.hold == Hold::Own), "each film for itself: the folder may be a game's");

    let again = bench.scan(&films).await?;
    assert_eq!((shown(&again), again.known, again.reads), (vec!["Holiday 1 ?".into()], 4, true));
    bench.add(&films, &["Holiday"], &[]).await?;
    assert_eq!(bench.names().await?, ["Dune (2021)", "Holiday", "Show"]);
    assert_eq!(bench.library.roots().await?.len(), 1, "it was read already");
    bench.end()
}

#[tokio::test]
async fn the_film_folder_is_read_by_itself_once_the_page_is_opened() -> AppResult<()> {
    let bench = Bench::new()?;
    let films = bench.folder.join("Films");
    put(&films, &["Dune.2021.mkv", "Holiday.mp4"])?;
    bench.film_folder(&films);
    bench.look().await;
    assert!(!bench.library.is_to_read() && bench.names().await?.is_empty(), "nobody looks at the page");
    bench.visit().await;
    assert_eq!(bench.names().await?, ["Dune (2021)"]);
    let roots = bench.library.roots().await?;
    assert_eq!(roots.iter().map(|root| (root.id, root.unknown)).collect::<Vec<_>>(), [(None, Some(1))]);
    put(&films, &["Dune.2021.mkv", "Other.2020.mkv"])?;
    bench.visit().await;
    assert_eq!(bench.names().await?, ["Dune (2021)"], "not with every step back to the page");
    bench.end()
}

#[tokio::test]
async fn nothing_is_read_before_the_downloads_are_known() -> AppResult<()> {
    let bench = Bench::new()?;
    let films = bench.folder.join("Films");
    put(&films, &["Dune.2021.mkv"])?;
    *of(&bench.downloads) = Ok(Listing { film_folder: Some(films.clone()), ..Listing::default() });
    bench.visit().await;
    assert!(bench.names().await?.is_empty());
    assert_eq!(bench.scan(&films).await.err().and_then(|err| err.code()).map(|code| code.code).as_deref(), Some("media.notReady"));
    bench.film_folder(&films);
    bench.visit().await;
    assert_eq!(bench.names().await?, ["Dune (2021)"]);
    bench.end()
}

#[tokio::test]
async fn what_is_a_downloads_is_not_found() -> AppResult<()> {
    let bench = Bench::new()?;
    let films = bench.folder.join("Films");
    put(&films, &["Dune.2021/Dune.2021.mkv", "Half.2020/Half.2020.mkv", "Own.2019/Own.2019.mkv"])?;
    let path = films.join("Dune.2021").join("Dune.2021.mkv");
    let dune = Playable { info_hash: "aa".into(), name: "Dune.2021".into(), shares_folder: false, files: vec![PlayFile { listed: "Dune.2021.mkv".into(), path, bytes: 100, role: PlayRole::Video, state: PlayFileState::Ready }] };
    let taken = vec![films.join("Dune.2021"), films.join("HALF.2020")];
    *of(&bench.downloads) = Ok(Listing { films: vec![dune], ready: true, film_folder: Some(films.clone()), taken: taken.clone(), ..Listing::default() });
    bench.visit().await;
    assert_eq!(bench.names().await?, ["Dune (2021)", "Own (2019)"], "the half one has its full length, and nothing in it");
    let inside = bench.scan(&films.join("Dune.2021")).await?;
    assert_eq!((inside.groups.len(), inside.known), (0, 1));
    // The download leaves the list: its file is known.
    bench.film_folder(&films);
    bench.look().await;
    let scan = bench.scan(&films).await?;
    assert_eq!((shown(&scan), scan.known), (vec!["Half (2020) 1 sure".into()], 2));
    bench.end()
}

#[tokio::test]
async fn what_was_not_wanted_stays_out_and_what_is_new_of_a_show_comes() -> AppResult<()> {
    let bench = Bench::new()?;
    let films = bench.folder.join("Films");
    put(&films, &["Dune.2021.mkv", "Party.2019.mkv", "Show/Show.S01E01.mkv"])?;
    bench.add(&films, &[], &["Party"]).await?;
    assert_eq!(bench.names().await?, ["Dune (2021)", "Show"]);
    put(&films, &["Show/x", "Show/Show.S01E02.mkv", "New.2022.mkv"])?;
    bench.visit().await;
    assert_eq!(bench.names().await?, ["Dune (2021)", "New (2022)", "Show"]);
    let show = bench.page("Show").await?;
    let packs: Vec<&str> = show.seasons.iter().flat_map(|season| &season.episodes).flat_map(|episode| &episode.versions).map(|version| version.pack.as_str()).collect();
    assert!(matches!(packs.as_slice(), [a, b] if a == b), "the player goes on to the next one");
    let scan = bench.scan(&films).await?;
    assert_eq!(shown(&scan), ["Party (2019) 1 unwanted"]);
    bench.add(&films, &[], &[]).await?;
    assert!(bench.names().await?.contains(&"Party (2019)".into()));
    bench.end()
}

#[tokio::test]
async fn a_folder_that_was_taken_off_the_list_comes_back_as_it_was() -> AppResult<()> {
    let bench = Bench::new()?;
    let films = bench.folder.join("Films");
    put(&films, &["Dune.2021.mkv", "Show/Show.S01E01.mkv"])?;
    bench.add(&films, &[], &[]).await?;
    let (dune, file) = { let page = bench.page("Dune").await?; (page.card.id, page.versions[0].file_id.clone()) };
    bench.library.rename(dune.clone(), facts("Çöl", Some(2021), Kind::Film)).await?;
    let id = bench.library.roots().await?.first().and_then(|root| root.id).ok_or(AppError::Cancelled)?;
    bench.library.remove_root(id).await?;
    bench.look().await;
    assert!(bench.names().await?.is_empty() && bench.library.roots().await?.is_empty() && bench.library.held().is_empty());
    assert!(films.join("Dune.2021.mkv").is_file(), "nothing is deleted");
    bench.add(&films, &[], &[]).await?;
    assert_eq!(bench.names().await?, ["Show", "Çöl (2021)"]);
    let page = bench.page("Çöl").await?;
    assert_eq!((page.card.id, page.versions[0].file_id.clone()), (dune, file), "its place hangs on it");
    assert!(bench.library.remove_root(99).await.is_err());
    bench.end()
}

#[tokio::test]
async fn a_folder_inside_another_is_part_of_it() -> AppResult<()> {
    let bench = Bench::new()?;
    let (outer, inner) = (bench.folder.join("All"), bench.folder.join("All").join("Films"));
    put(&inner, &["Dune.2021.mkv"])?;
    put(&outer, &["a", "Other.2020.mkv"])?;
    bench.add(&inner, &[], &[]).await?;
    bench.add(&outer, &[], &[]).await?;
    let roots = bench.library.roots().await?;
    assert_eq!(roots.iter().map(|root| root.path.clone()).collect::<Vec<_>>(), [outer.to_string_lossy()]);
    assert!(bench.scan(&inner).await?.reads);
    bench.library.remove_root(roots.first().and_then(|root| root.id).unwrap_or_default()).await?;
    bench.look().await;
    assert!(bench.names().await?.is_empty(), "both were its own");
    // What the film folder holds of it stays.
    bench.film_folder(&inner);
    bench.visit().await;
    bench.add(&outer, &[], &[]).await?;
    let id = bench.library.roots().await?.iter().find_map(|root| root.id).unwrap_or_default();
    bench.library.remove_root(id).await?;
    bench.visit().await;
    assert_eq!(bench.names().await?, ["Dune (2021)"]);
    bench.end()
}

#[tokio::test]
async fn a_film_that_was_moved_keeps_its_place() -> AppResult<()> {
    let bench = Bench::new()?;
    let (films, other) = (bench.folder.join("Films"), bench.folder.join("Other"));
    put(&films, &["Dune.2021.mkv", "Twin.2020.mkv"])?;
    bench.add(&films, &[], &[]).await?;
    let file = bench.page("Dune").await?.versions[0].file_id.clone();
    std::fs::create_dir_all(other.join("a"))?;
    std::fs::create_dir_all(other.join("b"))?;
    std::fs::rename(films.join("Dune.2021.mkv"), other.join("a").join("Dune.2021.mkv"))?;
    for copy in ["a", "b"] {
        std::fs::copy(films.join("Twin.2020.mkv"), other.join(copy).join("Twin.2020.mkv"))?;
    }
    std::fs::remove_file(films.join("Twin.2020.mkv"))?;
    let twin = bench.page("Twin").await?.versions[0].file_id.clone();
    let scan = bench.scan(&other).await?;
    assert_eq!(shown(&scan), ["Twin (2020) 2 sure"], "which of the two it is, nobody can tell");
    bench.add(&other, &[], &[]).await?;
    let dune = bench.page("Dune").await?;
    assert_eq!(dune.versions.iter().map(|version| version.file_id.as_str()).collect::<Vec<_>>(), [file.as_str()]);
    assert_eq!(bench.library.path_of(file).await?, other.join("a").join("Dune.2021.mkv"));
    let twins = bench.page("Twin").await?;
    assert!(twins.versions.len() == 2 && twins.versions.iter().all(|version| version.file_id != twin));
    bench.end()
}

#[tokio::test]
async fn films_side_by_side_get_only_their_own_subtitles() -> AppResult<()> {
    let bench = Bench::new()?;
    let films = bench.folder.join("Films");
    let names: Vec<String> = (0..50).flat_map(|at| [format!("Film.{}.{}.mkv", "abcdefghij".chars().nth(at % 10).unwrap_or('x'), 1950 + at), format!("Film.{}.{}.tr.srt", "abcdefghij".chars().nth(at % 10).unwrap_or('x'), 1950 + at)]).collect();
    put(&films, &names.iter().map(String::as_str).collect::<Vec<_>>())?;
    put(&films, &["Dune.mkv", "Dune.Part.Two.2024.mkv", "Dune.srt", "Dune.Part.Two.2024.en.srt", "stray.srt", "300.mkv"])?;
    bench.add(&films, &["300", "Dune"], &[]).await?;
    let cards = bench.cards().await?;
    assert_eq!(cards.len(), 53);
    assert!(cards.iter().any(|card| card.name == "300" && card.kind == Kind::Film), "no episode of the folder");
    let packs = of_all(&bench).await?;
    assert_eq!(packs.len(), 53);
    for pack in packs {
        let videos = episodes::videos(&pack);
        let [video] = videos.as_slice() else { return Err(AppError::Cancelled) };
        let own = name_of(&video.file.listed).trim_end_matches(".mkv").to_owned();
        let beside = crate::modules::media::player::beside(&video.file.path, &pack);
        let found = episodes::subtitles(video, &videos, &pack.files, &beside);
        let expected = usize::from(own != "300");
        assert_eq!(found.len(), expected, "{own}");
        assert!(found.iter().all(|side| side.path.file_name().is_some_and(|name| name.to_string_lossy().starts_with(&own) && name.to_string_lossy().contains("Part.Two") == own.contains("Part.Two"))), "{own}");
    }
    bench.end()
}

async fn of_all(bench: &Bench) -> AppResult<Vec<Playable>> {
    let mut packs = Vec::new();
    for card in bench.cards().await? {
        for version in bench.library.title(card.id).await?.versions {
            packs.push(bench.library.of(&version.pack)?);
        }
    }
    Ok(packs)
}

#[tokio::test]
async fn a_film_shares_its_folder_once_another_comes() -> AppResult<()> {
    let bench = Bench::new()?;
    let films = bench.folder.join("Films");
    put(&films, &["Dune.2021.mkv", "tr.srt"])?;
    bench.film_folder(&films);
    bench.add(&films, &[], &[]).await?;
    assert_eq!(bench.subtitles("Dune").await?, ["tr.srt"]);
    put(&films, &["a", "b", "Other.2020.mkv"])?;
    bench.add(&films, &[], &[]).await?;
    assert!(bench.subtitles("Dune").await?.is_empty() && bench.subtitles("Other").await?.is_empty(), "nobody can tell whose it is");
    assert!(bench.library.held().iter().all(|held| held.folder != films || held.hold == Hold::Shared), "each holds only itself");
    bench.end()
}

#[test]
fn a_walk_keeps_away_from_games_discs_and_links() -> AppResult<()> {
    let root = scratch("media-walk")?;
    let (films, elsewhere) = (root.join("in"), root.join("out"));
    put(&elsewhere, &["Linked.2020.mkv"])?;
    put(
        &films,
        &[
            "tool.exe", "Film.2019/Film.2019.mkv", "Film.2019/player.exe", "Game/Game.exe", "Game/Movies/Intro.2019.mp4", "Game/Data/a.pak", "Game/Data/b.pak", "steamapps/common/X/E01.mp4", "Disc (2001)/BDMV/STREAM/00001.m2ts",
            "1/2/3/4/5/6/7/8/Deep.2001.mkv", "1/2/3/4/5/6/7/8/9/Deeper.2001.mkv", "Skip/Skipped.2001.mkv", "Film.2019/main.ts",
        ],
    )?;
    std::fs::write(films.join("Film.2019").join("Film.2019.mkv"), vec![1; 9000])?;
    std::fs::write(films.join("Empty.2020.mkv"), b"")?;
    junction(&films.join("linked"), &elsewhere)?;
    let found = walk(&films, &|below| below == "Skip", &mut |_, _| true).ok_or(AppError::Cancelled)?;
    let mut names: Vec<&str> = found.files.iter().map(|file| file.below.as_str()).collect();
    names.sort_unstable();
    assert_eq!(names, ["1/2/3/4/5/6/7/8/Deep.2001.mkv", "Film.2019/Film.2019.mkv"]);
    assert_eq!((found.discs, found.cut), (1, true), "deeper than it looks");
    assert!(walk(&films, &|_| false, &mut |files, _| files == 0).is_none(), "it was ended");
    std::fs::remove_dir(films.join("linked"))?;
    Ok(std::fs::remove_dir_all(root)?)
}

#[tokio::test]
async fn a_look_that_was_ended_answers_nothing() -> AppResult<()> {
    let bench = Bench::new()?;
    let films = bench.folder.join("Films");
    put(&films, &["Dune.2021.mkv"])?;
    let scan = bench.scan(&films).await?;
    bench.close();
    assert!(matches!(bench.library.add_found(scan.token, vec![0], false).await, Err(AppError::NotFound(_))));
    let first = bench.scan(&films).await?;
    let second = bench.scan(&films).await?;
    bench.library.cancel_scan(&first.token);
    assert!(bench.library.add_found(first.token, vec![0], false).await.is_err(), "another one came after it");
    bench.library.add_found(second.token, vec![], false).await?;
    bench.look().await;
    assert!(bench.names().await?.is_empty() && bench.library.roots().await?.len() == 1, "the folder alone can be added too");
    for (folder, code) in [(bench.folder.join("none"), "media.folderMissing"), (std::path::PathBuf::from("x"), "media.folderMissing"), (std::path::PathBuf::from(std::env::var("SystemRoot").unwrap_or_default()).join("System32"), "media.folderSystem")] {
        assert_eq!(bench.scan(&folder).await.err().and_then(|err| err.code()).map(|code| code.code).as_deref(), Some(code));
    }
    bench.end()
}

#[tokio::test]
async fn a_title_leaves_the_list_and_comes_back() -> AppResult<()> {
    let bench = Bench::new()?;
    let films = bench.folder.join("Films");
    put(&films, &["Dune.2021.mkv"])?;
    bench.film_folder(&films);
    bench.visit().await;
    let card = bench.page("Dune").await?.card;
    assert!(card.on_disk);
    bench.library.leave_out(card.id.clone(), true).await?;
    bench.look().await;
    assert!(bench.names().await?.is_empty() && films.join("Dune.2021.mkv").is_file());
    assert_eq!(shown(&bench.scan(&films).await?), ["Dune (2021) 1 unwanted"]);
    bench.library.leave_out(card.id.clone(), false).await?;
    bench.look().await;
    assert_eq!(bench.page("Dune").await?.card.id, card.id);
    bench.downloads(&[("aa", "Film.2019", &["Film.2019.mkv"])])?;
    bench.look().await;
    let film = bench.page("Film").await?.card;
    assert!(!film.on_disk && bench.library.leave_out(film.id, true).await.is_err(), "it is in a download");
    bench.end()
}

#[tokio::test]
async fn a_film_that_is_still_copied_waits() -> AppResult<()> {
    let bench = Bench::new()?;
    let films = bench.folder.join("Films");
    put(&films, &["Dune.2021.mkv", "Other.2020.mkv"])?;
    bench.film_folder(&films);
    let writer = std::fs::OpenOptions::new().append(true).open(films.join("Dune.2021.mkv"))?;
    bench.visit().await;
    assert_eq!(bench.names().await?, ["Other (2020)"]);
    drop(writer);
    bench.visit().await;
    assert_eq!(bench.names().await?, ["Dune (2021)", "Other (2020)"], "the next visit looks again at once");
    bench.end()
}

#[tokio::test]
async fn another_season_does_not_bring_back_what_was_left_out() -> AppResult<()> {
    let bench = Bench::new()?;
    let films = bench.folder.join("Films");
    put(&films, &["Show.S01.1080p/Show.S01E01.mkv", "Dune.2021.1080p/Dune.2021.1080p.mkv", "Kept.S01/Kept.S01E01.mkv", "Kept.S02/Kept.S02E01.mkv"])?;
    bench.film_folder(&films);
    bench.visit().await;
    for name in ["Show", "Dune"] {
        bench.library.leave_out(bench.page(name).await?.card.id, true).await?;
    }
    let kept = bench.page("Kept").await?;
    bench.look().await;
    bench.db.run_blocking(|c| Ok(c.execute("UPDATE media_files SET left_out = 'user' WHERE listed = 'Kept.S01E01.mkv'", [])?))?;
    put(&films, &["a", "b", "c", "d", "Show.S02.1080p/Show.S02E01.mkv", "Dune.2021.2160p/Dune.2021.2160p.mkv", "Kept.S03/Kept.S03E01.mkv"])?;
    bench.read_again().await;
    assert_eq!(bench.names().await?, ["Kept"]);
    let seasons: Vec<Option<u32>> = bench.page("Kept").await?.seasons.iter().map(|season| season.number).collect();
    assert_eq!((seasons, kept.card.id), (vec![Some(2), Some(3)], bench.page("Kept").await?.card.id), "only the season nobody wanted stays out");
    assert_eq!(shown(&bench.scan(&films).await?), ["Dune (2021) 2 unwanted", "Kept 1 unwanted", "Show 2 unwanted"]);
    bench.end()
}

#[tokio::test]
async fn films_beside_loose_episodes_are_no_part_of_the_show() -> AppResult<()> {
    let bench = Bench::new()?;
    let films = bench.folder.join("Films");
    put(&films, &["Show.S01E01.mkv", "Show.S01E02.mkv", "Show.S01E03.mkv", "Interstellar.1080p.mkv", "Holiday.mp4", "Show - Special.mkv"])?;
    put(&films, &["Other/Other.S01E01.mkv", "Other/Other.S01E02.mkv", "Other/Other.S01E03.mkv", "Other/The last day.mkv"])?;
    bench.film_folder(&films);
    bench.visit().await;
    assert_eq!(bench.names().await?, ["Interstellar", "Other", "Show"]);
    assert_eq!((bench.page("Show").await?.unplaced.len(), bench.page("Other").await?.unplaced.len()), (1, 1));
    assert_eq!(bench.library.roots().await?.first().and_then(|root| root.unknown), Some(1));
    bench.end()
}

#[tokio::test]
async fn a_film_that_is_not_called_like_one_comes_back_with_its_folder_too() -> AppResult<()> {
    let bench = Bench::new()?;
    let films = bench.folder.join("Films");
    put(&films, &["Holiday.mp4"])?;
    bench.add(&films, &["Holiday"], &[]).await?;
    let card = bench.page("Holiday").await?.card;
    bench.library.rename(card.id.clone(), facts("Tatil", Some(2019), Kind::Film)).await?;
    let id = bench.library.roots().await?.first().and_then(|root| root.id).ok_or(AppError::Cancelled)?;
    bench.library.remove_root(id).await?;
    bench.look().await;
    assert_eq!(shown(&bench.scan(&films).await?), ["Holiday 1 sure"], "it was in the list");
    bench.add(&films, &[], &[]).await?;
    assert_eq!(bench.page("Tatil").await?.card.id, card.id);
    bench.end()
}

#[tokio::test]
async fn two_packs_of_a_show_come_back_as_they_were() -> AppResult<()> {
    let bench = Bench::new()?;
    let films = bench.folder.join("Films");
    put(&films, &["Show/Season 1/Show.S01E01.mkv", "Show/Season 1/Show.S01E02.mkv", "Show/Season 2/Show.S02E01.mkv"])?;
    bench.add(&films.join("Show").join("Season 1"), &[], &[]).await?;
    bench.add(&films, &[], &[]).await?;
    let ids = |page: super::model::TitlePage| {
        let mut ids: Vec<String> = page.seasons.iter().flat_map(|season| &season.episodes).flat_map(|episode| &episode.versions).map(|version| format!("{} {}", version.file_name, version.file_id)).collect();
        ids.sort();
        ids
    };
    let before = ids(bench.page("Show").await?);
    assert_eq!(before.len(), 3);
    let id = bench.library.roots().await?.first().and_then(|root| root.id).ok_or(AppError::Cancelled)?;
    bench.library.remove_root(id).await?;
    bench.look().await;
    bench.add(&films, &[], &[]).await?;
    assert_eq!(ids(bench.page("Show").await?), before);
    let scan = bench.scan(&films).await?;
    assert_eq!((scan.groups.len(), scan.known), (0, 3));
    bench.end()
}

#[tokio::test]
async fn a_film_with_another_name_is_followed_as_long_as_it_says_the_same() -> AppResult<()> {
    let bench = Bench::new()?;
    let films = bench.folder.join("Films");
    put(&films, &["Dune.2021.1080p.mkv", "abc.2020.mkv", "Odd.mkv"])?;
    bench.film_folder(&films);
    bench.add(&films, &["Odd"], &[]).await?;
    let file = async |name: &str| AppResult::Ok(bench.page(name).await?.versions[0].file_id.clone());
    let (dune, abc) = (file("Dune").await?, file("abc").await?);
    std::fs::rename(films.join("Dune.2021.1080p.mkv"), films.join("Dune (2021).mkv"))?;
    std::fs::rename(films.join("abc.2020.mkv"), films.join("The.Real.Name.2018.mkv"))?;
    bench.read_again().await;
    bench.look().await;
    assert_eq!(bench.names().await?, ["Dune (2021)", "Odd", "The Real Name (2018)"]);
    assert_eq!((file("Dune").await?, file("The Real Name").await? != abc), (dune, true), "who renames a film to what it is means that");
    bench.end()
}

#[tokio::test]
async fn what_a_download_left_half_done_waits_for_somebody() -> AppResult<()> {
    let bench = Bench::new()?;
    bench.downloads(&[("aa", "Dune.2021", &["~Dune.2021.mkv"])])?;
    bench.look().await;
    *of(&bench.downloads) = Ok(Listing { ready: true, film_folder: Some(bench.folder.clone()), ..Listing::default() });
    bench.look().await;
    bench.read_again().await;
    assert!(bench.names().await?.is_empty(), "it may not be all of it");
    let scan = bench.scan(&bench.folder).await?;
    assert_eq!((shown(&scan), scan.known), (vec!["Dune (2021) 1 unwanted".into()], 0));
    bench.library.add_found(scan.token, vec![], false).await?;
    assert_eq!(shown(&bench.scan(&bench.folder).await?), ["Dune (2021) 1 unwanted"]);
    bench.add(&bench.folder, &[], &[]).await?;
    assert_eq!(bench.names().await?, ["Dune (2021)"]);
    bench.end()
}

#[tokio::test]
async fn a_season_folder_alone_is_one_show() -> AppResult<()> {
    let bench = Bench::new()?;
    for (show, files) in [("First", ["S01E01.mkv", "S01E02.mkv"]), ("Second", ["01.mkv", "02.mkv"])] {
        let folder = bench.folder.join(show).join("Season 1");
        put(&folder, &files)?;
        assert_eq!(shown(&bench.scan(&folder).await?), [format!("{show} 2 sure")]);
        bench.add(&folder, &[], &[]).await?;
        assert_eq!(bench.next(show).await?.as_deref(), Some("S1E1"));
    }
    bench.end()
}

#[tokio::test]
async fn nobody_reads_a_folder_while_somebody_chooses() -> AppResult<()> {
    let bench = Bench::new()?;
    let films = bench.folder.join("Films");
    put(&films, &["Dune.2021.mkv", "Party.2019.mkv"])?;
    bench.film_folder(&films);
    bench.look().await;
    bench.library.visit();
    let scan = bench.scan(&films).await?;
    assert!(!bench.library.is_to_read());
    // One that was on its way already.
    bench.library.read_folders().await;
    bench.look().await;
    assert_eq!(bench.names().await?, ["Dune (2021)", "Party (2019)"]);
    let chosen = scan.groups.iter().filter(|group| group.name == "Dune").map(|group| group.id).collect();
    bench.library.add_found(scan.token, chosen, false).await?;
    bench.look().await;
    assert_eq!(bench.names().await?, ["Dune (2021)"]);
    bench.read_again().await;
    assert_eq!(bench.names().await?, ["Dune (2021)"]);
    bench.end()
}

#[tokio::test]
async fn a_film_goes_with_the_folder_it_lies_in_now() -> AppResult<()> {
    let bench = Bench::new()?;
    let (a, b) = (bench.folder.join("A"), bench.folder.join("B"));
    put(&a, &["Dune.2021.mkv", "Holiday.mp4", "Stays.2000.mkv"])?;
    std::fs::create_dir_all(&b)?;
    bench.film_folder(&a);
    bench.visit().await;
    // The film folder is another one now, and the old one is added by hand.
    bench.film_folder(&bench.folder.join("New"));
    bench.look().await;
    bench.add(&a, &["Holiday"], &[]).await?;
    bench.add(&b, &[], &[]).await?;
    for name in ["Dune.2021.mkv", "Holiday.mp4"] {
        std::fs::rename(a.join(name), b.join(name))?;
    }
    bench.read_again().await;
    let root = async |path: &Path| AppResult::Ok(bench.library.roots().await?.iter().find(|root| Path::new(&root.path) == path).and_then(|root| root.id).unwrap_or_default());
    bench.library.remove_root(root(&a).await?).await?;
    bench.look().await;
    assert_eq!(bench.names().await?, ["Dune (2021)", "Holiday"]);
    bench.library.remove_root(root(&b).await?).await?;
    bench.look().await;
    assert!(bench.names().await?.is_empty());
    bench.end()
}

#[tokio::test]
async fn a_film_folder_that_was_just_chosen_is_read_at_once() -> AppResult<()> {
    let bench = Bench::new()?;
    let films = bench.folder.join("Films");
    put(&films, &["Dune.2021.mkv"])?;
    bench.visit().await;
    bench.film_folder(&films);
    bench.look().await;
    assert!(bench.library.is_to_read());
    bench.library.read_folders().await;
    bench.look().await;
    assert_eq!(bench.names().await?, ["Dune (2021)"]);
    bench.end()
}

#[test]
fn a_film_in_its_folder_is_found_beside_installers() -> AppResult<()> {
    let root = scratch("media-walk-downloads")?;
    put(&root, &["Downloads/setup.exe", "Downloads/a.iso", "Downloads/b.iso", "Downloads/Dune (2021)/Dune.2021.mkv", "Downloads/Show.S01.1080p/Show.S01E01.mkv", "Downloads/Game 2019/Game.exe", "Downloads/Game 2019/Intro.2019.mkv", "Downloads/Movies/Cut.mkv"])?;
    std::fs::write(root.join("Downloads").join("a.iso"), vec![1; 9000])?;
    std::fs::write(root.join("Downloads").join("Game 2019").join("Game.exe"), vec![1; 9000])?;
    let found = walk(&root, &|_| false, &mut |_, _| true).ok_or(AppError::Cancelled)?;
    let mut names: Vec<&str> = found.files.iter().map(|file| name_of(&file.below)).collect();
    names.sort_unstable();
    assert_eq!(names, ["Dune.2021.mkv", "Show.S01E01.mkv"]);
    Ok(std::fs::remove_dir_all(root)?)
}

#[tokio::test]
async fn it_says_how_far_it_is() -> AppResult<()> {
    let bench = Bench::new()?;
    let films = bench.folder.join("Films");
    let names: Vec<String> = (0..40).map(|at| format!("{at}/Film.{}.mkv", 1950 + at)).collect();
    put(&films, &names.iter().map(String::as_str).collect::<Vec<_>>())?;
    let told = Arc::new(AtomicUsize::new(0));
    let heard = told.clone();
    let scan = bench.library.scan(films.to_string_lossy().into_owned(), "mine".into(), move |_| {
        heard.fetch_add(1, Ordering::Relaxed);
    });
    assert_eq!(scan.await?.groups.len(), 40);
    assert!(told.load(Ordering::Relaxed) <= 5, "not with every folder");
    bench.end()
}

#[tokio::test]
async fn what_moves_with_a_folder_is_followed_out_of_the_list_too() -> AppResult<()> {
    let bench = Bench::new()?;
    let (films, to) = (bench.folder.join("Films"), bench.folder.join("Moved"));
    put(&films, &["Dune.2021.mkv", "Party.2019.mkv"])?;
    bench.add(&films, &[], &["Party"]).await?;
    std::fs::rename(&films, &to)?;
    bench.library.moved(&films, &to);
    bench.visit().await;
    assert_eq!(bench.names().await?, ["Dune (2021)"]);
    assert_eq!(bench.library.roots().await?.iter().map(|root| root.path.clone()).collect::<Vec<_>>(), [to.to_string_lossy()]);
    assert_eq!(shown(&bench.scan(&to).await?), ["Party (2019) 1 unwanted"]);
    bench.end()
}

#[tokio::test]
async fn a_season_nobody_wanted_stays_out_beside_one_that_is_listed() -> AppResult<()> {
    let bench = Bench::new()?;
    let films = bench.folder.join("Films");
    put(&films, &["Show/Season 1/Show.S01E01.mkv"])?;
    bench.add(&films, &[], &[]).await?;
    put(&films, &["a", "b", "Show/Season 2/Show.S02E01.mkv", "Show/Season 2/Show.S02E02.mkv"])?;
    bench.add(&films, &[], &["Show"]).await?;
    put(&films, &["a", "b", "c", "d", "Show/Season 2/Show.S02E03.mkv", "Show/Season 3/Show.S03E01.mkv", "Show.S02.2160p/Show.S02E01.2160p.mkv"])?;
    bench.read_again().await;
    let seasons = async || AppResult::Ok(bench.page("Show").await?.seasons.iter().map(|season| (season.number, season.episodes.len())).collect::<Vec<_>>());
    assert_eq!(seasons().await?, [(Some(1), 1), (Some(3), 1)], "also not with another episode or copy of it");
    assert_eq!(shown(&bench.scan(&films).await?), ["Show 4 unwanted"]);
    bench.add(&films, &[], &[]).await?;
    assert_eq!(seasons().await?, [(Some(1), 1), (Some(2), 3), (Some(3), 1)]);
    bench.end()
}

#[tokio::test]
async fn what_was_left_out_stays_out_wherever_more_of_it_comes() -> AppResult<()> {
    let bench = Bench::new()?;
    let (films, other) = (bench.folder.join("Films"), bench.folder.join("Other"));
    put(&films, &["Show (2019)/Season 1/S01E01.mkv", "Dune.2021.mkv", "Party.2019.mkv", "Keep.2000.mkv"])?;
    put(&other, &["Else.2001.mkv"])?;
    bench.film_folder(&films);
    bench.add(&films, &[], &["Party"]).await?;
    bench.add(&other, &[], &[]).await?;
    for name in ["Show", "Dune"] {
        bench.library.leave_out(bench.page(name).await?.card.id, true).await?;
    }
    for file in ["Dune.2021.mkv", "Party.2019.mkv"] {
        std::fs::remove_file(films.join(file))?;
    }
    put(&other, &["a", "b", "c", "d", "e", "Show.S02E01.mkv"])?;
    put(&films, &["a", "b", "c", "d", "e", "f", "Dune.2021.2160p.mkv", "Party.2019.2160p.mkv", "Show (2019)/Season 2/Show.S02E02.mkv"])?;
    bench.read_again().await;
    assert_eq!(bench.names().await?, ["Else (2001)", "Keep (2000)"], "another folder, a deleted file, a name without the year");
    assert_eq!(shown(&bench.scan(&other).await?), ["Show 1 unwanted"]);
    assert_eq!(shown(&bench.scan(&films).await?), ["Dune (2021) 1 unwanted", "Party (2019) 1 unwanted", "Show (2019) 2 unwanted"]);
    // Somebody wants it again: from then on it is like any other.
    bench.add(&films, &[], &["Show"]).await?;
    assert_eq!(bench.names().await?, ["Dune (2021)", "Else (2001)", "Keep (2000)", "Party (2019)"]);
    for file in ["Dune.2021.2160p.mkv", "Party.2019.2160p.mkv"] {
        std::fs::remove_file(films.join(file))?;
    }
    bench.look().await;
    assert_eq!(bench.names().await?, ["Else (2001)", "Keep (2000)"]);
    put(&films, &["a", "b", "c", "d", "e", "f", "g", "h", "i", "Dune.2021.720p.mkv", "Party.2019.720p.mkv"])?;
    bench.read_again().await;
    assert_eq!(bench.names().await?, ["Dune (2021)", "Else (2001)", "Keep (2000)", "Party (2019)"]);
    bench.end()
}

#[tokio::test]
async fn a_folder_that_comes_back_brings_what_was_listed_and_not_what_was_refused() -> AppResult<()> {
    for (first, second) in [("Show/Season 1/Show.S01E01.mkv", "Show/Season 2/Show.S02E01.mkv"), ("Show.S01/Show.S01E01.mkv", "Show.S02/Show.S02E01.mkv"), ("Show/Show.S01E01.mkv", "Show/Show.S01E02.mkv")] {
        let bench = Bench::new()?;
        let films = bench.folder.join("Films");
        put(&films, &[first])?;
        bench.add(&films, &[], &[]).await?;
        put(&films, &["a", second, "Other.2020.mkv"])?;
        bench.add(&films, &[], &["Show"]).await?;
        let id = bench.library.roots().await?.first().and_then(|root| root.id).ok_or(AppError::Cancelled)?;
        bench.library.remove_root(id).await?;
        bench.look().await;
        assert_eq!(shown(&bench.scan(&films).await?), ["Other (2020) 1 sure", "Show 1 sure", "Show 1 unwanted"], "{first}");
        bench.film_folder(&films);
        bench.visit().await;
        assert_eq!((bench.names().await?, bench.next("Show").await?.as_deref()), (vec!["Other (2020)".into(), "Show".into()], Some("S1E1")), "{first}");
        assert_eq!(shown(&bench.scan(&films).await?), ["Show 1 unwanted"], "{first}");
        bench.end()?;
    }
    Ok(())
}

#[tokio::test]
async fn half_episodes_are_offered_beside_those_that_are_whole() -> AppResult<()> {
    let bench = Bench::new()?;
    bench.downloads(&[("aa", "Show.S01", &["Show.S01E01.mkv", "~Show.S01E02.mkv"])])?;
    bench.look().await;
    bench.film_folder(&bench.folder);
    bench.look().await;
    bench.read_again().await;
    let scan = bench.scan(&bench.folder).await?;
    assert_eq!((shown(&scan), scan.known), (vec!["Show 1 unwanted".into()], 1));
    bench.add(&bench.folder, &[], &[]).await?;
    assert_eq!(bench.page("Show").await?.seasons.iter().map(|season| season.episodes.len()).collect::<Vec<_>>(), [2]);
    bench.end()
}

#[tokio::test]
async fn what_the_scan_says_is_what_the_list_gets() -> AppResult<()> {
    for (folder, files, lines, cards) in [
        ("The Show S02 1080p", &["01 - Pilot.mkv", "02 - Next.mkv", "The Show The Movie 2019.mkv"][..], &["The Show 2 sure", "The Show The Movie (2019) 1 sure"][..], &["The Show", "The Show The Movie (2019)"][..]),
        ("The Show S02 1080p", &["01 - Pilot.mkv", "The Show The Movie 2019.mkv"], &["The Show 1 sure", "The Show The Movie (2019) 1 sure"], &["The Show", "The Show The Movie (2019)"]),
        ("Films", &["300.mkv", "21.mkv", "Dune.2021.mkv", "Up.mkv"], &["21 1 ?", "300 1 ?", "Dune (2021) 1 sure", "Up 1 ?"], &["21", "300", "Dune (2021)", "Up"]),
        ("The Show", &["01.mkv", "02.mkv", "The Show The Movie 2019.mkv"], &["The Show 2 sure", "The Show The Movie (2019) 1 sure"], &["The Show", "The Show The Movie (2019)"]),
        ("Mixed", &["Show.2019.S01E01.mkv", "Show.S01E02.mkv", "Dune.2021.mkv"], &["Dune (2021) 1 sure", "Show (2019) 2 sure"], &["Dune (2021)", "Show (2019)"]),
    ] {
        let bench = Bench::new()?;
        let folder = bench.folder.join(folder);
        put(&folder, files)?;
        assert_eq!(shown(&bench.scan(&folder).await?), lines);
        bench.add(&folder, &["21", "300", "Up"], &[]).await?;
        assert_eq!(bench.names().await?, cards);
        if folder.ends_with("The Show S02 1080p") {
            assert_eq!(bench.next("The Show").await?.as_deref(), Some("S2E1"));
        }
        bench.end()?;
    }
    Ok(())
}

#[tokio::test]
async fn of_two_rows_of_one_file_the_one_somebody_watched_comes_back() -> AppResult<()> {
    let bench = Bench::new()?;
    bench.downloads(&[("aa", "Dune.2021", &["Dune.2021.mkv"])])?;
    let listing = of(&bench.downloads).as_ref().map(Clone::clone).unwrap_or_default();
    // Found on the disk first, then a download's.
    bench.film_folder(&bench.folder);
    bench.visit().await;
    *of(&bench.downloads) = Ok(listing);
    bench.look().await;
    let page = bench.page("Dune").await?;
    assert_eq!(page.versions.iter().map(|version| version.pack.as_str()).collect::<Vec<_>>(), ["aa"]);
    bench.film_folder(&bench.folder);
    bench.look().await;
    bench.library.leave_out(page.card.id, true).await?;
    bench.add(&bench.folder, &[], &[]).await?;
    assert_eq!(bench.page("Dune").await?.versions.iter().map(|version| version.file_id.clone()).collect::<Vec<_>>(), [page.versions[0].file_id.clone()]);
    bench.end()
}

#[tokio::test]
async fn an_episode_waits_for_the_one_that_says_it_is_one() -> AppResult<()> {
    let bench = Bench::new()?;
    let films = bench.folder.join("Films");
    put(&films, &["Show/01.mkv", "Show/02.mkv"])?;
    bench.film_folder(&films);
    let writer = std::fs::OpenOptions::new().append(true).open(films.join("Show").join("02.mkv"))?;
    bench.visit().await;
    assert!(bench.names().await?.is_empty(), "no film called 01");
    drop(writer);
    bench.visit().await;
    assert_eq!((bench.names().await?, bench.page("Show").await?.card.videos), (vec!["Show".into()], 2));
    bench.end()
}

#[tokio::test]
async fn a_folders_year_counts_for_every_copy_in_it() -> AppResult<()> {
    let bench = Bench::new()?;
    let films = bench.folder.join("Films");
    put(&films, &["Dune (2021)/Dune.1080p.mkv", "Sea (2019)/Sea.mkv", "Sea (2019)/Sea-trailer.mkv", "Movies 2024/Interstellar.1080p.mkv"])?;
    bench.film_folder(&films);
    bench.visit().await;
    assert_eq!(bench.names().await?, ["Dune (2021)", "Interstellar", "Sea (2019)"]);
    put(&films, &["Dune (2021)/Dune.1080p.mkv", "Dune (2021)/Dune.2160p.mkv"])?;
    bench.read_again().await;
    assert_eq!((bench.names().await?, bench.page("Dune").await?.versions.len()), (vec!["Dune (2021)".into(), "Interstellar".into(), "Sea (2019)".into()], 2));
    bench.end()
}

#[tokio::test]
async fn a_refused_season_stays_out_as_another_copy_after_its_folder_came_back() -> AppResult<()> {
    let bench = Bench::new()?;
    let films = bench.folder.join("Films");
    put(&films, &["Show.S01/Show.S01E01.mkv"])?;
    bench.add(&films, &[], &[]).await?;
    put(&films, &["a", "Show.S02/Show.S02E01.mkv"])?;
    bench.add(&films, &[], &["Show"]).await?;
    let id = bench.library.roots().await?.first().and_then(|root| root.id).ok_or(AppError::Cancelled)?;
    bench.library.remove_root(id).await?;
    put(&films, &["a", "b", "Show.S02.2160p/Show.S02E01.2160p.mkv"])?;
    bench.film_folder(&films);
    bench.visit().await;
    assert_eq!(bench.page("Show").await?.seasons.iter().map(|season| season.number).collect::<Vec<_>>(), [Some(1)]);
    assert_eq!(shown(&bench.scan(&films).await?), ["Show 2 unwanted"]);
    bench.end()
}

#[tokio::test]
async fn a_half_film_is_half_wherever_somebody_puts_it() -> AppResult<()> {
    let bench = Bench::new()?;
    bench.downloads(&[("aa", "Dune.2021", &["~Dune.2021.mkv"])])?;
    bench.look().await;
    bench.film_folder(&bench.folder);
    bench.look().await;
    // It was dropped after it came to the drive.
    bench.db.run_blocking(|c| Ok(c.execute("UPDATE media_files SET gone_at = ?1", [i64::MAX])?))?;
    std::fs::rename(bench.folder.join("Dune.2021"), bench.folder.join("Kept"))?;
    bench.read_again().await;
    assert!(bench.names().await?.is_empty());
    assert_eq!(shown(&bench.scan(&bench.folder).await?), ["Dune (2021) 1 unwanted"]);
    bench.read_again().await;
    assert!(bench.names().await?.is_empty());
    bench.add(&bench.folder, &[], &[]).await?;
    assert_eq!(bench.names().await?, ["Dune (2021)"]);
    // One that came after that is whole.
    bench.db.run_blocking(|c| Ok(c.execute("UPDATE media_files SET gone_at = 1, whole = 0", [])?))?;
    std::fs::rename(bench.folder.join("Kept"), bench.folder.join("New"))?;
    bench.read_again().await;
    assert_eq!(bench.names().await?, ["Dune (2021)"]);
    bench.end()
}

#[tokio::test]
async fn what_the_engine_made_for_nobody_is_no_film() -> AppResult<()> {
    let bench = Bench::new()?;
    bench.downloads(&[("aa", "Show.S01", &["Show.S01E02.mkv", "Show.S01E01.mkv"])])?;
    let mut download = of(&bench.downloads).as_mut().map(|listing| listing.films.remove(0)).map_err(|_| AppError::Cancelled)?;
    let rest = Playable { files: download.files.split_off(1), ..download.clone() };
    *of(&bench.downloads) = Ok(Listing { films: vec![download], ready: true, ..Listing::default() });
    bench.look().await;
    bench.library.left_behind(&rest);
    bench.film_folder(&bench.folder);
    bench.look().await;
    bench.read_again().await;
    assert_eq!(bench.page("Show").await?.card.videos, 1);
    assert_eq!(shown(&bench.scan(&bench.folder).await?), ["Show 1 unwanted"]);
    bench.end()
}

#[tokio::test]
async fn a_film_keeps_its_place_when_somebody_moves_it_out_of_its_download() -> AppResult<()> {
    let bench = Bench::new()?;
    bench.downloads(&[("aa", "Dune.2021", &["Dune.2021.mkv"])])?;
    bench.look().await;
    bench.stands("aa", "Dune.2021.mkv", 1200.0, false, 5);
    let films = bench.folder.join("Films");
    std::fs::create_dir_all(&films)?;
    std::fs::rename(bench.folder.join("Dune.2021").join("Dune.2021.mkv"), films.join("Dune.2021.mkv"))?;
    if let Ok(listing) = of(&bench.downloads).as_mut() {
        listing.film_folder = Some(films.clone());
        listing.films[0].files[0].state = PlayFileState::Missing;
    }
    bench.look().await;
    bench.visit().await;
    let card = bench.page("Dune").await?.card;
    assert!(card.goes_on && card.on_disk && card.up_next.is_some_and(|next| next.pack != "aa"));
    bench.library.leave_out(card.id, true).await?;
    bench.look().await;
    assert!(bench.names().await?.is_empty());
    bench.end()
}

#[tokio::test]
async fn what_was_watched_and_deleted_comes_back_with_its_folder() -> AppResult<()> {
    let bench = Bench::new()?;
    let films = bench.folder.join("Films");
    put(&films, &["Show/Show.S01E01.mkv", "Show/Show.S01E02.mkv"])?;
    bench.add(&films, &[], &[]).await?;
    let first = bench.page("Show").await?.seasons[0].episodes[0].versions[0].file_id.clone();
    bench.library.mark(vec![first], true).await?;
    std::fs::remove_file(films.join("Show").join("Show.S01E01.mkv"))?;
    bench.look().await;
    let episodes = async || AppResult::Ok(bench.page("Show").await?.seasons[0].episodes.iter().map(|episode| (episode.number, episode.versions.iter().any(|version| version.watched))).collect::<Vec<_>>());
    let before = episodes().await?;
    assert_eq!(before.len(), 2);
    let id = bench.library.roots().await?.first().and_then(|root| root.id).ok_or(AppError::Cancelled)?;
    bench.library.remove_root(id).await?;
    bench.look().await;
    bench.add(&films, &[], &[]).await?;
    assert_eq!(episodes().await?, before);
    bench.end()
}

#[tokio::test]
async fn what_lies_in_an_anime_folder_is_anime() -> AppResult<()> {
    let bench = Bench::new()?;
    let films = bench.folder.join("Films");
    put(&films, &["Dune.2021.mkv", "Anime/Show.S01E01.mkv", "Anime/Real/Other.2020.mkv", "Anime/Real/Deep/Third.2019.mkv"])?;
    bench.film_folder(&films);
    bench.visit().await;
    assert!(bench.anime().await?.is_empty());

    // A folder inside the film folder has no row of its own, and keeps the word all the same.
    let (inner, real) = (films.join("Anime"), films.join("Anime").join("Real"));
    bench.say_anime(&inner, true).await?;
    assert_eq!(bench.anime().await?, ["Other", "Show", "Third"]);
    assert!(bench.scan(&inner).await?.anime && !bench.scan(&films).await?.anime);
    assert_eq!(bench.library.roots().await?.into_iter().map(|root| (root.id, root.anime, root.anime_below)).collect::<Vec<_>>(), [(None, false, vec!["Anime".to_owned()])]);
    bench.say_anime(&films, false).await?;
    assert_eq!(bench.anime().await?.len(), 3, "nothing new was said of the folder around it");

    // The nearest one counts.
    bench.say_anime(&real, false).await?;
    assert_eq!(bench.anime().await?, ["Show"]);
    bench.say_anime(&films, true).await?;
    assert_eq!(bench.anime().await?, ["Dune", "Show"]);
    bench.say_anime(&films, false).await?;
    assert_eq!(bench.anime().await?, ["Show"], "what was said of the folders in it is still there");

    // What comes later is one too; what somebody said of a title itself counts more.
    put(&films, &["Anime/New.S01E01.mkv"])?;
    bench.read_again().await;
    assert_eq!(bench.anime().await?, ["New", "Show"]);
    let show = bench.page("Show").await?.card.id;
    bench.library.rename(show, TitleFacts { anime: Some(false), ..facts("Show", None, Kind::Series) }).await?;
    let dune = bench.page("Dune").await?.card.id;
    bench.library.rename(dune, TitleFacts { anime: Some(true), ..facts("Dune", Some(2021), Kind::Film) }).await?;
    assert_eq!(bench.anime().await?, ["Dune", "New"]);
    bench.say_anime(&inner, false).await?;
    assert_eq!(bench.anime().await?, ["Dune"]);
    bench.end()
}

#[tokio::test]
async fn an_anime_folder_keeps_its_word() -> AppResult<()> {
    let bench = Bench::new()?;
    let (shows, after) = (bench.folder.join("Shows"), bench.folder.join("After"));
    put(&shows, &["Show.S01E01.mkv"])?;
    bench.look().await;
    let scan = bench.scan(&shows).await?;
    assert!(!scan.anime);
    bench.library.add_found(scan.token, vec![0], true).await?;
    bench.look().await;
    assert_eq!(bench.anime().await?, ["Show"]);
    let root = bench.library.roots().await?.remove(0);
    assert!(root.anime);

    // Off the list and back, by another way to it.
    bench.library.remove_root(root.id.unwrap_or_default()).await?;
    bench.look().await;
    assert!(bench.scan(&shows).await?.anime);
    bench.add(&shows, &[], &[]).await?;
    assert_eq!(bench.anime().await?, ["Show"]);
    let link = bench.folder.join("Link");
    junction(&link, &shows)?;
    assert!(bench.scan(&link).await?.anime);
    bench.say_anime(&link, false).await?;
    assert!(bench.anime().await?.is_empty());
    bench.say_anime(&link, true).await?;
    assert_eq!(bench.anime().await?, ["Show"]);
    std::fs::remove_dir(&link)?;

    std::fs::rename(&shows, &after)?;
    bench.films.moved(&shows, &after);
    bench.look().await;
    assert_eq!(bench.anime().await?, ["Show"], "it goes along with what was moved");
    bench.end()
}

#[tokio::test]
async fn a_file_that_is_gone_makes_nothing_an_anime() -> AppResult<()> {
    let bench = Bench::new()?;
    let films = bench.folder.join("Films");
    put(&films, &["Anime/Show.S01E01.mkv", "Show.S01E02.mkv"])?;
    bench.film_folder(&films);
    bench.visit().await;
    bench.say_anime(&films.join("Anime"), true).await?;
    assert_eq!(bench.anime().await?, ["Show"]);
    std::fs::remove_file(films.join("Anime").join("Show.S01E01.mkv"))?;
    let missing = bench.library.sync(Vec::new()).await;
    bench.library.sync(missing).await;
    assert_eq!(bench.names().await?, ["Show"]);
    assert!(bench.anime().await?.is_empty(), "what is left of it lies somewhere else");
    bench.end()
}
