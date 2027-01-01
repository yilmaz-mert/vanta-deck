//! The player against a machine that starts no program: a thread that answers
//! the way Emaki does.

use std::sync::atomic::Ordering;
use std::sync::mpsc;

use serde_json::{Value, json};

use super::super::model::Hdr;
use super::super::release::SPEC;
use super::*;
use crate::core::error::ErrorCode;
use crate::core::playable::{Arrival, Fetch, FileRef, Listing, PlayFile, PlayRole, Supply, Wish};
use crate::core::released_program::tests::{note, put, trusting};
use crate::core::test_support::scratch;

#[expect(clippy::single_range_in_vec_init, reason = "the one part that is there")]
#[path = "arriving_tests.rs"]
mod arriving;

const NOW: i64 = 1_800_000_000;

/// How the one that is started next behaves.
#[derive(Clone)]
struct Manner {
    contract: u32,
    engine: &'static str,
    kept: Value,
    /// Answers `open` with this, for the id it was given.
    opens: Option<&'static str>,
    /// Answers `prepareEngine`.
    fetches: Vec<Value>,
    /// Answers nothing any more, from now on.
    deaf: bool,
}

type Tell = Arc<Mutex<Hear>>;

struct Fake {
    manner: Arc<Mutex<Manner>>,
    /// What it was told, in order.
    heard: Arc<Mutex<Vec<Value>>>,
    /// The processes: the program's version, and how to speak as it.
    started: Mutex<Vec<(String, Tell)>>,
    newest: Mutex<Option<(String, &'static str)>>,
    releases: bool,
    /// Nobody answers there.
    offline: std::sync::atomic::AtomicBool,
    shown: Mutex<Vec<PlayerState>>,
    notes: Mutex<Vec<CallNote>>,
    /// Something is on the whole screen.
    game_on: std::sync::atomic::AtomicBool,
}

fn held<T>(lock: &Mutex<T>) -> MutexGuard<'_, T> {
    lock.lock().unwrap_or_else(PoisonError::into_inner)
}

fn speak(tell: &Tell, line: Option<&Value>) {
    (held(tell))(line.map(|line| line.to_string().into_bytes()).as_deref(), Instant::now());
}

impl Machine for Fake {
    async fn newest(&self) -> AppResult<(Vec<u8>, Vec<u8>)> {
        if self.offline.load(std::sync::atomic::Ordering::SeqCst) {
            std::future::pending::<()>().await;
        }
        let newest = held(&self.newest).clone().ok_or(crate::core::net::NetError::Connect)?;
        Ok((note(&SPEC, &newest.0, 1, newest.1.as_bytes()), b"signed".to_vec()))
    }

    async fn fetch(&self, download: &Download) -> AppResult<Vec<u8>> {
        let program = held(&self.newest).as_ref().map(|(_, program)| program.as_bytes().to_vec()).unwrap_or_default();
        Ok(if download.name == SPEC.program { program } else { download.name.clone().into_bytes() })
    }

    fn local(&self) -> Option<LockedBinary> {
        None
    }

    fn has_releases(&self) -> bool {
        self.releases
    }

    fn start(&self, program: &Path, _: &Path, hear: Hear) -> io::Result<Input> {
        let version = program.parent().and_then(Path::file_name).map(|name| name.to_string_lossy().into_owned()).unwrap_or_default();
        let tell: Tell = Arc::new(Mutex::new(hear));
        held(&self.started).push((version, tell.clone()));
        let (input, lines) = mpsc::channel::<Vec<u8>>();
        let (manner, now, heard) = (held(&self.manner).clone(), self.manner.clone(), self.heard.clone());
        std::thread::spawn(move || {
            for line in lines {
                let asked: Value = serde_json::from_slice(&line).unwrap_or_default();
                held(&heard).push(asked.clone());
                if held(&now).deaf {
                    continue;
                }
                match asked["type"].as_str() {
                    Some("hello") => speak(&tell, Some(&json!({ "type": "ready", "contract": manner.contract, "version": "0.1.0", "engine": manner.engine, "kept": manner.kept }))),
                    Some("prepareEngine") => manner.fetches.iter().for_each(|line| speak(&tell, Some(line))),
                    Some("open") => match manner.opens {
                        Some("opened") => speak(&tell, Some(&json!({ "type": "opened", "id": asked["id"], "duration": 3000.0, "tracks": [] }))),
                        Some("silent") | None => {}
                        Some(code) => speak(&tell, Some(&json!({ "type": "failed", "id": asked["id"], "code": code }))),
                    },
                    _ => {}
                }
            }
            speak(&tell, None);
        });
        Ok(input)
    }

    fn now(&self) -> i64 {
        NOW
    }

    fn locale(&self) -> Locale {
        Locale::Tr
    }

    fn screen(&self) -> Option<String> {
        Some(r"\\.\DISPLAY2".into())
    }

    fn tell(&self, state: PlayerState) {
        held(&self.shown).push(state);
    }

    fn may_call(&self) -> bool {
        !self.game_on.load(Ordering::SeqCst)
    }

    fn call(&self, note: CallNote) {
        held(&self.notes).push(note);
    }
}

/// The torrent module: the states and the parts of `E01`…, each 9 bytes long unless `arrives` says more.
#[derive(Clone, Default)]
struct Downloads {
    folder: PathBuf,
    states: Arc<Mutex<Vec<PlayFileState>>>,
    /// By the file's name.
    arrivals: Arc<Mutex<HashMap<String, Arrival>>>,
    wishes: Arc<Mutex<Vec<Option<Wish>>>>,
    /// A subtitle file of the third episode, once somebody says how it stands.
    subtitle: Arc<Mutex<Option<PlayFileState>>>,
    /// One for the foreign speech only is there as well.
    forced: Arc<std::sync::atomic::AtomicBool>,
}

const SUBTITLE: &str = "Show.S01E03.tr.srt";

impl Supply for Downloads {
    fn of(&self, _: &DownloadRef) -> AppResult<Playable> {
        let file = |listed: String, state, role| PlayFile { path: self.folder.join(&listed), listed, bytes: 9, role, state };
        let mut files: Vec<PlayFile> = held(&self.states).iter().enumerate().map(|(number, state)| file(format!("Show.S01E0{}.mkv", number + 1), *state, PlayRole::Video)).collect();
        files.extend(held(&self.subtitle).map(|state| file(SUBTITLE.into(), state, PlayRole::Subtitle)));
        if self.forced.load(Ordering::SeqCst) {
            files.push(file("Show.S01E03.tr.forced.srt".into(), PlayFileState::Ready, PlayRole::Subtitle));
        }
        Ok(Playable { info_hash: "ab".into(), name: "Show".into(), shares_folder: false, files })
    }

    fn all(&self) -> AppResult<Listing> {
        Ok(Listing::default())
    }

    fn arrival(&self, file: &FileRef) -> AppResult<Arrival> {
        held(&self.arrivals).get(&file.listed).cloned().ok_or(AppError::NotFound("file".into()))
    }

    fn want(&self, wish: Option<Wish>) {
        let mut wishes = held(&self.wishes);
        if wishes.last() != Some(&wish) {
            wishes.push(wish);
        }
    }
}

struct World {
    root: PathBuf,
    player: Player<Fake>,
    /// The states of `E01`…, as the torrent module would say them.
    files: Arc<Mutex<Vec<PlayFileState>>>,
    holders: HeldFolders,
    downloads: Downloads,
}

const ENGINE_READY: fn() -> Vec<Value> = || vec![json!({ "type": "engine", "state": "fetching", "done": 5, "total": 10 }), json!({ "type": "engine", "state": "ready", "done": 10, "total": 10 })];

impl World {
    /// Three episodes; the player is installed in `version`.
    fn new(version: Option<&str>) -> AppResult<Self> {
        let root = scratch("player")?;
        let fake = Fake {
            manner: Arc::new(Mutex::new(Manner { contract: 1, engine: "ready", kept: json!([]), opens: Some("opened"), fetches: ENGINE_READY(), deaf: false })),
            heard: Arc::default(),
            started: Mutex::default(),
            newest: Mutex::new(Some(("0.1.0".into(), "first"))),
            releases: true,
            offline: Default::default(),
            shown: Mutex::default(),
            notes: Mutex::default(),
            game_on: Default::default(),
        };
        if let Some(version) = version {
            put(&Package::new(&SPEC, root.clone(), trusting), version, "first")?;
        }
        let states = Arc::new(Mutex::new(vec![PlayFileState::Ready, PlayFileState::Ready, PlayFileState::Arriving]));
        let (films, holders) = (PlayableFiles::default(), HeldFolders::default());
        let downloads = Downloads { folder: root.join("films"), states: states.clone(), ..Downloads::default() };
        films.answer_with(downloads.clone());
        let player = Player::open(fake, Db::open_in_memory()?, films, holders.clone(), root.clone(), trusting)?;
        let watched = player.clone();
        holders.watch(move || Ok(watched.held()));
        Ok(Self { root, player, files: states, holders, downloads })
    }

    fn manner(&self, change: impl FnOnce(&mut Manner)) {
        change(&mut held(&self.player.0.machine.manner));
    }

    async fn play(&self, episode: usize) -> AppResult<()> {
        self.player.play(DownloadRef::Finished(1), Some(id(episode))).await
    }

    /// As the process that runs now. Waits until it was taken in: this is the thread that hears it.
    fn says(&self, line: Value) {
        let tell = held(&self.player.0.machine.started).last().map(|(_, tell)| tell.clone());
        if let Some(tell) = tell {
            speak(&tell, Some(&line));
        }
    }

    /// What it was told since the last time, but greetings.
    fn told(&self) -> Vec<Value> {
        std::mem::take(&mut *held(&self.player.0.machine.heard)).into_iter().filter(|line| line["type"] != "hello").collect()
    }

    async fn eventually(&self, what: &str, is: impl Fn(&Self) -> bool) -> AppResult<()> {
        for _ in 0..300 {
            if is(self) {
                return Ok(());
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        Err(io::Error::other(format!("it did not happen: {what}")).into())
    }

    fn end(self) -> AppResult<()> {
        self.player.close();
        // The last thread may still hold the program for a moment.
        for _ in 0..50 {
            if std::fs::remove_dir_all(&self.root).is_ok() {
                break;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        Ok(())
    }
}

fn id(episode: usize) -> String {
    crate::modules::media::names::id_of("ab", &format!("Show.S01E0{episode}.mkv"))
}

fn code<T>(done: AppResult<T>) -> Option<String> {
    done.err().and_then(|err| err.code()).map(|ErrorCode { code, .. }| code)
}

fn position(episode: usize, at: f64, paused: bool, watched: bool) -> Value {
    json!({ "type": "position", "id": id(episode), "position": at, "duration": 3000.0, "paused": paused, "watched": watched })
}

fn ended(episode: usize, reason: &str, at: f64, watched: bool) -> Value {
    json!({ "type": "ended", "id": id(episode), "reason": reason, "position": at, "duration": 3000.0, "watched": watched })
}

#[tokio::test]
async fn an_episode_opens_where_it_was_left_and_the_next_one_follows() -> AppResult<()> {
    let world = World::new(Some("0.1.0"))?;
    world.play(1).await?;
    let told = world.told();
    let open = &told[0];
    assert_eq!((told.len(), open["title"].as_str(), open["resume"].is_null()), (1, Some("Show S01E01"), true));
    assert_eq!((open["next"]["id"].as_str(), open["screen"].as_str()), (Some(id(2).as_str()), Some(r"\\.\DISPLAY2")));
    assert!(open["audio"].is_null() && open["subtitleLanguages"].is_null(), "what the greeting said counts");
    assert_eq!(world.player.busy(), [BusyItem { kind: BusyKind::Watching, title: "Show S01E01".into() }]);

    world.says(position(1, 700.0, false, false));
    let list = world.player.episodes(DownloadRef::Finished(1)).await?;
    assert_eq!(list.episodes.iter().map(|e| (e.playing, e.position)).collect::<Vec<_>>(), [(true, Some(700.0)), (false, None), (false, None)]);
    world.says(ended(1, "closed", 705.0, false));
    world.says(json!({ "type": "windowClosed" }));
    assert!(world.player.busy().is_empty() && world.holders.current()?.is_empty());
    world.play(1).await?;
    let told = world.told();
    assert_eq!(told[0], json!({ "type": "forget", "ids": [id(1)] }), "it is in our database now");
    assert_eq!(told[1]["resume"], json!({ "position": 705.0, "stoppedAt": NOW }));

    // Its credits run, and the user wants the next one.
    world.says(position(1, 2900.0, false, true));
    world.says(json!({ "type": "nextWanted", "id": id(1), "next": id(2) }));
    world.eventually("the next one opens", |world| world.player.shown().playing.is_some_and(|now| now.id == id(2))).await?;
    world.says(ended(1, "replaced", 2900.0, true));
    let list = world.player.episodes(DownloadRef::Finished(1)).await?;
    assert_eq!(list.episodes.iter().map(|e| (e.watched, e.playing, e.state)).collect::<Vec<_>>(), [(true, false, EpisodeState::Ready), (false, true, EpisodeState::Ready), (false, false, EpisodeState::Arriving)]);
    assert_eq!(list.up_next, Some(id(2)));
    assert_eq!(held(&world.player.0.machine.started).len(), 1, "one process for all of it");
    world.end()
}

#[tokio::test]
async fn a_film_stays_in_its_window_after_its_end() -> AppResult<()> {
    let world = World::new(Some("0.1.0"))?;
    world.play(1).await?;
    world.says(ended(1, "finished", 3000.0, true));
    assert!(world.player.shown().playing.is_none() && world.player.held().len() == 1, "over, but its file is still open");
    // Pause on the last picture is not going back.
    world.says(position(1, 3000.0, true, false));
    assert!(world.player.shown().playing.is_none());
    world.says(position(1, 2000.0, false, true));
    assert!(world.player.shown().playing.is_some_and(|now| !now.paused));

    // The player counts ten seconds down before it asks for the next one.
    world.says(ended(1, "finished", 3000.0, true));
    world.says(json!({ "type": "nextWanted", "id": id(1), "next": id(2) }));
    world.eventually("the next one opens", |world| world.player.shown().playing.is_some_and(|now| now.id == id(2))).await?;
    assert_eq!(world.player.held().len(), 1);

    // Dragged to its end is not watched, but it is not gone on with there either.
    world.says(ended(2, "finished", 3000.0, false));
    world.says(json!({ "type": "windowClosed" }));
    assert!(world.player.held().is_empty());
    let list = world.player.episodes(DownloadRef::Finished(1)).await?;
    assert_eq!(list.episodes.iter().map(|e| (e.watched, e.position)).collect::<Vec<_>>(), [(true, None), (false, None), (false, None)]);
    world.end()
}

#[tokio::test]
async fn taking_back_what_was_said_starts_at_the_first_episode() -> AppResult<()> {
    let world = World::new(Some("0.1.0"))?;
    let all = [id(1), id(2)];
    for watched in [true, false] {
        world.player.mark(&all, watched)?;
    }
    assert_eq!(world.player.episodes(DownloadRef::Finished(1)).await?.up_next, Some(id(1)), "never opened");
    for (episode, position) in [(1, 2990.0), (2, 2995.0)] {
        world.player.put(&id(episode), Some(Reached { position, duration: Some(3000.0), finished: true, watched: true, by_user: false }))?;
    }
    world.player.mark(&all, false)?;
    assert_eq!(world.player.episodes(DownloadRef::Finished(1)).await?.up_next, Some(id(1)), "to see all of it again");
    world.end()
}

#[tokio::test]
async fn what_somebody_says_of_the_open_film_counts() -> AppResult<()> {
    let world = World::new(Some("0.1.0"))?;
    let of = |world: &World| world.player.places(&[id(1)]).map(|places| places.get(&id(1)).map(|place| (place.position, place.finished, place.watched)));
    let closed = |world: &World, at: f64, watched: bool| {
        world.says(ended(1, "closed", at, watched));
        world.says(json!({ "type": "windowClosed" }));
    };
    world.play(1).await?;
    world.says(position(1, 700.0, true, false));
    world.player.mark(&[id(1)], true)?;
    assert_eq!(of(&world)?, Some((700.0, true, true)));
    closed(&world, 705.0, false);
    assert_eq!(of(&world)?, Some((705.0, true, true)), "closing it takes nothing back");
    assert_eq!(world.player.episodes(DownloadRef::Finished(1)).await?.up_next, Some(id(2)));

    // In its credits, and not seen.
    world.play(1).await?;
    world.says(position(1, 2900.0, false, true));
    world.player.mark(&[id(1)], false)?;
    world.says(position(1, 2910.0, true, true));
    assert_eq!(of(&world)?, None);
    closed(&world, 2912.0, true);
    assert_eq!(of(&world)?, None, "as if it was never opened");
    // The player kept what it thinks, and says so when it is greeted for the next one.
    world.play(1).await?;
    world.says(position(1, 2900.0, false, true));
    world.player.mark(&[id(1)], false)?;
    world.manner(|manner| manner.kept = json!([{ "id": id(1), "position": 2911.0, "duration": 3000.0, "watched": true, "at": NOW + 5 }]));
    world.play(2).await?;
    world.manner(|manner| manner.kept = json!([]));
    assert_eq!(of(&world)?, None, "nobody asked the player");

    // What is played after it was said is seen all the same, to its credits or to its end.
    for (reason, at) in [("closed", 2950.0), ("finished", 3000.0)] {
        world.play(1).await?;
        world.says(position(1, 1000.0, false, false));
        world.player.mark(&[id(1)], false)?;
        world.says(ended(1, reason, at, true));
        world.says(json!({ "type": "windowClosed" }));
        assert_eq!(of(&world)?, Some((at, true, true)), "{reason}");
    }
    world.end()
}

#[tokio::test]
async fn one_that_is_asked_for_twice_is_not_lost() -> AppResult<()> {
    let world = World::new(Some("0.1.0"))?;
    world.manner(|manner| manner.opens = Some("silent"));
    let (first, second) = tokio::join!(world.play(1), async {
        let _ = world.eventually("the first", |world| !world.player.held().is_empty()).await;
        let asked = || held(&world.player.0.machine.heard).iter().filter(|line| line["type"] == "open").count();
        let answers = async {
            let _ = world.eventually("both", |_| asked() == 2).await;
            world.says(json!({ "type": "opened", "id": id(1), "duration": 3000.0 }));
            world.says(ended(1, "replaced", 0.0, false));
            world.says(json!({ "type": "opened", "id": id(1), "duration": 3000.0 }));
        };
        tokio::join!(world.play(1), answers).0
    });
    first?;
    second?;
    assert!(world.player.shown().playing.is_some_and(|now| now.id == id(1)));
    world.end()
}

#[tokio::test]
async fn the_next_episode_is_offered_once_it_has_arrived() -> AppResult<()> {
    let world = World::new(Some("0.1.0"))?;
    world.play(2).await?;
    assert!(world.told()[0]["next"].is_null());
    held(&world.files)[2] = PlayFileState::Checking;
    assert_eq!(code(world.play(3).await).as_deref(), Some("player.notReady"));
    held(&world.files)[2] = PlayFileState::Arriving;
    tokio::time::sleep(TEND * 4).await;
    assert!(world.told().is_empty());
    held(&world.files)[2] = PlayFileState::Ready;
    world.eventually("it is said", |world| !held(&world.player.0.machine.heard).is_empty()).await?;
    tokio::time::sleep(TEND * 4).await;
    assert_eq!(world.told(), [json!({ "type": "next", "id": id(2), "next": { "id": id(3), "title": "Show S01E03" } })], "once");
    world.end()
}

#[tokio::test]
async fn a_film_that_is_open_or_moved_is_protected() -> AppResult<()> {
    let world = World::new(Some("0.1.0"))?;
    let file = world.root.join("films").join("Show.S01E01.mkv");
    let moved = Arc::new(Mutex::new(Some(Held { folder: world.root.join("films"), hold: Hold::InUse(Holder::Install) })));
    let said = moved.clone();
    world.holders.watch(move || Ok(held(&said).iter().cloned().collect()));
    assert_eq!(code(world.play(1).await).as_deref(), Some("player.inUse"));
    assert!(world.told().is_empty() && world.player.held().is_empty());
    // A download that still runs, or is shared, does not stand in the way.
    *held(&moved) = Some(Held { folder: world.root.join("films"), hold: Hold::InUse(Holder::Sharing) });
    world.play(1).await?;
    assert_eq!(world.player.held(), [Held { folder: file, hold: Hold::InUse(Holder::Watching) }]);
    world.end()
}

#[tokio::test]
async fn what_does_not_open_says_why_and_leaves_nothing_behind() -> AppResult<()> {
    let world = World::new(Some("0.1.0"))?;
    world.manner(|manner| manner.opens = Some("cannotPlay"));
    assert_eq!(code(world.play(1).await).as_deref(), Some("player.cannotPlay"));
    assert!(world.player.busy().is_empty() && world.player.held().is_empty());
    world.player.leave();

    // The user closes the window before the film is there.
    world.manner(|manner| manner.opens = Some("silent"));
    let (done, ()) = tokio::join!(world.play(1), async {
        let _ = world.eventually("it is asked for", |world| !world.player.held().is_empty()).await;
        world.says(json!({ "type": "windowClosed" }));
    });
    done?;
    assert!(world.player.held().is_empty(), "no failure, and nothing is held");

    // Another one is asked for meanwhile: the first one is not a failure either.
    let (first, second) = tokio::join!(world.play(1), async {
        let _ = world.eventually("the first", |world| !world.player.held().is_empty()).await;
        let second = world.play(2);
        let shown = async {
            let _ = world.eventually("the second", |world| world.player.held().iter().any(|held| held.folder.ends_with("Show.S01E02.mkv"))).await;
            world.says(json!({ "type": "opened", "id": id(1), "duration": null }));
            world.says(json!({ "type": "opened", "id": id(2), "duration": null }));
        };
        tokio::join!(second, shown).0
    });
    first?;
    second?;
    assert_eq!(world.player.shown().playing.map(|now| now.id), Some(id(2)));

    // The process is gone without a word.
    world.says(position(2, 640.0, false, false));
    let tell = held(&world.player.0.machine.started).last().map(|(_, tell)| tell.clone());
    if let Some(tell) = tell {
        speak(&tell, None);
    }
    assert!(world.player.busy().is_empty() && world.player.shown().playing.is_none());
    let list = world.player.episodes(DownloadRef::Finished(1)).await?;
    assert_eq!(list.episodes[1].position, Some(640.0));
    assert_eq!(code(world.play(2).await), Some("player.failed".into()), "it never opens this time");
    world.end()
}

#[tokio::test]
async fn the_first_time_it_is_set_up_only_when_the_user_says_so() -> AppResult<()> {
    let world = World::new(None)?;
    world.manner(|manner| manner.engine = "missing");
    assert_eq!(code(world.play(1).await).as_deref(), Some("player.setupNeeded"));
    assert!(held(&world.player.0.machine.started).is_empty(), "nothing was downloaded or started");
    assert!(world.player.shown().available && !world.player.shown().ready);
    // The one that is tried ends before it gets its name; the next one is told to fetch mpv.
    world.player.install().await?;
    assert_eq!(held(&world.player.0.machine.started).iter().map(|(version, _)| version.as_str()).collect::<Vec<_>>(), ["0.1.0.new", "0.1.0"]);
    let steps: Vec<_> = held(&world.player.0.machine.shown).iter().filter_map(|state| state.step).collect();
    for step in [PlayerStep::Program, PlayerStep::Starting, PlayerStep::Engine { done: 5, total: 10 }] {
        assert!(steps.contains(&step), "{steps:?}");
    }
    let shown = world.player.shown();
    assert_eq!((shown.ready, shown.step, shown.problem, shown.version.as_deref()), (true, None, None, Some("0.1.0")));
    world.end()
}

#[tokio::test]
async fn a_setup_that_fails_says_why() -> AppResult<()> {
    let world = World::new(None)?;
    world.manner(|manner| {
        manner.engine = "missing";
        manner.fetches = vec![json!({ "type": "engine", "state": "fetching", "done": 0, "total": 10 }), json!({ "type": "failed", "id": null, "code": "network" }), json!({ "type": "engine", "state": "missing", "done": 0, "total": 10 })];
    });
    assert_eq!(code(world.player.install().await).as_deref(), Some("player.engineNetwork"));
    let problem = |world: &World| world.player.shown().problem.and_then(|problem| problem.code).map(|code| code.code);
    assert_eq!(problem(&world).as_deref(), Some("player.engineNetwork"));
    world.player.leave();
    world.manner(|manner| manner.contract = 2);
    assert_eq!(code(world.player.install().await).as_deref(), Some("player.needsApp"));
    world.end()?;

    let world = World::new(None)?;
    world.manner(|manner| manner.contract = 2);
    assert_eq!(code(world.player.install().await).as_deref(), Some("player.failed"), "a release that talks otherwise than its note says");
    assert!(world.player.shown().version.is_none());
    world.end()
}

#[tokio::test]
async fn a_new_version_takes_over_while_nobody_watches() -> AppResult<()> {
    let world = World::new(Some("0.1.0"))?;
    *held(&world.player.0.machine.newest) = Some(("0.2.0".into(), "second"));
    world.play(1).await?;
    assert!(!world.player.may_update());
    world.says(ended(1, "closed", 1.0, false));
    world.says(json!({ "type": "windowClosed" }));
    world.eventually("it leaves by itself", |world| world.player.may_update()).await?;
    world.player.look_for_update().await;
    assert_eq!(world.player.shown().version.as_deref(), Some("0.2.0"));
    assert!(!world.root.join("0.1.0").exists() && world.root.join("0.2.0").exists());
    world.end()
}

#[tokio::test]
async fn a_film_does_not_wait_for_an_update_nobody_asked_for() -> AppResult<()> {
    let world = World::new(Some("0.1.0"))?;
    world.player.0.machine.offline.store(true, std::sync::atomic::Ordering::SeqCst);
    let ((), opened) = tokio::join!(world.player.look_for_update(), async {
        tokio::time::sleep(Duration::from_millis(50)).await;
        tokio::time::timeout(Duration::from_secs(5), world.play(1)).await
    });
    opened.map_err(io::Error::other)??;
    assert!(world.player.shown().playing.is_some());
    world.end()
}

#[tokio::test]
async fn places_kept_without_us_are_taken_over() -> AppResult<()> {
    let world = World::new(Some("0.1.0"))?;
    world.manner(|manner| manner.kept = json!([{ "id": id(1), "position": 1500.0, "duration": 3000.0, "watched": false, "at": NOW - 60 }]));
    world.play(1).await?;
    let told = world.told();
    assert_eq!(told[0], json!({ "type": "forget", "ids": [id(1)] }));
    assert_eq!(told[1]["resume"]["position"], 1500.0);
    world.end()?;

    // The first one was watched to its end while the app was closed.
    let kept = json!([{ "id": id(1), "position": 3000.0, "duration": 3000.0, "watched": true, "at": NOW - 60 }]);
    let world = World::new(Some("0.1.0"))?;
    world.player.set_ready(true)?;
    world.manner(|manner| manner.kept = kept.clone());
    let list = world.player.episodes(DownloadRef::Finished(1)).await?;
    assert_eq!((list.episodes[0].watched, list.up_next), (true, Some(id(2))), "the list knows it");
    world.end()?;

    let world = World::new(Some("0.1.0"))?;
    world.manner(|manner| manner.kept = kept);
    world.player.play(DownloadRef::Finished(1), None).await?;
    assert_eq!(world.player.shown().playing.map(|now| now.id), Some(id(2)), "the one that is next is picked after that");
    world.end()
}

#[tokio::test]
async fn settings_and_picked_languages_are_said() -> AppResult<()> {
    let world = World::new(Some("0.1.0"))?;
    world.play(1).await?;
    let greeting = held(&world.player.0.machine.heard)[0].clone();
    let settings = |audio: Value, subtitles: Value, hdr: &str, scale: f64| json!({ "ui": "tr", "audio": audio, "subtitles": subtitles, "hdr": hdr, "subtitleScale": scale, "subtitlePosition": 100.0, "mediaControls": true });
    assert_eq!(greeting["settings"], settings(json!([]), json!(["tr"]), "auto", 1.0));

    // Changed in the player, then something else on the page: neither is lost.
    world.says(json!({ "type": "settingsChanged", "hdr": "off", "subtitleScale": 1.4, "subtitlePosition": 100.0 }));
    assert_eq!(world.player.shown().settings.hdr, Hdr::Off);
    world.told();
    world.player.set_settings(PlayerSettingsPatch { audio: Some(vec!["ja".into()]), ..PlayerSettingsPatch::default() }).await?;
    world.eventually("it is said", |world| !held(&world.player.0.machine.heard).is_empty()).await?;
    let mut said = settings(json!(["ja"]), json!(["tr"]), "off", 1.4);
    said["type"] = "settings".into();
    assert_eq!(world.told(), [said]);

    // Picked in the player's menu: it goes for the whole series. What was not picked stays with the settings.
    let picked = |audio: Value, subtitle: Value| json!({ "type": "tracksChanged", "id": id(1), "audio": audio, "subtitle": subtitle });
    let english = json!({ "id": 2, "kind": "audio", "language": "en" });
    world.says(picked(english.clone(), Value::Null));
    world.play(2).await?;
    let open = world.told().remove(0);
    assert_eq!((&open["audio"], &open["subtitleLanguages"]), (&json!(["en", "ja"]), &Value::Null));
    world.play(1).await?;
    world.says(picked(english.clone(), json!({ "id": 5, "kind": "sub", "language": "tr" })));
    world.says(picked(english, Value::Null));
    world.told();
    world.play(2).await?;
    assert_eq!(world.told().pop().map(|open| open["subtitleLanguages"].clone()), Some(json!(["none"])), "they were turned off");
    world.end()
}

#[tokio::test]
async fn a_film_that_stands_still_for_long_lets_the_computer_sleep() -> AppResult<()> {
    let world = World::new(Some("0.1.0"))?;
    world.play(1).await?;
    world.says(position(1, 60.0, true, false));
    assert_eq!(world.player.busy().len(), 1);
    if let Some(playing) = &mut world.player.state().playing {
        playing.paused = Instant::now().checked_sub(STILL);
    }
    assert!(world.player.busy().is_empty());
    assert_eq!(world.player.held().len(), 1, "but its file is still open");
    world.says(position(1, 61.0, false, false));
    assert_eq!(world.player.busy().len(), 1);
    world.end()
}

#[tokio::test]
async fn one_that_answers_no_more_does_not_hold_its_film_for_ever() -> AppResult<()> {
    let world = World::new(Some("0.1.0"))?;
    world.play(1).await?;
    world.says(position(1, 60.0, false, false));
    world.manner(|manner| manner.deaf = true);
    assert_eq!(code(world.play(2).await).as_deref(), Some("player.failed"));
    assert!(world.player.busy().is_empty() && world.player.held().is_empty() && world.player.shown().playing.is_none());
    world.manner(|manner| manner.deaf = false);
    world.play(2).await?;
    assert_eq!(held(&world.player.0.machine.started).len(), 2);
    world.end()
}

#[tokio::test]
async fn the_end_of_the_app_keeps_the_place_and_starts_nothing_more() -> AppResult<()> {
    let world = World::new(Some("0.1.0"))?;
    world.play(1).await?;
    world.says(position(1, 60.0, false, false));
    if let Some(playing) = &mut world.player.state().playing {
        playing.position = 90.0;
    }
    world.told();
    world.player.close();
    assert!(world.told().is_empty(), "it is not told to close the film");
    let list = world.player.episodes(DownloadRef::Finished(1)).await?;
    assert_eq!(list.episodes[0].position, Some(90.0));
    assert!(matches!(world.play(1).await, Err(AppError::Cancelled)));
    assert_eq!(held(&world.player.0.machine.started).len(), 1);
    world.end()
}
