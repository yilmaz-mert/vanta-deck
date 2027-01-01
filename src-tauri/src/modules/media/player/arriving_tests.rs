//! Films that are opened while they arrive, and the ones somebody waits for.

use std::io::{Read, Write};
use std::net::TcpStream;

use super::*;
use crate::modules::media::player::model::ComingFetch;
use crate::modules::media::player::flow::Flow;

const MB: u64 = 1024 * 1024;
const FILM: u64 = 1000 * MB;
/// Two hours: 0.14 MB a second.
const HOURS: f64 = 7200.0;

fn name(episode: usize) -> String {
    format!("Show.S01E0{episode}.mkv")
}

impl World {
    /// The engine makes the whole file before its first byte comes.
    fn has_file(&self) -> AppResult<()> {
        std::fs::create_dir_all(&self.downloads.folder)?;
        Ok(std::fs::write(self.downloads.folder.join(name(3)), vec![7; 4096])?)
    }

    /// The third episode arrives like this.
    fn arrives(&self, whole: &[std::ops::Range<u64>], speed: u64, fetch: Fetch) {
        self.has(&name(3), FILM, whole, speed, fetch);
    }

    fn has(&self, listed: &str, bytes: u64, whole: &[std::ops::Range<u64>], speed: u64, fetch: Fetch) {
        let arrival = Arrival { path: self.downloads.folder.join(listed), bytes, whole: whole.to_vec(), speed, limit: None, fetch };
        held(&self.downloads.arrivals).insert(listed.to_owned(), arrival);
    }

    fn wish(&self) -> Option<(String, u64, bool)> {
        let wishes = held(&self.downloads.wishes);
        wishes.last().cloned().flatten().map(|wish| (wish.file.listed, wish.at, wish.alone))
    }

    async fn wishes(&self, listed: &str, at: u64, alone: bool) -> AppResult<()> {
        let wanted = Some((listed.to_owned(), at, alone));
        self.eventually(&format!("{wanted:?} is wished for"), |world| world.wish() == wanted).await.map_err(|err| io::Error::other(format!("{err}, but {:?}", self.wish())).into())
    }

    fn heard(&self) -> Vec<Value> {
        held(&self.player.0.machine.heard).clone()
    }

    fn notes(&self) -> Vec<CallNote> {
        held(&self.player.0.machine.notes).clone()
    }

    /// The player asks the server of `open` for the film from `at` on.
    fn asks(&self, open: &Value, at: u64) -> AppResult<TcpStream> {
        let url = open["source"]["url"].as_str().unwrap_or_default().to_owned();
        let host = url.trim_start_matches("http://").trim_end_matches("/film").to_owned();
        let secret = open["source"]["headers"][0][1].as_str().unwrap_or_default().to_owned();
        let mut client = TcpStream::connect(&host)?;
        client.set_read_timeout(Some(Duration::from_secs(5)))?;
        client.write_all(format!("GET /film HTTP/1.1\r\nHost: {host}\r\nX-Emaki: {secret}\r\nRange: bytes={at}-\r\n\r\n").as_bytes())?;
        Ok(client)
    }

    fn knows_how_long(&self) {
        self.player.state().lengths.insert(id(3), HOURS);
    }

    fn opened(&self, languages: &[&str]) {
        let tracks: Vec<Value> = languages.iter().enumerate().map(|(n, language)| json!({ "id": n + 1, "kind": "sub", "language": language, "selected": false })).collect();
        self.says(json!({ "type": "opened", "id": id(3), "duration": HOURS, "tracks": tracks }));
    }

    /// The third episode in its window, half of it there.
    async fn watching() -> AppResult<(Self, Value)> {
        let world = Self::new(Some("0.1.0"))?;
        world.arrives(&[0..FILM / 2, FILM - 10 * MB..FILM], MB, Fetch::Arriving { peers: 3 });
        world.play(3).await?;
        let open = world.heard().into_iter().find(|line| line["type"] == "open").unwrap_or_default();
        Ok((world, open))
    }
}

/// Not a line of the film's own path: only the address of our server, and its secret beside it.
#[tokio::test(flavor = "multi_thread")]
async fn one_that_arrives_is_handed_over_by_our_own_server() -> AppResult<()> {
    let (world, open) = World::watching().await?;
    assert_eq!(open["source"]["kind"], "stream");
    assert_eq!(open["source"]["headers"][0][0], "X-Emaki");
    assert!(!open["source"].to_string().contains("Show"));
    assert_eq!(world.player.busy(), [BusyItem { kind: BusyKind::WatchingDownload, title: "Show S01E03".into() }]);
    assert_eq!(world.player.held().len(), 1);
    let mut answer = [0; 20];
    world.has_file()?;
    world.asks(&open, 0)?.read_exact(&mut answer)?;
    assert!(answer.starts_with(b"HTTP/1.1 206"));

    let list = world.player.episodes(DownloadRef::Finished(1)).await?;
    let coming = list.episodes[2].coming.clone().ok_or(AppError::Cancelled)?;
    assert_eq!((coming.parts, coming.fetch, coming.called), (vec![(0.0, 0.5), (0.99, 1.0)], ComingFetch::Arriving, false));
    assert!(list.episodes[0].coming.is_none());

    // Whoever closes it frees the download's order.
    world.says(ended(3, "closed", 700.0, false));
    world.says(json!({ "type": "windowClosed" }));
    world.eventually("nothing is wished for", |world| world.wish().is_none()).await?;
    world.eventually("the loop ends", |world| !world.player.state().following).await?;
    assert!(world.asks(&open, 0).is_err(), "its server is gone");
    world.end()
}

#[tokio::test(flavor = "multi_thread")]
async fn a_source_that_was_lost_is_not_a_film_that_was_watched() -> AppResult<()> {
    let (world, _) = World::watching().await?;
    world.says(ended(3, "sourceLost", 2990.0, false));
    let list = world.player.episodes(DownloadRef::Finished(1)).await?;
    assert_eq!((list.episodes[2].watched, list.episodes[2].position), (false, Some(2990.0)));
    // Its window is still there, and somebody goes on behind the place.
    let position = |at: f64| world.says(json!({ "type": "position", "id": id(3), "position": at, "duration": 3000.0, "paused": false, "watched": false }));
    position(2990.5);
    assert!(world.player.shown().playing.is_none(), "it says the same place once more");
    position(2995.0);
    assert!(world.player.shown().playing.is_some());
    world.end()
}

#[tokio::test(flavor = "multi_thread")]
async fn asked_for_again_while_it_waits_it_is_not_opened_twice() -> AppResult<()> {
    let world = World::new(Some("0.1.0"))?;
    world.manner(|manner| manner.opens = Some("silent"));
    world.arrives(&[], 0, Fetch::Nobody);
    world.play(3).await?;
    assert_eq!(world.player.shown().preparing, Some(id(3)), "it comes back before the film is there");
    world.eventually("it says why it waits", |world| world.heard().iter().any(|line| line["type"] == "availability" && line["reason"]["kind"] == "nobody")).await?;
    let of = |kind: &str| world.heard().iter().position(|line| line["type"] == kind);
    assert!(of("open") < of("availability"), "before that nobody knows the film");
    world.play(3).await?;
    let opens = |world: &World| world.heard().iter().filter(|line| line["type"] == "open").count();
    assert_eq!(opens(&world), 1);

    // Another one takes its place; its server stays until the player has read that.
    let first = world.heard().into_iter().find(|line| line["type"] == "open").unwrap_or_default();
    world.manner(|manner| manner.opens = Some("silent"));
    let other = world.player.clone();
    let playing = tokio::spawn(async move { other.play(DownloadRef::Finished(1), Some(id(1))).await });
    world.eventually("the other one is asked for", |world| opens(world) == 2).await?;
    assert!(world.asks(&first, 0).is_ok());
    world.says(json!({ "type": "opened", "id": id(1), "duration": 3000.0 }));
    playing.await.map_err(io::Error::other)??;
    assert!(world.notes().is_empty(), "replaced is not failed");
    world.end()
}

#[tokio::test(flavor = "multi_thread")]
async fn what_fails_after_a_while_is_called() -> AppResult<()> {
    let world = World::new(Some("0.1.0"))?;
    world.manner(|manner| manner.opens = Some("silent"));
    world.arrives(&[0..MB], 0, Fetch::Nobody);
    world.play(3).await?;
    // A line it did not understand is not the end of the film.
    world.says(json!({ "type": "failed", "id": null, "code": "badRequest" }));
    assert!(world.player.shown().preparing.is_some());
    world.says(json!({ "type": "failed", "id": id(3), "code": "cannotPlay" }));
    world.eventually("it is called", |world| !world.notes().is_empty()).await?;
    let CallNote::Failed { id: film, title, problem, .. } = world.notes().remove(0) else { return Err(AppError::Cancelled) };
    assert_eq!((film, title.as_str(), problem.code.map(|code| code.code)), (id(3), "Show S01E03", Some("player.cannotPlay".into())));
    assert!(world.player.busy().is_empty() && world.player.shown().preparing.is_none());
    let told = held(&world.player.0.machine.shown).last().cloned();
    assert!(told.is_some_and(|told| told.preparing.is_none()), "the page is told too");

    // Soon enough it is said to whoever asked.
    world.manner(|manner| manner.opens = Some("cannotPlay"));
    let world = World { player: world.player.clone(), ..world };
    world.player.leave();
    assert_eq!(code(world.play(3).await).as_deref(), Some("player.cannotPlay"));
    assert_eq!(world.notes().len(), 1);
    world.end()
}

#[tokio::test(flavor = "multi_thread")]
async fn the_window_before_it_does_not_take_it_along() -> AppResult<()> {
    let world = World::new(Some("0.1.0"))?;
    world.manner(|manner| manner.opens = Some("silent"));
    world.arrives(&[0..MB], 0, Fetch::Nobody);
    world.play(3).await?;
    let open = world.heard().into_iter().find(|line| line["type"] == "open").unwrap_or_default();
    world.says(json!({ "type": "windowClosed" }));
    let _asked = world.asks(&open, MB)?;
    tokio::time::sleep(CLOSED_FOR * 4).await;
    assert!(world.player.shown().preparing.is_some(), "its own window asks for it");
    world.says(json!({ "type": "windowClosed" }));
    world.eventually("it is over", |world| world.player.shown().preparing.is_none()).await?;
    assert!(world.notes().is_empty(), "the user closed it");
    world.end()
}

#[tokio::test(flavor = "multi_thread")]
async fn what_is_needed_first_is_fetched_first() -> AppResult<()> {
    let world = World::new(Some("0.1.0"))?;
    world.manner(|manner| manner.opens = Some("silent"));
    world.knows_how_long();
    let comes = Fetch::Arriving { peers: 3 };
    *held(&world.downloads.subtitle) = Some(PlayFileState::Arriving);
    world.has(SUBTITLE, 90_000, &[], MB, comes);
    world.arrives(&[], 0, comes);
    let playing = world.player.clone();
    let playing = tokio::spawn(async move { playing.play(DownloadRef::Finished(1), Some(id(3))).await });
    world.wishes(SUBTITLE, 0, false).await?;
    world.has(SUBTITLE, 90_000, &[0..90_000], MB, comes);
    *held(&world.downloads.subtitle) = Some(PlayFileState::Ready);
    world.wishes(&name(3), 0, false).await?;
    world.eventually("it opens with its subtitles", |world| world.heard().iter().any(|line| line["type"] == "open" && line["subtitles"][0]["language"] == "tr")).await?;
    world.arrives(&[0..5 * MB], 0, comes);
    world.wishes(&name(3), FILM - 4 * MB, false).await?;
    // The film eats more than comes: the others make way, and it stays so in a quicker moment.
    world.arrives(&[0..5 * MB, FILM - 4 * MB..FILM], 50_000, comes);
    world.wishes(&name(3), 5 * MB, true).await?;
    world.arrives(&[0..6 * MB, FILM - 4 * MB..FILM], 90 * MB, comes);
    world.wishes(&name(3), 6 * MB, true).await?;
    world.arrives(&[0..6 * MB, FILM - 4 * MB..FILM], 0, Fetch::Paused);
    world.wishes(&name(3), 6 * MB, false).await?;
    playing.await.map_err(io::Error::other)??;

    // The player goes elsewhere in it, and waits there.
    world.has_file()?;
    world.opened(&[]);
    let open = world.heard().into_iter().find(|line| line["type"] == "open").unwrap_or_default();
    let _asked = world.asks(&open, 700 * MB)?;
    world.wishes(&name(3), 700 * MB, false).await?;
    world.eventually("it says why", |world| world.heard().iter().any(|line| line["type"] == "availability" && line["reason"]["kind"] == "paused")).await?;
    // After a failure what was there still is. While it is checked again nothing is handed out.
    let knows = |world: &World| world.player.state().playing.as_ref().and_then(|playing| playing.film.arriving.clone()).map(|arriving| arriving.whole_to(0));
    world.arrives(&[], 0, Fetch::Failed);
    world.wishes(&name(3), 700 * MB, false).await?;
    tokio::time::sleep(Duration::from_millis(60)).await;
    assert_eq!(knows(&world), Some(6 * MB));
    world.arrives(&[], 0, Fetch::Checking);
    world.eventually("nobody knows what is there", |world| knows(world) == Some(0)).await?;
    let list = world.player.episodes(DownloadRef::Finished(1)).await?;
    assert_eq!(list.episodes[2].coming.as_ref().map(|coming| coming.fetch), Some(ComingFetch::Checking));
    world.end()
}

#[tokio::test(flavor = "multi_thread")]
async fn the_start_of_the_next_episode_is_fetched_when_nothing_is_missing() -> AppResult<()> {
    let world = World::new(Some("0.1.0"))?;
    let comes = Fetch::Arriving { peers: 3 };
    held(&world.files)[1] = PlayFileState::Arriving;
    world.has(&name(2), FILM, &[0..FILM - 1], MB, comes);
    world.arrives(&[], MB, comes);
    world.play(2).await?;
    assert!(world.told()[0]["next"].is_null(), "nothing of it is there");
    world.wishes(&name(2), FILM - 1, false).await?;
    world.has(&name(2), FILM, &[0..FILM], MB, comes);
    world.wishes(&name(3), 0, false).await?;
    world.arrives(&[0..20 * MB, FILM - 5 * MB..FILM], MB, comes);
    world.eventually("it is offered", |world| world.heard().iter().any(|line| line["type"] == "next" && line["next"]["id"] == id(3))).await?;
    // Nothing more to wish for, and the film is still the one that is watched.
    world.wishes(&name(2), FILM, false).await?;
    world.says(json!({ "type": "nextWanted", "id": id(2), "next": id(3) }));
    world.eventually("it opens", |world| world.player.shown().playing.is_some_and(|now| now.id == id(3))).await?;
    world.end()
}

#[tokio::test(flavor = "multi_thread")]
async fn subtitles_that_come_later_are_shown_and_are_nobodys_choice() -> AppResult<()> {
    let world = World::new(Some("0.1.0"))?;
    let comes = Fetch::Arriving { peers: 3 };
    *held(&world.downloads.subtitle) = Some(PlayFileState::Arriving);
    world.downloads.forced.store(true, Ordering::SeqCst);
    world.has(SUBTITLE, 90_000, &[], MB, comes);
    world.arrives(&[0..FILM / 2, FILM - 10 * MB..FILM], MB, comes);
    world.play(3).await?;
    // Nor does one for the foreign speech count as the one in the user's language.
    assert_eq!(world.told()[0]["subtitles"].as_array().map(Vec::len), Some(1), "it does not wait for ever");
    world.has(SUBTITLE, 90_000, &[0..90_000], MB, comes);
    world.eventually("it is added", |world| world.heard().iter().any(|line| line["type"] == "addSubtitle" && line["language"] == "tr")).await?;
    world.says(json!({ "type": "tracksChanged", "id": id(3), "audio": null, "subtitle": { "id": 9, "kind": "sub", "language": "tr", "external": true } }));
    let series = world.player.state().playing.as_ref().map(|playing| playing.film.series.clone()).unwrap_or_default();
    let choice = || world.player.0.db.run_blocking(|c| repo::choice(c, &series));
    assert_eq!(choice()?, Choice::default());
    world.says(json!({ "type": "tracksChanged", "id": id(3), "audio": null, "subtitle": null }));
    assert_eq!(choice()?.subtitle.as_deref(), Some(NONE), "that was the user");
    assert_eq!(world.heard().iter().filter(|line| line["type"] == "addSubtitle").count(), 1);
    world.end()
}

#[tokio::test(flavor = "multi_thread")]
async fn one_in_the_users_language_already_gets_no_other() -> AppResult<()> {
    let world = World::new(Some("0.1.0"))?;
    world.manner(|manner| manner.opens = Some("silent"));
    let comes = Fetch::Arriving { peers: 3 };
    *held(&world.downloads.subtitle) = Some(PlayFileState::Arriving);
    world.has(SUBTITLE, 90_000, &[], MB, comes);
    world.arrives(&[0..FILM / 2, FILM - 10 * MB..FILM], MB, comes);
    world.play(3).await?;
    world.opened(&["en", "tr"]);
    world.has(SUBTITLE, 90_000, &[0..90_000], MB, comes);
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert!(!world.heard().iter().any(|line| line["type"] == "addSubtitle"));
    world.end()
}

#[test]
fn a_late_file_is_left_out_when_the_film_has_one_or_it_is_only_the_foreign_speech() {
    assert!(episodes::is_forced("Show.E1.tr.forced.srt", "Show.E1.mkv"));
    assert!(!episodes::is_forced("Show.E1.tr.srt", "Show.E1.mkv"));
    assert!(!episodes::is_forced("Forced.Entry.tr.srt", "Forced.Entry.mkv"), "its title");
}

#[tokio::test(flavor = "multi_thread")]
async fn one_that_gets_nothing_for_long_lets_the_computer_sleep() -> AppResult<()> {
    let world = World::new(Some("0.1.0"))?;
    world.manner(|manner| manner.opens = Some("silent"));
    world.arrives(&[0..MB], 0, Fetch::Nobody);
    world.has_file()?;
    world.play(3).await?;
    let open = world.heard().into_iter().find(|line| line["type"] == "open").unwrap_or_default();
    let _asked = world.asks(&open, MB)?;
    let film = |world: &World| world.player.state().opening.as_ref().and_then(|opening| opening.film.arriving.clone());
    world.eventually("it waits", |world| film(world).is_some_and(|arriving| arriving.waits())).await?;
    assert_eq!(world.player.busy().len(), 1);
    tokio::time::sleep(Duration::from_millis(50)).await;
    if let Some(arriving) = film(&world) {
        arriving.stood_since(Instant::now().checked_sub(STILL).ok_or(AppError::Cancelled)?);
    }
    assert!(world.player.busy().is_empty());
    assert_eq!(world.player.held().len(), 1, "it is still open");
    world.arrives(&[0..2 * MB], 0, Fetch::Arriving { peers: 1 });
    world.eventually("something comes", |world| world.player.busy().len() == 1).await?;
    world.end()
}

#[tokio::test(flavor = "multi_thread")]
async fn whoever_wants_to_know_is_called_once() -> AppResult<()> {
    let world = World::new(Some("0.1.0"))?;
    world.knows_how_long();
    let call = |on| world.player.call(DownloadRef::Finished(1), id(3), on);
    let comes = Fetch::Arriving { peers: 3 };
    world.arrives(&[], 50_000, comes);
    call(true).await?;
    call(true).await?;
    world.wishes(&name(3), 0, false).await?;
    let shown = world.player.episodes(DownloadRef::Finished(1)).await?.episodes.remove(2).coming.ok_or(AppError::Cancelled)?;
    assert!(shown.called && matches!(shown.flow, Flow::In { .. } | Flow::TooSlow), "{:?}", shown.flow);

    // It is fast enough now, but a game is on.
    world.player.0.machine.game_on.store(true, Ordering::SeqCst);
    world.arrives(&[0..20 * MB, FILM - 5 * MB..FILM], 10 * MB, comes);
    tokio::time::sleep(Duration::from_millis(150)).await;
    assert!(world.notes().is_empty());
    world.player.0.machine.game_on.store(false, Ordering::SeqCst);
    world.eventually("it is called", |world| !world.notes().is_empty()).await?;
    assert_eq!(world.notes(), [CallNote::Ready { info_hash: "ab".into(), id: id(3), title: "Show S01E03".into() }]);
    assert!(world.player.0.db.run_blocking(|c| repo::calls(c))?.is_empty());
    world.eventually("nobody waits any more", |world| world.wish().is_none() && !world.player.state().following).await?;

    // Not for long unknown, only for one that is gone.
    world.arrives(&[], 50_000, comes);
    call(true).await?;
    held(&world.downloads.arrivals).clear();
    world.eventually("it is let go", |world| world.player.state().calls.is_empty()).await?;
    assert_eq!(world.notes().len(), 1);

    // Whoever opens it, or thinks better of it, is not called.
    world.arrives(&[0..20 * MB], 50_000, comes);
    call(true).await?;
    call(false).await?;
    assert!(world.player.state().calls.is_empty());
    call(true).await?;
    world.play(3).await?;
    assert!(world.player.state().calls.is_empty() && world.player.0.db.run_blocking(|c| repo::calls(c))?.is_empty());
    world.end()
}
