//! The watch catalog against a program that does not exist: nobody is asked.

use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use super::covers::Queue;
use super::model::Offer;
use super::source::{self, SPEC, Source};
use super::{read, repo};
use crate::core::db::Db;
use crate::core::error::{AppError, AppResult};
use crate::core::released_program::tests::{note, trusting};
use crate::core::sidecar::LockedBinary;
use crate::core::signed_release::Download;
use crate::core::source_tool::answer::Unreadable;
use crate::core::source_tool::run::{Failure, Progress, Running};
use crate::core::source_tool::{DAY, Machine, Outcome, SPREAD, Shelf, Why};
use crate::core::test_support::scratch;

const NOW: i64 = 1_800_000_000;

fn magnet(hash: char) -> String {
    format!("magnet:?xt=urn:btih:{}", hash.to_string().repeat(40))
}

fn answer(cursor: &str, items: &[Value]) -> Vec<u8> {
    json!({ "schema_version": 1, "cursor": cursor, "complete": true, "items": items }).to_string().into_bytes()
}

fn film(id: &str) -> Value {
    json!({ "id": id, "kind": "film", "name": format!("Film {id}"), "year": 2026, "genres": ["Dram"], "runtime_minutes": 90,
        "cover_url": format!("https://pictures.example.com/{id}.jpg"), "added_at": "2026-12-29T06:40:23Z", "magnet": magnet('a') })
}

fn series(id: &str, seasons: &Value) -> Value {
    json!({ "id": id, "kind": "series", "anime": true, "name": format!("Dizi {id}"), "seasons": seasons })
}

/// What the program says next, the last one again and again.
struct Fake {
    published: bool,
    answers: Mutex<VecDeque<Vec<u8>>>,
    asked: Mutex<Vec<String>>,
}

fn held<T>(lock: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    lock.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Machine for Fake {
    fn has_releases(&self) -> bool {
        self.published
    }

    fn local(&self) -> Option<LockedBinary> {
        None
    }

    async fn newest(&self) -> AppResult<(Vec<u8>, Vec<u8>)> {
        held(&self.asked).push("newest".into());
        Ok((note(&SPEC, "0.1.0", 1, b"program"), b"signed".to_vec()))
    }

    async fn fetch(&self, download: &Download) -> AppResult<Vec<u8>> {
        Ok(if download.name == SPEC.program { b"program".to_vec() } else { download.name.clone().into_bytes() })
    }

    fn run(&self, _: &Path, command: &str, _: &Path, _: &Running, _: &mut dyn FnMut(Progress)) -> Result<Vec<u8>, Failure> {
        held(&self.asked).push(command.into());
        if !source::Titles::ANSWERS.contains(&command) {
            return Ok(answer("", &[]));
        }
        let mut answers = held(&self.answers);
        let last = answers.len() == 1;
        let next = if last { answers.front().cloned() } else { answers.pop_front() };
        next.ok_or_else(|| Failure::Said("unreachable".into()))
    }

    fn now(&self) -> i64 {
        NOW
    }
}

struct World {
    root: PathBuf,
    db: Db,
    source: Arc<Source<Fake>>,
}

impl World {
    fn new(published: bool, answers: Vec<Vec<u8>>) -> AppResult<Self> {
        let (root, db) = (scratch("watch-source")?, Db::open_in_memory()?);
        let fake = Fake { published, answers: Mutex::new(answers.into()), asked: Mutex::default() };
        let source = Arc::new(source::open(db.clone(), fake, root.clone(), trusting, Box::new(|_| {})));
        Ok(Self { root, db, source })
    }

    async fn names(&self) -> AppResult<Vec<String>> {
        Ok(self.db.run(|c| repo::list(c, NOW)).await?.into_iter().map(|entry| entry.name).collect())
    }

    fn end(self) -> AppResult<()> {
        Ok(std::fs::remove_dir_all(self.root)?)
    }
}

/// A key without the licence and the repository of the program it belongs to is half a connection.
#[test]
fn a_connected_program_brings_its_own_licence() {
    assert!(!SPEC.is_published() || !SPEC.licence.1.contains("not connected yet"));
}

#[tokio::test]
async fn without_its_key_nothing_is_fetched_and_nothing_runs() -> AppResult<()> {
    let world = World::new(false, vec![answer("1", &[film("a")])])?;
    assert!(!world.source.connected().await? && !world.source.page_opened().await?);
    for why in [Why::Page, Why::User, Why::Daily { may_ask: true }] {
        assert_eq!(world.source.run(why).await, Outcome::Stopped);
    }
    assert!(held(&world.source.machine().asked).is_empty() && world.names().await?.is_empty());
    assert!(world.source.version().await?.is_none());
    world.end()
}

#[tokio::test]
async fn its_list_takes_the_place_of_the_one_before() -> AppResult<()> {
    let world = World::new(true, vec![answer("1", &[film("a"), film("b")]), answer("2", &[film("b"), film("c")])])?;
    assert!(world.source.page_opened().await? && !world.source.due().await?);
    assert_eq!(world.source.run(Why::Page).await, Outcome::Updated(2));
    assert_eq!(*held(&world.source.machine().asked), ["newest", "status", "sync", "catalog"]);
    assert_eq!(world.names().await?, ["Film a", "Film b"]);
    assert_eq!(world.source.run(Why::User).await, Outcome::Updated(1));
    assert_eq!(world.names().await?, ["Film b", "Film c"]);
    assert_eq!(world.source.run(Why::User).await, Outcome::Unchanged);
    let row = world.db.run(|c| repo::source_row(c)).await?;
    assert!(row.first_read_at == Some(NOW) && row.last_error.is_none() && (NOW + DAY..NOW + DAY + SPREAD).contains(&row.next_run_at));
    world.end()
}

#[tokio::test]
async fn a_failure_keeps_the_list_and_has_a_code() -> AppResult<()> {
    let world = World::new(true, vec![answer("1", &[film("a")]), answer("2", &[])])?;
    world.source.run(Why::Page).await;
    assert_eq!(world.source.run(Why::User).await, Outcome::Failed, "an empty list would empty the catalog");
    held(&world.source.machine().answers).clear();
    assert_eq!(world.source.run(Why::User).await, Outcome::Failed);
    let row = world.db.run(|c| repo::source_row(c)).await?;
    assert_eq!(row.last_error_code.map(|code| code.code).as_deref(), Some("watchSource.unreachable"));
    assert_eq!(world.names().await?, ["Film a"]);
    world.end()
}

#[test]
fn an_entry_that_does_not_fit_is_left_out_alone() -> Result<(), Unreadable> {
    let mut messy = film("m");
    messy["name"] = json!("  Kıyı \n Feneri ");
    messy["original_name"] = json!("Kıyı Feneri");
    messy["year"] = json!(12);
    messy["genres"] = json!(["Dram", " Dram ", "", "Gerilim"]);
    messy["summary"] = json!(" Bir.\r\n\r\nİki. ");
    messy["cover_url"] = json!("http://pictures.example.com/a.jpg");
    messy["added_at"] = json!("2100-01-01");
    messy["magnet"] = json!("magnet:?xt=urn:btih:short");
    messy["seasons"] = json!([{ "number": 1 }]);
    let list = read::read(&answer("1", &[json!({ "id": "x" }), json!({ "id": "y", "kind": "game", "name": "Y" }), film("a"), film("a"), messy]), NOW)?;
    assert_eq!(list.entries.iter().map(|entry| entry.id.as_str()).collect::<Vec<_>>(), ["a", "m"]);
    assert_eq!((list.entries[0].seconds, list.entries[0].added_at), (Some(5_400), Some(1_798_526_423)));
    let messy = &list.entries[1];
    assert_eq!((messy.name.as_str(), &messy.original_name, messy.year), ("Kıyı Feneri", &None, None));
    assert_eq!((messy.genres.join(","), messy.summary.as_deref()), ("Dram,Gerilim".to_owned(), Some("Bir.\n\nİki.")));
    assert!(messy.cover_url.is_none() && messy.magnet.is_none() && messy.added_at == Some(NOW) && messy.seasons.is_empty());
    Ok(())
}

#[test]
fn only_a_finished_answer_of_our_form_counts() {
    let good = String::from_utf8(answer("1", &[film("a")])).unwrap_or_default();
    let read = |text: String| read::read(text.as_bytes(), NOW).err();
    assert_eq!(read(good.clone()), None);
    assert_eq!(read(format!("\u{feff}{good}")), None, "as Windows' own tools write a file");
    assert_eq!(read(good.replace("\"complete\":true", "\"complete\":false")), Some(Unreadable::Unfinished));
    assert_eq!(read(good.replace("\"schema_version\":1", "\"schema_version\":2")), Some(Unreadable::Newer));
    assert_eq!(read(good.replace("\"items\"", "\"entries\"")), Some(Unreadable::Broken));
}

#[tokio::test]
async fn a_download_is_the_whole_the_only_part_or_the_one_that_was_chosen() -> AppResult<()> {
    let episodes = json!([{ "number": 2, "season": 1, "episodes": [{ "number": 1 }, { "number": 2, "name": "İki", "magnet": magnet('b') }] }, { "number": 1, "magnet": magnet('c') }]);
    let one = json!([{ "number": 1, "magnet": magnet('d') }]);
    let list = [film("f"), series("many", &episodes), series("one", &one), series("none", &json!([{ "number": 1, "episodes": [{ "number": 1 }] }]))];
    let world = World::new(true, vec![answer("1", &list)])?;
    world.source.run(Why::Page).await;
    let mut offers: Vec<_> = world.db.run(|c| repo::list(c, NOW)).await?.into_iter().map(|entry| (entry.id, entry.offer)).collect();
    offers.sort_by(|a, b| a.0.cmp(&b.0));
    assert_eq!(offers, [("f".into(), Offer::One), ("many".into(), Offer::Parts), ("none".into(), Offer::None), ("one".into(), Offer::One)]);

    let detail = world.db.run(|c| repo::detail(c, "many")).await?;
    assert_eq!(detail.seasons.iter().map(|season| (season.number, season.has_download)).collect::<Vec<_>>(), [(1, true), (2, false)], "in order");
    assert_eq!(detail.seasons[1].episodes.iter().map(|episode| episode.has_download).collect::<Vec<_>>(), [false, true]);
    assert!(!json!(detail).to_string().contains("magnet"), "no link reaches the page");

    for (id, season, episode, hash, title) in
        [("f", None, None, 'a', "Film f"), ("one", None, None, 'd', "Dizi one S01"), ("many", Some(1), None, 'c', "Dizi many S01"), ("many", Some(2), Some(2), 'b', "Dizi many S02E02")]
    {
        assert_eq!(world.db.run(move |c| repo::download(c, id, season, episode)).await?, (magnet(hash), title.to_owned()));
    }
    for (id, season, episode) in [("many", None, None), ("many", Some(2), None), ("many", Some(2), Some(1)), ("none", None, None), ("f", Some(1), None), ("gone", None, None)] {
        assert!(matches!(world.db.run(move |c| repo::download(c, id, season, episode)).await, Err(AppError::NotFound(_))), "{id} {season:?} {episode:?}");
    }
    world.end()
}

#[tokio::test]
async fn a_cover_stays_as_long_as_its_address() -> AppResult<()> {
    let mut moved = film("a");
    moved["cover_url"] = json!("https://pictures.example.com/new.jpg");
    let world = World::new(true, vec![answer("1", &[film("a"), film("b")]), answer("2", &[film("a"), film("b")]), answer("3", &[moved, film("b")])])?;
    let covers = async || -> AppResult<Vec<_>> { Ok(world.db.run(|c| repo::list(c, NOW)).await?.into_iter().map(|entry| (entry.cover_path, entry.cover_waits)).collect()) };
    world.source.run(Why::Page).await;
    assert_eq!(covers().await?, [(None, true), (None, true)]);
    world
        .db
        .run(|c| {
            repo::set_cover(c, "a", "https://pictures.example.com/a.jpg", Some("a.jpg"), NOW)?;
            repo::set_cover(c, "b", "https://pictures.example.com/b.jpg", None, NOW)?;
            repo::set_cover(c, "b", "https://pictures.example.com/older.jpg", Some("x.jpg"), NOW)
        })
        .await?;
    let had = [(Some("a.jpg".to_owned()), false), (None, false)];
    assert_eq!(covers().await?, had);
    world.source.run(Why::User).await;
    assert_eq!(covers().await?, had);
    world.source.run(Why::User).await;
    assert_eq!(covers().await?, [(None, true), (None, false)], "another address is another picture");
    assert!(world.db.run(|c| repo::list(c, NOW + 8 * DAY)).await?[1].cover_waits, "asked for again after a week");
    world.end()
}

#[test]
fn only_what_is_on_screen_waits_for_its_cover() {
    let (mut queue, now) = (Queue::default(), Instant::now());
    let ids = |range: std::ops::Range<u32>| range.map(|id| id.to_string()).collect::<Vec<_>>();
    queue.show(ids(0..10), now);
    let begun: Vec<_> = std::iter::from_fn(|| queue.next()).collect();
    assert_eq!(begun, ids(0..6));
    queue.show(ids(5..8), now);
    queue.finish("0", true, now);
    queue.finish("1", false, now);
    assert_eq!(std::iter::from_fn(|| queue.next()).collect::<Vec<_>>(), ["6", "7"], "not the one that is on its way");
    queue.show(ids(0..1), now);
    assert_eq!(queue.next(), None);
    queue.finish("2", false, now);
    queue.show(ids(0..1), now + Duration::from_secs(600));
    assert_eq!(queue.next().as_deref(), Some("0"), "a failure is tried again after a while");
}

#[tokio::test]
async fn what_the_program_says_of_each_episode_reaches_its_page() -> AppResult<()> {
    let seasons = json!([
        { "number": 1, "magnet": magnet('c'), "magnet_span": { "first": 1, "last": 2 }, "episodes": [
            { "number": 1, "released_at": "2026-12-01T10:00:00Z", "quality": "1080p", "size": 1_400_000_000_u64, "magnet": magnet('d') },
            { "number": 2, "released_at": "2099-01-01T00:00:00Z", "quality": "a very long quality text", "size": 0 }
        ] },
        { "number": 2, "magnet_span": { "first": 1, "last": 12 }, "episodes": [{ "number": 1 }] },
        { "number": 3, "magnet": magnet('e'), "magnet_span": { "first": 9, "last": 2 } }
    ]);
    let world = World::new(true, vec![answer("1", &[series("s", &seasons), film("f")])])?;
    world.source.run(Why::Page).await;
    let mut cards: Vec<_> = world.db.run(|c| repo::list(c, NOW)).await?.into_iter().map(|e| (e.id, e.episodes, e.batch)).collect();
    cards.sort();
    assert_eq!(cards, [("f".into(), 0, false), ("s".into(), 3, true)]);

    let detail = world.db.run(|c| repo::detail(c, "s")).await?;
    let spans: Vec<_> = detail.seasons.iter().map(|season| season.batch_span.map(|span| (span.first, span.last))).collect();
    assert_eq!(spans, [Some((1, 2)), None, None], "a span needs its magnet, and goes forwards");
    let first = &detail.seasons[0].episodes[0];
    assert_eq!((first.released_at, first.quality.as_deref(), first.bytes), (Some(1_796_119_200), Some("1080p"), Some(1_400_000_000)));
    let second = &detail.seasons[0].episodes[1];
    assert_eq!((second.released_at, second.quality.as_deref(), second.bytes), (Some(NOW), Some("a very long qual"), None), "not in the future, cut, no empty size");
    world.end()
}

#[test]
fn seasons_stored_before_the_new_fields_are_read_as_they_are() -> Result<(), serde_json::Error> {
    let old: Vec<read::Season> = serde_json::from_str(r#"[{"number":1,"magnet":null,"episodes":[{"number":1,"name":null,"seconds":null,"magnet":null}]}]"#)?;
    assert_eq!((old[0].span, old[0].episodes[0].released_at, old[0].episodes[0].bytes), (None, None, None));
    Ok(())
}
