//! The player's one process, what is open in it, and what it tells us.
//!
//! What Emaki says arrives on the thread that reads it ([`Player::heard`]), in
//! order; whoever waits for an answer looks at the state again after each
//! line. The state's lock is never held while something blocks.
//!
//! A whole file is opened from the disk. One that still arrives is handed to
//! the player by our own server; what that takes is in [`arriving`].

#[path = "arriving.rs"]
mod arriving;

use std::collections::HashMap;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use tokio::sync::{oneshot, watch};

use super::contract::{CONTRACT, EngineState, Event, Kept, Next, Open, Request, Resume, SideSubtitle, Source, Track, TrackKind};
use super::episodes::{self, Video, follows, is_named_after};
use super::model::{
    CallNote, Episode, EpisodeState, Episodes, NONE, NowPlaying, PlayerError, PlayerProblem, PlayerSettings, PlayerSettingsPatch, PlayerState, PlayerStep, ShownSettings, spoken, told,
};
use super::process::{Hear, Input};
use super::repo::{self, Call, Choice, Place, Reached};
use crate::core::appearance::Locale;
use crate::core::busy::{BusyItem, BusyKind};
use crate::core::db::Db;
use crate::core::error::{AppError, AppResult};
use crate::core::film_files::{is_subtitle, is_video};
use crate::core::held_folders::{Held, HeldFolders, Hold, Holder};
use crate::core::playable::{DownloadRef, Playable, PlayableFiles, PlayFileState};
use crate::core::released_program::{self, Installed, Package, Source as Releases};
use crate::core::signed_release::{Download, Trust};
use crate::core::sidecar::LockedBinary;
use crate::modules::media::names::stem;
use arriving::Arriving;

/// It answers a greeting at once; the first time a virus scanner looks at it.
const ANSWER_WITHIN: Duration = Duration::from_secs(if cfg!(test) { 2 } else { 20 });
/// mpv is started, its window opens and the first picture is drawn. Emaki
/// gives up by itself before that.
const OPEN_WITHIN: Duration = Duration::from_secs(if cfg!(test) { 2 } else { 90 });
/// The lists do not wait longer than that for the places it kept.
const CATCH_UP_WITHIN: Duration = Duration::from_secs(3);
/// Whoever is so far before the end after a film was over has gone back in it.
const WENT_BACK: f64 = 2.0;
/// While mpv is fetched something is said at least this often.
const FETCH_SILENCE: Duration = Duration::from_secs(120);
/// The window went away before the film was there. An `opened` may still come:
/// the window that went away may have been the one before.
const CLOSED_FOR: Duration = Duration::from_millis(if cfg!(test) { 100 } else { 8_000 });
const LOOK: Duration = Duration::from_millis(if cfg!(test) { 20 } else { 500 });
/// Without a window it goes after a while: the next film opens sooner until then.
const IDLE: Duration = Duration::from_secs(if cfg!(test) { 1 } else { 90 });
const TEND: Duration = Duration::from_millis(if cfg!(test) { 20 } else { 10_000 });
const SAVE_EVERY: Duration = Duration::from_secs(if cfg!(test) { 0 } else { 5 });
/// A film that arrives can take long: whoever asked for it does not wait longer
/// than that, and hears of it if it fails later.
const PATIENCE: Duration = Duration::from_millis(if cfg!(test) { 300 } else { 10_000 });
/// A film that stands still for so long keeps the computer awake no more.
const STILL: Duration = Duration::from_secs(30 * 60);

/// The network, the clock, the process and the app; a fake in tests, which
/// start no program and ask nobody.
pub trait Machine: Send + Sync + 'static {
    fn newest(&self) -> impl Future<Output = AppResult<(Vec<u8>, Vec<u8>)>> + Send;
    fn fetch(&self, download: &Download) -> impl Future<Output = AppResult<Vec<u8>>> + Send;
    /// A build on this computer, instead of a release (debug builds only).
    fn local(&self) -> Option<LockedBinary>;
    /// Whether there are releases at all.
    fn has_releases(&self) -> bool;
    /// Blocking, but short.
    fn start(&self, program: &Path, data: &Path, hear: Hear) -> io::Result<Input>;
    /// Seconds since 1970.
    fn now(&self) -> i64;
    fn locale(&self) -> Locale;
    /// The screen the app's window is on, by its Windows name. Blocking.
    fn screen(&self) -> Option<String>;
    fn tell(&self, state: PlayerState);
    /// Nothing is on the whole screen, or the app is looked at.
    fn may_call(&self) -> bool;
    /// Says it on the page, or as a Windows notification when that is not looked at.
    fn call(&self, note: CallNote);
}

pub struct Player<M: Machine>(Arc<Inner<M>>);

impl<M: Machine> Clone for Player<M> {
    fn clone(&self) -> Self {
        Self(Arc::clone(&self.0))
    }
}

struct Inner<M> {
    machine: M,
    db: Db,
    films: PlayableFiles,
    holders: HeldFolders,
    package: Arc<Package>,
    data: PathBuf,
    state: Mutex<State>,
    /// Counts up whenever the state may have changed.
    changed: watch::Sender<u64>,
    /// One start, greeting or update at a time.
    starting: tokio::sync::Mutex<()>,
    installing: tokio::sync::Mutex<()>,
    /// Settings are read, changed and written by one at a time.
    setting: Mutex<()>,
    catching_up: tokio::sync::Mutex<()>,
    /// How many want to greet it: an update nobody asked for makes way.
    wanted: watch::Sender<usize>,
    /// Something changed for the films that arrive.
    nudge: tokio::sync::Notify,
}

#[derive(Default)]
struct State {
    settings: PlayerSettings,
    /// Both programs were here the last time.
    ready: bool,
    has_local: bool,
    version: Option<String>,
    step: Option<PlayerStep>,
    problem: Option<PlayerProblem>,
    /// Counts the processes: what an earlier one still says does not matter.
    generation: u64,
    /// The last one that ended.
    ended: u64,
    run: Option<Run>,
    /// Asked for, and not there yet.
    opening: Option<Opening>,
    playing: Option<Playing>,
    /// We know the places of the films that went on without us.
    caught_up: bool,
    closing: bool,
    /// The loop of `arriving` runs.
    following: bool,
    /// The films somebody waits for, and for how many looks each has been ready.
    calls: Vec<(Call, u32)>,
    /// How long films are that were never opened, by their ids.
    lengths: HashMap<String, f64>,
    /// Films that arrive and were replaced before they opened.
    parting: Vec<(Instant, Arc<Arriving>)>,
}

struct Run {
    generation: u64,
    input: Input,
    greetings: u64,
    contract: u32,
    engine: EngineState,
    engine_failure: Option<String>,
    /// Lines it said.
    heard: u64,
    has_window: bool,
    /// Since when nothing is open.
    idle: Instant,
    /// Held as long as it runs.
    _program: Installed,
}

struct Opening {
    serial: u64,
    film: Film,
    /// `Err` only when it failed; dropped when another film took its place.
    done: Option<oneshot::Sender<PlayerError>>,
    closed: Option<Instant>,
    since: Instant,
}

/// The film in the window. It stays there after its end, until another one
/// opens or the window closes: somebody may go back in it, or want the next.
struct Playing {
    film: Film,
    /// Where it ended.
    over: Option<f64>,
    /// It ended there because nothing more came, not because that is its end.
    lost: bool,
    paused: Option<Instant>,
    position: f64,
    duration: Option<f64>,
    watched: bool,
    /// Somebody said so while it was open. It counts more than what the player
    /// says, until the film is opened again or is played to its end. "Not seen"
    /// only once its credits ran: before that, the player has not said otherwise,
    /// and what is played from here on counts.
    said: Option<bool>,
    saved: Instant,
    /// The tracks that play, by their numbers.
    audio: Option<i64>,
    subtitle: Option<i64>,
    /// Of the subtitles in it that say everything.
    subtitle_languages: Vec<String>,
    subtitle_picked: bool,
    /// We added a file that came late, and the player has not said so yet.
    subtitle_added: bool,
}

impl Playing {
    /// What is kept of it. `None`: nothing, it is at its end and somebody says it was not seen.
    fn reached(&self) -> Option<Reached> {
        if self.said == Some(false) && self.watched {
            return None;
        }
        let by_user = self.said == Some(true) && !self.watched;
        let watched = self.watched || by_user;
        Some(Reached { position: self.position, duration: self.duration, finished: watched, watched, by_user })
    }
}

#[derive(Clone)]
struct Film {
    id: String,
    info_hash: String,
    series: String,
    title: String,
    path: PathBuf,
    /// Whether the player knows what comes after it.
    has_next: bool,
    /// It still arrived when it was opened: it is ours to hand over to its end.
    arriving: Option<Arc<Arriving>>,
}

impl State {
    fn of_run(&mut self, generation: u64) -> Option<&mut Run> {
        self.run.as_mut().filter(|run| run.generation == generation)
    }

    /// The film in the window, unless it is over.
    fn on(&self) -> Option<&Playing> {
        self.playing.as_ref().filter(|playing| playing.over.is_none())
    }

    fn films(&self) -> impl Iterator<Item = &Film> {
        self.playing.iter().map(|playing| &playing.film).chain(self.opening.iter().map(|opening| &opening.film))
    }
}

impl<M: Machine> Player<M> {
    /// Blocking (reads the settings).
    pub fn open(machine: M, db: Db, films: PlayableFiles, holders: HeldFolders, root: PathBuf, trust: Trust) -> AppResult<Self> {
        let package = Arc::new(Package::new(&super::release::SPEC, root.clone(), trust));
        let (settings, ready) = db.run_blocking(|c| repo::settings(c))?;
        let calls = db.run_blocking(|c| repo::calls(c))?.into_iter().map(|call| (call, 0)).collect();
        let state = State { settings, ready, calls, has_local: machine.local().is_some(), version: package.version(), ..State::default() };
        Ok(Self(Arc::new(Inner {
            machine,
            db,
            films,
            holders,
            package,
            data: root.join("data"),
            state: Mutex::new(state),
            changed: watch::Sender::new(0),
            starting: tokio::sync::Mutex::default(),
            installing: tokio::sync::Mutex::default(),
            setting: Mutex::default(),
            catching_up: tokio::sync::Mutex::default(),
            wanted: watch::Sender::new(0),
            nudge: tokio::sync::Notify::new(),
        })))
    }

    /// Goes on waiting for the films of the last time.
    pub fn wait_for_calls(&self) {
        if !self.state().calls.is_empty() {
            self.follow();
        }
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.0.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    async fn blocking<T: Send + 'static>(&self, work: impl FnOnce(&Self) -> AppResult<T> + Send + 'static) -> AppResult<T> {
        let player = self.clone();
        tauri::async_runtime::spawn_blocking(move || work(&player)).await?
    }

    // ── What others ask ───────────────────────────────────────────────────

    pub fn shown(&self) -> PlayerState {
        let state = self.state();
        let settings = &state.settings;
        let here = state.has_local || state.version.is_some();
        PlayerState {
            available: here || self.0.machine.has_releases(),
            ready: state.ready && here,
            version: state.version.clone(),
            step: state.step,
            problem: state.problem.clone(),
            playing: state.on().map(|playing| NowPlaying {
                info_hash: playing.film.info_hash.clone(),
                id: playing.film.id.clone(),
                title: playing.film.title.clone(),
                paused: playing.paused.is_some(),
            }),
            preparing: state.opening.as_ref().filter(|opening| opening.film.arriving.is_some()).map(|opening| opening.film.id.clone()),
            settings: ShownSettings { audio: settings.audio.clone(), subtitles: settings.subtitles.clone(), hdr: settings.hdr, media_controls: settings.media_controls },
        }
    }

    fn tell(&self) {
        let shown = self.shown();
        self.0.machine.tell(shown);
    }

    /// The film that is open, for `core::busy`. One that stands still for long
    /// is left out: the computer may go to sleep.
    pub fn busy(&self) -> Vec<BusyItem> {
        self.busy_at(Instant::now())
    }

    /// Tests ask for a later time: a computer that was just started has no
    /// `Instant` of half an hour ago.
    fn busy_at(&self, now: Instant) -> Vec<BusyItem> {
        let state = self.state();
        // Nobody can go on in it, and nothing comes: as good as paused.
        let stuck = |film: &Film| film.arriving.as_ref().is_some_and(|arriving| arriving.waits() && arriving.stands_still(now));
        let still = |playing: &Playing| playing.paused.is_some_and(|since| now.saturating_duration_since(since) >= STILL) || stuck(&playing.film);
        let opening = state.opening.as_ref().filter(|opening| !stuck(&opening.film)).map(|opening| &opening.film);
        let playing = state.playing.as_ref().filter(|playing| !still(playing)).map(|playing| &playing.film);
        let item = |film: &Film| BusyItem { kind: if film.arriving.is_some() { BusyKind::WatchingDownload } else { BusyKind::Watching }, title: film.title.clone() };
        opening.or(playing).map(item).into_iter().collect()
    }

    /// The very files that are open, for `core::held_folders`: from memory, so
    /// that nothing can fail here and stand in the way of every deletion.
    pub fn held(&self) -> Vec<Held> {
        self.state().films().map(|film| Held { folder: film.path.clone(), hold: Hold::InUse(Holder::Watching) }).collect()
    }

    /// Where one stands in the films of these ids, the open one too. Blocking.
    pub fn places(&self, ids: &[String]) -> AppResult<HashMap<String, Place>> {
        let mut places = self.0.db.run_blocking(|c| repo::places(c, ids.iter().map(String::as_str)))?;
        let now = self.0.machine.now();
        let state = self.state();
        if let Some(playing) = state.on().filter(|playing| playing.position > 0.0 && ids.contains(&playing.film.id)) {
            let before = places.get(&playing.film.id);
            let place = playing.reached().map(|Reached { position, duration, finished, watched, .. }| Place {
                position,
                duration: duration.or_else(|| before.and_then(|place| place.duration)),
                finished,
                watched: watched || before.is_some_and(|place| place.watched),
                at: now,
            });
            match place {
                Some(place) => places.insert(playing.film.id.clone(), place),
                None => places.remove(&playing.film.id),
            };
        }
        Ok(places)
    }

    /// One stands in `to` where one stood in `from`: it is the same film. Blocking.
    pub fn carry(&self, from: &str, to: &str) -> AppResult<()> {
        self.0.db.run_blocking(|c| repo::carry(c, from, to))
    }

    /// Somebody says these were watched, or were not. Blocking.
    pub fn mark(&self, ids: &[String], watched: bool) -> AppResult<()> {
        // First: a place that is written down meanwhile says the same.
        if let Some(playing) = self.state().playing.as_mut().filter(|playing| ids.contains(&playing.film.id)) {
            playing.said = if watched { Some(true) } else { playing.watched.then_some(false) };
        }
        self.0.db.run_blocking(|c| repo::mark(c, ids, watched)).inspect_err(|_| {
            if let Some(playing) = self.state().playing.as_mut().filter(|playing| ids.contains(&playing.film.id)) {
                playing.said = None;
            }
        })
    }

    pub async fn episodes(&self, download: DownloadRef) -> AppResult<Episodes> {
        self.catch_up().await;
        self.blocking(move |player| {
            let download = player.0.films.of(&download)?;
            let videos = episodes::videos(&download);
            let places = player.0.db.run_blocking(|c| repo::places(c, videos.iter().map(|video| video.id.as_str())))?;
            let arrivals = player.arrivals(&download.info_hash, &videos);
            let begun = |video: &Video| arrivals.get(&video.id).is_some_and(arriving::is_begun);
            let up_next = episodes::up_next(&videos, &places, begun).map(|video| video.id.clone());
            let mut coming: HashMap<String, _> = HashMap::new();
            for (id, arrival) in &arrivals {
                let place = places.get(id);
                let from = place.filter(|place| episodes::is_begun(place)).map(|place| place.position);
                coming.insert(id.clone(), player.coming(id, arrival, from, place.and_then(|place| place.duration)));
            }
            let state = player.state();
            let playing = |id: &str| state.on().filter(|playing| playing.film.id == id);
            let shown = videos.into_iter().map(|video| {
                let place = places.get(&video.id);
                let now = playing(&video.id);
                Episode {
                    position: now.map(|now| now.position).or_else(|| place.filter(|place| episodes::is_begun(place)).map(|place| place.position)),
                    duration: now.and_then(|now| now.duration).or_else(|| place.and_then(|place| place.duration)),
                    watched: place.is_some_and(|place| place.watched) || now.and_then(Playing::reached).is_some_and(|now| now.watched),
                    playing: now.is_some(),
                    coming: coming.remove(&video.id),
                    state: match video.file.state {
                        PlayFileState::Ready => EpisodeState::Ready,
                        PlayFileState::Arriving => EpisodeState::Arriving,
                        PlayFileState::Checking => EpisodeState::Checking,
                        PlayFileState::Missing => EpisodeState::Missing,
                    },
                    id: video.id,
                    title: video.title,
                    file: video.file.listed,
                    bytes: video.file.bytes,
                    extra: video.extra,
                }
            });
            Ok(Episodes { info_hash: download.info_hash, episodes: shown.collect(), up_next })
        })
        .await
    }

    /// A film may have gone on without us, after the app was closed for
    /// example: the player says where it is now when it is greeted.
    pub async fn catch_up(&self) {
        let _one = self.0.catching_up.lock().await;
        {
            let mut state = self.state();
            if state.caught_up || !state.ready || state.closing {
                return;
            }
            // Asked once, whatever comes of it.
            state.caught_up = true;
        }
        let player = self.clone();
        let greeting = tauri::async_runtime::spawn(async move {
            if let Err(err) = player.greet().await {
                tracing::debug!(error = %err, "the player could not be asked for its places");
            }
        });
        let _ = tokio::time::timeout(CATCH_UP_WITHIN, greeting).await;
    }

    // ── Settings ──────────────────────────────────────────────────────────

    pub async fn set_settings(&self, patch: PlayerSettingsPatch) -> AppResult<PlayerState> {
        self.blocking(move |player| {
            player.change_settings(|settings| Ok(settings.patched(patch)?))?;
            let said = Request::Settings(player.said());
            // Languages count from the next film on, which says them again.
            player.say(&said);
            Ok(player.shown())
        })
        .await
    }

    /// Blocking.
    fn change_settings(&self, change: impl FnOnce(PlayerSettings) -> AppResult<PlayerSettings>) -> AppResult<()> {
        let one = self.0.setting.lock().unwrap_or_else(PoisonError::into_inner);
        let now = self.state().settings.clone();
        let changed = change(now)?;
        self.0.db.run_blocking(|c| repo::set_settings(c, &changed))?;
        self.state().settings = changed;
        drop(one);
        self.tell();
        Ok(())
    }

    fn said(&self) -> super::contract::Settings {
        let locale = self.0.machine.locale();
        self.state().settings.said_in(locale)
    }

    // ── The process ───────────────────────────────────────────────────────

    /// Whether there is a process to hear it.
    fn say(&self, request: &Request<'_>) -> bool {
        let Ok(mut line) = serde_json::to_vec(request) else { return false };
        line.push(b'\n');
        self.state().run.as_ref().is_some_and(|run| run.input.send(line).is_ok())
    }

    /// Looks at the state now and after every change, until there is an answer.
    async fn until<T>(&self, within: Duration, look: impl Fn(&mut State) -> Option<T>) -> Option<T> {
        let mut changed = self.0.changed.subscribe();
        let answer = async {
            loop {
                changed.borrow_and_update();
                let found = look(&mut self.state());
                if found.is_some() {
                    return found;
                }
                changed.changed().await.ok()?;
            }
        };
        tokio::time::timeout(within, answer).await.ok().flatten()
    }

    fn stir(&self) {
        self.0.changed.send_modify(|count| *count = count.wrapping_add(1));
    }

    /// Greets the process, a new one if none runs, with the settings of now.
    async fn greet(&self) -> AppResult<EngineState> {
        let _wanted = Wanted::new(&self.0.wanted);
        let _one = self.0.starting.lock().await;
        for _ in 0..2 {
            let running = self.state().run.as_ref().map(|run| (run.generation, run.greetings));
            let (generation, before) = match running {
                Some(running) => running,
                None => (self.blocking(Self::start).await?, 0),
            };
            if !self.say(&Request::Hello { contract: CONTRACT, settings: Some(self.said()) }) {
                // It has gone, and we have not heard of it yet.
                self.gone(generation);
                continue;
            }
            let answer = self
                .until(ANSWER_WITHIN, |state| match state.of_run(generation) {
                    None => Some(None),
                    Some(run) => (run.greetings > before).then_some(Some((run.contract, run.engine))),
                })
                .await;
            match answer {
                Some(Some((CONTRACT, engine))) => return Ok(engine),
                Some(Some(_)) => {
                    self.leave();
                    return Err(PlayerError::NeedsApp.into());
                }
                Some(None) => {}
                None => {
                    self.leave();
                    break;
                }
            }
        }
        Err(PlayerError::Failed.into())
    }

    /// Blocking.
    fn start(&self) -> AppResult<u64> {
        let program = self.program().ok_or(PlayerError::SetupNeeded)?;
        let path = program.program.path().to_owned();
        let generation = {
            let mut state = self.state();
            if state.closing {
                return Err(AppError::Cancelled);
            }
            state.generation += 1;
            state.generation
        };
        let weak = Arc::downgrade(&self.0);
        let hear = move |line: Option<&[u8]>, at: Instant| {
            if let Some(inner) = weak.upgrade() {
                let player = Self(inner);
                match line {
                    Some(line) => player.heard(generation, line, at),
                    None => player.gone(generation),
                }
            }
        };
        let started = self.0.machine.start(&path, &self.0.data, Box::new(hear)).map_err(|err| {
            tracing::warn!(error = %err, "the player did not start");
            told(err.into())
        })?;
        let mut state = self.state();
        // The app may have begun to close meanwhile: dropped, the process says goodbye.
        if state.closing {
            return Err(AppError::Cancelled);
        }
        if state.ended == generation {
            return Err(PlayerError::Failed.into());
        }
        state.run = Some(Run {
            generation,
            input: started,
            greetings: 0,
            contract: 0,
            engine: EngineState::Missing,
            engine_failure: None,
            heard: 0,
            has_window: false,
            idle: Instant::now(),
            _program: program,
        });
        drop(state);
        let player = self.clone();
        tauri::async_runtime::spawn(async move { player.tend(generation).await });
        Ok(generation)
    }

    /// Blocking.
    fn program(&self) -> Option<Installed> {
        let local = self.0.machine.local().map(|program| Installed { version: String::new(), program });
        local.or_else(|| self.0.package.installed())
    }

    /// Says goodbye. A film that is open goes on without us: we hear no more of it.
    fn leave(&self) {
        let running = self.state().run.as_ref().map(|run| run.generation);
        if let Some(generation) = running {
            self.gone(generation);
        }
    }

    /// The process has ended, whether we wanted it or not, or we are done with it.
    fn gone(&self, generation: u64) {
        let (playing, opening) = {
            let mut state = self.state();
            state.ended = generation;
            if state.of_run(generation).is_none() {
                return;
            }
            state.run = None;
            if state.on().is_some() {
                state.caught_up = false;
            }
            (state.playing.take(), state.opening.take())
        };
        if let Some(playing) = playing {
            self.save(&playing);
        }
        if let Some(done) = opening.and_then(|opening| opening.done) {
            let _ = done.send(PlayerError::Failed);
        }
        self.stir();
        self.tell();
    }

    /// While a process runs: it goes when nobody needs it, and learns of the
    /// next episode once that has arrived.
    async fn tend(&self, generation: u64) {
        loop {
            tokio::time::sleep(TEND).await;
            let Some(needed) = self.needed(generation) else { return };
            if !needed {
                // Not in the middle of a greeting, nor right after one.
                if let Ok(_one) = self.0.starting.try_lock()
                    && self.needed(generation) == Some(false)
                {
                    self.leave();
                    return;
                }
                continue;
            }
            let waits = self.state().playing.as_ref().filter(|playing| !playing.film.has_next).map(|playing| (playing.film.info_hash.clone(), playing.film.id.clone()));
            if let Some((info_hash, id)) = waits
                && let Err(err) = self.blocking(move |player| player.look_for_next(info_hash, &id)).await
            {
                tracing::debug!(error = %err, "the next episode could not be looked for");
            }
        }
    }

    /// `None`: it runs no more.
    fn needed(&self, generation: u64) -> Option<bool> {
        let mut state = self.state();
        let nothing = state.playing.is_none() && state.opening.is_none() && state.step.is_none();
        let run = state.of_run(generation)?;
        Some(!nothing || run.has_window || run.idle.elapsed() < IDLE)
    }

    /// Blocking.
    fn look_for_next(&self, info_hash: String, id: &str) -> AppResult<()> {
        let download = self.0.films.of(&DownloadRef::Hash(info_hash))?;
        let videos = episodes::videos(&download);
        let Some(next) = episodes::after(&videos, id, self.has_begun(&download.info_hash)) else { return Ok(()) };
        let said = self.say(&Request::Next { id, next: Next { id: next.id.clone(), title: next.title.clone() } });
        if let Some(playing) = self.state().playing.as_mut().filter(|playing| playing.film.id == id) {
            playing.film.has_next = said;
        }
        Ok(())
    }

    // ── What it says ──────────────────────────────────────────────────────

    /// On the thread that reads it. Blocking (the database).
    fn heard(&self, generation: u64, line: &[u8], at: Instant) {
        let event = match serde_json::from_slice(line) {
            Ok(event) => event,
            Err(err) => {
                tracing::warn!(error = %err, "the player said something that is no event");
                return;
            }
        };
        {
            let mut state = self.state();
            let Some(run) = state.of_run(generation) else { return };
            run.heard = run.heard.wrapping_add(1);
        }
        if let Err(err) = self.take(generation, event, at) {
            tracing::warn!(error = %err, "what the player said could not be kept");
        }
        self.stir();
    }

    fn take(&self, generation: u64, event: Event, said: Instant) -> AppResult<()> {
        match event {
            Event::Ready { contract, version, engine, kept } => {
                // A film can be watched even if none of this can be written down.
                let kept = if contract == CONTRACT { self.take_over(&kept) } else { Ok(()) };
                let kept = self.set_ready(engine == EngineState::Ready).and(kept);
                let mut state = self.state();
                state.version = Some(version);
                state.caught_up = true;
                // Last: whoever waits for the answer goes on with all of it.
                if let Some(run) = state.of_run(generation) {
                    run.greetings += 1;
                    // Whoever greets it has something for it to do.
                    run.idle = Instant::now();
                    (run.contract, run.engine) = (contract, engine);
                }
                return kept;
            }
            Event::Engine { state: engine, done, total } => {
                self.set_ready(engine == EngineState::Ready)?;
                {
                    let mut state = self.state();
                    if matches!(state.step, Some(PlayerStep::Engine { .. })) {
                        state.step = Some(PlayerStep::Engine { done, total });
                    }
                    if let Some(run) = state.of_run(generation) {
                        run.engine = engine;
                    }
                }
                self.tell();
            }
            Event::Opened { id, duration, tracks } => {
                {
                    let mut state = self.state();
                    if let Some(run) = state.of_run(generation) {
                        run.has_window = true;
                    }
                    // It was asked for twice, and this is the second time.
                    let again = |playing: &mut Playing| playing.film.id == id;
                    let opened = state.opening.take_if(|opening| opening.film.id == id).map(|opening| opening.film);
                    let Some(film) = opened.or_else(|| state.playing.take_if(again).map(|playing| playing.film)) else { return Ok(()) };
                    let selected = |kind| tracks.iter().find(|track| track.kind == kind && track.selected).map(|track| track.id);
                    let (audio, subtitle) = (selected(TrackKind::Audio), selected(TrackKind::Sub));
                    let subtitle_languages = tracks.iter().filter(|track| track.kind == TrackKind::Sub && !track.forced).filter_map(|track| track.language.clone()).collect();
                    let first = Playing { film, over: None, lost: false, paused: None, position: 0.0, duration, watched: false, said: None, saved: Instant::now(), audio, subtitle, subtitle_languages, subtitle_picked: false, subtitle_added: false };
                    state.playing = Some(first);
                }
                self.0.nudge.notify_one();
                self.tell();
            }
            Event::Buffering { id, seek_age } => {
                let film = self.state().films().find(|film| film.id == id).and_then(|film| film.arriving.clone());
                if let Some((arriving, age)) = film.zip(seek_age) {
                    arriving.cut(age, said);
                }
                self.0.nudge.notify_one();
            }
            Event::Position { id, position, duration, paused, watched } => {
                let (save, turned) = {
                    let mut state = self.state();
                    let Some(playing) = state.playing.as_mut().filter(|playing| playing.film.id == id) else { return Ok(()) };
                    // It is said once more when somebody presses pause at the end.
                    // One whose source was lost goes on behind that place too.
                    if playing.over.is_some_and(|end| position > end - WENT_BACK && !(playing.lost && position > end + WENT_BACK)) {
                        return Ok(());
                    }
                    let turned = playing.over.take().is_some() || playing.paused.is_some() != paused;
                    playing.paused = if paused { playing.paused.or_else(|| Some(Instant::now())) } else { None };
                    (playing.position, playing.duration, playing.watched) = (position, duration.or(playing.duration), watched);
                    let save = turned || playing.saved.elapsed() >= SAVE_EVERY;
                    if save {
                        playing.saved = Instant::now();
                    }
                    (save.then(|| playing.reached()), turned)
                };
                if let Some(reached) = save {
                    self.put(&id, reached)?;
                }
                if turned {
                    self.tell();
                }
            }
            Event::TracksChanged { id, audio, subtitle } => {
                let number = |track: &Option<Track>| track.as_ref().map(|track| track.id);
                let (series, was) = {
                    let mut state = self.state();
                    let Some(playing) = state.playing.as_mut().filter(|playing| playing.film.id == id) else { return Ok(()) };
                    let was = (playing.audio, playing.subtitle);
                    (playing.audio, playing.subtitle) = (number(&audio), number(&subtitle));
                    // That was us, not the user.
                    let ours = std::mem::take(&mut playing.subtitle_added) && playing.audio == was.0 && subtitle.as_ref().is_some_and(|track| track.external);
                    if ours {
                        return Ok(());
                    }
                    playing.subtitle_picked |= playing.subtitle != was.1;
                    (playing.film.series.clone(), was)
                };
                // It says both, and one of them was picked: a film whose sound needs
                // no subtitles does not turn them off for the others. Subtitles
                // beside the film may have come since, without a word.
                let audio_picked = number(&audio) != was.0;
                let subtitle_picked = !audio_picked && number(&subtitle) != was.1;
                let choice = Choice {
                    audio: audio.filter(|_| audio_picked).and_then(|track| track.language),
                    subtitle: if subtitle_picked { subtitle.map_or_else(|| Some(NONE.to_owned()), |track| track.language) } else { None },
                };
                if choice != Choice::default() {
                    self.0.db.run_blocking(|c| repo::choose(c, &series, &choice))?;
                }
            }
            Event::SettingsChanged { hdr, subtitle_scale, subtitle_position } => {
                self.change_settings(|settings| Ok(PlayerSettings { hdr, subtitle_scale, subtitle_position, ..settings }))?;
            }
            Event::NextWanted { id, next } => {
                let Some(info_hash) = self.state().playing.as_ref().filter(|playing| playing.film.id == id).map(|playing| playing.film.info_hash.clone()) else { return Ok(()) };
                let player = self.clone();
                // It is answered by the thread that is needed here to hear the answer.
                tauri::async_runtime::spawn(async move {
                    if let Err(err) = player.play(DownloadRef::Hash(info_hash), Some(next)).await {
                        tracing::warn!(error = %err, "the next episode did not open");
                    }
                });
            }
            Event::Ended { id, reason, position, duration, watched } => {
                tracing::info!(reason, "a film has ended");
                let finished = reason == "finished";
                // Where nobody knows how long it is, its end is all there is to see.
                let watched = watched || (finished && duration.is_none());
                let mut reached = Some(Reached { position, duration, finished: watched || finished, watched, by_user: false });
                {
                    let mut state = self.state();
                    if let Some(playing) = state.playing.as_mut().filter(|playing| playing.film.id == id) {
                        (playing.over, playing.lost, playing.paused) = (Some(position), reason == "sourceLost", Some(Instant::now()));
                        if finished {
                            playing.said = None;
                        } else {
                            (playing.position, playing.duration, playing.watched) = (position, duration.or(playing.duration), watched);
                            reached = playing.reached();
                        }
                    }
                    if let Some(run) = state.of_run(generation) {
                        run.idle = Instant::now();
                    }
                }
                let kept = self.put(&id, reached);
                self.tell();
                kept?;
                self.say(&Request::Forget { ids: vec![&id] });
            }
            Event::WindowClosed => {
                let playing = {
                    let mut state = self.state();
                    if let Some(opening) = &mut state.opening {
                        opening.closed = Some(said);
                    }
                    if let Some(run) = state.of_run(generation) {
                        (run.has_window, run.idle) = (false, Instant::now());
                    }
                    state.playing.take()
                };
                // `ended` came first as a rule, but somebody may have gone back after it.
                if let Some(playing) = playing {
                    self.save(&playing);
                    self.tell();
                }
            }
            Event::Failed { id, code } => {
                tracing::warn!(code, "the player failed");
                if id.is_none() && code == "badRequest" {
                    // A line it did not understand; the film goes on.
                    return Ok(());
                }
                let done = {
                    let mut state = self.state();
                    let fetching = matches!(state.step, Some(PlayerStep::Engine { .. }));
                    match &id {
                        Some(id) => state.opening.take_if(|opening| opening.film.id == *id),
                        // No window came of it, so it has no name.
                        None if !fetching => state.opening.take(),
                        None => {
                            if let Some(run) = state.of_run(generation) {
                                run.engine_failure = Some(code.clone());
                            }
                            None
                        }
                    }
                };
                if done.is_some() {
                    self.tell();
                }
                if let Some(done) = done.and_then(|opening| opening.done) {
                    let _ = done.send(PlayerError::of(&code));
                }
                if matches!(code.as_str(), "engineMissing" | "integrity") {
                    self.set_ready(false)?;
                }
            }
            Event::Unknown => {}
        }
        Ok(())
    }

    fn set_ready(&self, ready: bool) -> AppResult<()> {
        if self.state().ready != ready {
            self.0.db.run_blocking(|c| repo::set_ready(c, ready))?;
            self.state().ready = ready;
            self.tell();
        }
        Ok(())
    }

    /// What it kept while we were away goes into our database, and only then
    /// out of its own.
    fn take_over(&self, kept: &[Kept]) -> AppResult<()> {
        if !kept.is_empty() {
            // Of the film that is open, somebody may have said what the player does not know.
            let said = self.state().playing.as_ref().filter(|playing| playing.said.is_some()).map(|playing| playing.film.id.clone());
            let ours: Vec<&Kept> = kept.iter().filter(|one| said.as_ref() != Some(&one.id)).collect();
            self.0.db.run_blocking(|c| repo::take_over(c, &ours))?;
            self.say(&Request::Forget { ids: kept.iter().map(|one| one.id.as_str()).collect() });
            // Whoever shows them asks again.
            self.0.films.changed();
        }
        Ok(())
    }

    fn put(&self, id: &str, reached: Option<Reached>) -> AppResult<()> {
        let now = self.0.machine.now();
        self.0.db.run_blocking(|c| match reached {
            Some(reached) => repo::put(c, id, reached, now),
            None => repo::forget(c, id),
        })
    }

    fn save(&self, playing: &Playing) {
        // It was closed before it said where it is, or its end was written down: what we know stays.
        if playing.position <= 0.0 || playing.over.is_some() {
            return;
        }
        if let Err(err) = self.put(&playing.film.id, playing.reached()) {
            tracing::warn!(error = %err, "the place in a film was not kept");
        }
    }

    // ── Setting it up ─────────────────────────────────────────────────────

    /// Fetches what is missing: Emaki, then mpv through it. Whoever comes
    /// while that goes on waits for it.
    pub async fn install(&self) -> AppResult<()> {
        let _one = self.0.installing.lock().await;
        self.state().problem = None;
        let done = self.install_now().await;
        {
            let mut state = self.state();
            state.step = None;
            if let Err(err) = &done {
                state.problem = Some(PlayerProblem { message: err.to_string(), code: err.code() });
            }
            if let Some(run) = &mut state.run {
                run.idle = Instant::now();
            }
        }
        self.tell();
        done.inspect_err(|err| tracing::warn!(error = %err, "the player could not be set up"))
    }

    fn step(&self, step: PlayerStep) {
        self.state().step = Some(step);
        self.tell();
    }

    async fn install_now(&self) -> AppResult<()> {
        if self.blocking(|player| Ok(player.program().is_none())).await? {
            if !self.0.machine.has_releases() {
                return Err(PlayerError::Unavailable.into());
            }
            self.step(PlayerStep::Program);
            self.update(None).await?;
        }
        self.step(PlayerStep::Starting);
        if self.greet().await? == EngineState::Ready {
            return Ok(());
        }
        self.step(PlayerStep::Engine { done: 0, total: 0 });
        if let Some(run) = &mut self.state().run {
            run.engine_failure = None;
        }
        self.say(&Request::PrepareEngine);
        let mut seen = 0;
        loop {
            let moved = self
                .until(FETCH_SILENCE, |state| match &mut state.run {
                    None => Some(Err(PlayerError::Failed)),
                    Some(run) => match run.engine_failure.take() {
                        Some(code) => Some(Err(PlayerError::of(&code))),
                        None if run.engine == EngineState::Ready => Some(Ok(None)),
                        None => (run.heard != seen).then_some(Ok(Some(run.heard))),
                    },
                })
                .await;
            match moved.ok_or(PlayerError::EngineNetwork)?? {
                None => return Ok(()),
                Some(heard) => seen = heard,
            }
        }
    }

    /// Nobody may start it meanwhile.
    /// With `current` nobody waits for it: it makes way for a film.
    async fn update(&self, current: Option<&str>) -> AppResult<()> {
        let _one = self.0.starting.lock().await;
        if self.state().run.is_some() {
            return Ok(());
        }
        let needs_app = released_program::update(&self.0.package, current, &Shop { player: self.clone(), quiet: current.is_some() }).await.map_err(told)?;
        if needs_app {
            tracing::info!("the newest player needs a newer Vanta Deck; this one goes on");
        }
        let version = self.blocking(|player| Ok(player.0.package.version())).await?;
        self.state().version = version;
        self.tell();
        Ok(())
    }

    /// Whether to look for a newer version now: one is here, and nobody uses it.
    pub fn may_update(&self) -> bool {
        let state = self.state();
        self.0.machine.has_releases() && !state.has_local && state.version.is_some() && state.run.is_none() && state.step.is_none() && !state.closing
    }

    /// Looks for a newer version, quietly.
    pub async fn look_for_update(&self) {
        let Ok(Some(current)) = self.blocking(|player| Ok(player.0.package.installed().map(|installed| installed.version))).await else { return };
        match self.update(Some(&current)).await {
            Ok(()) => {}
            Err(AppError::Cancelled) => tracing::debug!("the look for a newer player made way for a film"),
            Err(err) => tracing::warn!(error = %err, "no newer version of the player; the installed one goes on"),
        }
    }

    // ── A film ────────────────────────────────────────────────────────────

    /// Opens the video `id` of a download where it was left, or without `id`
    /// the one that is next. Comes back once its picture is there, or the user
    /// has closed it or taken another one. One that still arrives may wait for
    /// long: then it comes back earlier, and what goes wrong later is called.
    pub async fn play(&self, download: DownloadRef, id: Option<String>) -> AppResult<()> {
        let wanted = id.clone();
        let info_hash = self
            .blocking(move |player| match wanted {
                Some(id) => Ok(player.find(&download, &id)?.0.info_hash),
                None => Ok(player.0.films.of(&download)?.info_hash),
            })
            .await?;
        if self.greet().await? != EngineState::Ready {
            return Err(PlayerError::SetupNeeded.into());
        }
        // The next one is known only now: what was watched without us came with the greeting.
        let (known, wanted) = (info_hash.clone(), id);
        let id = self
            .blocking(move |player| match wanted {
                Some(id) => Ok(id),
                None => player.up_next(&known),
            })
            .await?;
        let asked = self.open_film(&info_hash, &id).await?;
        if !asked.arrives {
            return match asked.done {
                Some(done) => self.opens(asked.serial, done).await,
                None => Ok(()),
            };
        }
        let Some(done) = asked.done else {
            // It is on its way already: whoever asked first hears how that ends.
            self.until(PATIENCE, |state| state.opening.as_ref().is_none_or(|opening| opening.serial != asked.serial).then_some(())).await;
            return Ok(());
        };
        let (tell, mut told) = oneshot::channel();
        let player = self.clone();
        tauri::async_runtime::spawn(async move {
            let ended = player.opens(asked.serial, done).await;
            if let Err(Err(err)) = tell.send(ended) {
                player.0.machine.call(CallNote::Failed { info_hash, id, title: asked.title, problem: (&err).into() });
            }
        });
        if let Ok(ended) = tokio::time::timeout(PATIENCE, &mut told).await {
            return ended.unwrap_or(Ok(()));
        }
        told.close();
        // It may have come in this very moment.
        told.try_recv().unwrap_or(Ok(()))
    }

    /// Until the film `serial` is there, or will not be.
    async fn opens(&self, serial: u64, mut done: oneshot::Receiver<PlayerError>) -> AppResult<()> {
        loop {
            match tokio::time::timeout(LOOK, &mut done).await {
                Ok(Ok(failure)) => return Err(failure.into()),
                // It has opened, or another film was asked for.
                Ok(Err(_)) => return Ok(()),
                Err(_) => {}
            }
            let mut state = self.state();
            if let Some(opening) = state.opening.as_mut().filter(|opening| opening.serial == serial)
                && let Some(arriving) = &opening.film.arriving
            {
                // The window that went away was the one before: this one asks for its film.
                if opening.closed.is_some_and(|closed| arriving.asked_since(closed)) {
                    opening.closed = None;
                }
                // The time runs only while the player has what it asked for.
                if arriving.waits() {
                    opening.since = Instant::now();
                }
            }
            let over = |opening: &Opening| opening.serial == serial && (opening.closed.is_some_and(|since| since.elapsed() >= CLOSED_FOR) || opening.since.elapsed() >= OPEN_WITHIN);
            if let Some(opening) = state.opening.take_if(|opening| over(opening)) {
                drop(state);
                self.tell();
                if opening.closed.is_some() {
                    return Ok(());
                }
                self.say(&Request::Close);
                return Err(PlayerError::Failed.into());
            }
        }
    }

    /// Blocking.
    fn up_next(&self, info_hash: &str) -> AppResult<String> {
        let videos = episodes::videos(&self.0.films.of(&DownloadRef::Hash(info_hash.to_owned()))?);
        let places = self.0.db.run_blocking(|c| repo::places(c, videos.iter().map(|video| video.id.as_str())))?;
        Ok(episodes::up_next(&videos, &places, self.has_begun(info_hash)).ok_or(PlayerError::Missing)?.id.clone())
    }

    /// Blocking.
    fn find(&self, download: &DownloadRef, id: &str) -> AppResult<(Playable, Vec<Video>, Video)> {
        let download = self.0.films.of(download)?;
        let videos = episodes::videos(&download);
        let video = videos.iter().find(|video| video.id == id).cloned().ok_or(PlayerError::Missing)?;
        match video.file.state {
            PlayFileState::Ready | PlayFileState::Arriving => Ok((download, videos, video)),
            PlayFileState::Missing => Err(PlayerError::Missing.into()),
            PlayFileState::Checking => Err(PlayerError::NotReady.into()),
        }
    }

    /// Reports the file as in use first and looks at it again then: whoever
    /// wants to delete or move it asks the other way round, so one of us sees
    /// the other.
    async fn open_film(&self, info_hash: &str, id: &str) -> AppResult<Asked> {
        let (by_hash, wanted) = (DownloadRef::Hash(info_hash.to_owned()), id.to_owned());
        let (video, plan) = self
            .blocking(move |player| {
                let (download, videos, video) = player.find(&by_hash, &wanted)?;
                // Whoever opens it needs no call any more.
                player.end_call(&wanted)?;
                let arrives = video.file.state == PlayFileState::Arriving;
                let plan = arrives.then(|| player.plan(&download, &videos, &video)).transpose()?;
                Ok((video, plan))
            })
            .await?;
        let arriving = match plan {
            Some(plan) => Some(Arc::new(Arriving::open(plan).await?)),
            None => None,
        };
        let title = video.title.clone();
        let film = Film { id: id.to_owned(), info_hash: info_hash.to_owned(), series: video.series, title: video.title, path: video.file.path.clone(), has_next: false, arriving: arriving.clone() };
        let (tell, done) = oneshot::channel();
        let serial = {
            let mut state = self.state();
            if state.closing {
                return Err(AppError::Cancelled);
            }
            // Asked for again while it waits for its first bytes: it only starts to wait again.
            if let Some(same) = state.opening.as_ref().filter(|opening| arriving.is_some() && opening.film.id == id && opening.film.arriving.is_some() && opening.closed.is_none()) {
                return Ok(Asked { serial: same.serial, done: None, arrives: true, title });
            }
            state.generation += 1;
            let serial = state.generation;
            let replaced = state.opening.replace(Opening { serial, film, done: Some(tell), closed: None, since: Instant::now() });
            if let Some(replaced) = replaced {
                self.part_with(&mut state, replaced.film);
            }
            serial
        };
        if let Some(arriving) = &arriving {
            self.tell();
            self.follow();
            self.await_subtitles(serial, arriving).await;
        }
        let (info_hash, wanted, path) = (info_hash.to_owned(), id.to_owned(), video.file.path);
        let asked = self.blocking(move |player| player.ask_to_open(&DownloadRef::Hash(info_hash), &wanted, &path, serial)).await;
        if asked.is_err() {
            self.state().opening.take_if(|opening| opening.serial == serial);
            self.tell();
        }
        self.stir();
        asked.map(|()| Asked { serial, done: Some(done), arrives: arriving.is_some(), title })
    }

    fn ask_to_open(&self, download: &DownloadRef, id: &str, path: &Path, serial: u64) -> AppResult<()> {
        let (download, videos, video) = self.find(download, id)?;
        let moved = video.file.path != path;
        if moved || self.0.holders.current()?.iter().any(|held| held.hold == Hold::InUse(Holder::Install) && held.blocks(path)) {
            return Err(PlayerError::InUse.into());
        }
        let (places, choice) = self.0.db.run_blocking(|c| Ok((repo::places(c, [id].into_iter())?, repo::choice(c, &video.series)?)))?;
        let resume = places.get(id).filter(|place| episodes::is_begun(place)).map(|place| Resume { position: place.position, stopped_at: place.at });
        let subtitles: Vec<SideSubtitle> = episodes::subtitles(&video, &videos, &download.files, &beside(path, &download));
        let next = episodes::after(&videos, id, self.has_begun(&download.info_hash)).map(|next| Next { id: next.id.clone(), title: next.title.clone() });
        let arriving = {
            let mut state = self.state();
            // Another one was asked for meanwhile.
            let Some(opening) = state.opening.as_mut().filter(|opening| opening.serial == serial) else { return Ok(()) };
            opening.film.has_next = next.is_some();
            opening.film.arriving.clone()
        };
        if let Some(arriving) = &arriving {
            self.keep_late_subtitles(arriving, &download, &videos, &video, &subtitles);
        }
        let locale = self.0.machine.locale();
        let settings = self.state().settings.clone();
        // What was picked for this series comes before the settings.
        let first = |picked: Option<String>, then: &[String]| picked.map(|picked| if picked == NONE { vec![picked] } else { spoken(&[&[picked], then].concat(), locale) });
        let screen = self.0.machine.screen();
        let open = Open {
            id,
            title: &video.title,
            source: arriving.as_ref().map_or(Source::File { path }, |arriving| arriving.source()),
            resume,
            subtitles: &subtitles,
            audio: first(choice.audio, &settings.audio),
            subtitle_languages: first(choice.subtitle, &settings.subtitles),
            next,
            screen,
        };
        let mut line = serde_json::to_vec(&Request::Open(open)).map_err(|_| PlayerError::Failed)?;
        line.push(b'\n');
        let mut state = self.state();
        // Another one was asked for meanwhile, and its line may be out already: the last one asked for is the one that opens.
        let Some(opening) = state.opening.as_mut().filter(|opening| opening.serial == serial) else { return Ok(()) };
        // A window that went away until now was not its own.
        (opening.closed, opening.since) = (None, Instant::now());
        if state.run.as_ref().is_none_or(|run| run.input.send(line).is_err()) {
            return Err(PlayerError::Failed.into());
        }
        if let Some(arriving) = arriving {
            arriving.is_sent();
        }
        Ok(())
    }

    // ── The end ───────────────────────────────────────────────────────────

    /// The app ends. The film goes on without us, and Emaki keeps its place.
    /// Nothing is waited for. Blocking (one row in the database).
    pub fn close(&self) {
        let (playing, run) = {
            let mut state = self.state();
            state.closing = true;
            state.opening = None;
            state.parting.clear();
            (state.playing.take(), state.run.take())
        };
        self.0.nudge.notify_one();
        if let Some(playing) = playing {
            self.save(&playing);
        }
        drop(run);
        self.stir();
    }
}

/// A film that was asked for.
struct Asked {
    serial: u64,
    /// `None`: it was on its way already.
    done: Option<oneshot::Receiver<PlayerError>>,
    arrives: bool,
    title: String,
}

/// Subtitles in the video's own folder that are not part of the download.
/// Where other films lie there too, `Film Two.srt` is not one of `Film`.
pub fn beside(video: &Path, download: &Playable) -> Vec<PathBuf> {
    let entries = video.parent().and_then(|folder| std::fs::read_dir(folder).ok()).into_iter().flatten().filter_map(Result::ok);
    let files: Vec<(String, PathBuf)> = entries.filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_file())).map(|entry| (entry.file_name().to_string_lossy().into_owned(), entry.path())).collect();
    let own = video.file_name().map(|name| stem(&name.to_string_lossy()).to_lowercase()).unwrap_or_default();
    let others = files.iter().filter(|(name, _)| download.shares_folder && is_video(&name.to_lowercase(), u64::MAX)).map(|(name, _)| stem(name).to_lowercase());
    let longer: Vec<String> = others.filter(|other| other.len() > own.len() && follows(other, &own)).collect();
    let subtitles = files.iter().filter(|(name, _)| is_subtitle(name) && !longer.iter().any(|other| is_named_after(name, other)));
    // One that is still on its way is a file already, with nothing in it.
    subtitles.map(|(_, path)| path.clone()).filter(|path| !download.files.iter().any(|file| file.path == *path)).collect()
}

/// Somebody waits for the process as long as this lives.
struct Wanted<'a>(&'a watch::Sender<usize>);

impl<'a> Wanted<'a> {
    fn new(count: &'a watch::Sender<usize>) -> Self {
        count.send_modify(|count| *count += 1);
        Self(count)
    }
}

impl Drop for Wanted<'_> {
    fn drop(&mut self) {
        self.0.send_modify(|count| *count = count.saturating_sub(1));
    }
}

struct Shop<M: Machine> {
    player: Player<M>,
    quiet: bool,
}

impl<M: Machine> Shop<M> {
    /// Nothing has been put in place yet while it asks the network.
    async fn unless_wanted<T>(&self, asked: impl Future<Output = AppResult<T>>) -> AppResult<T> {
        if !self.quiet {
            return asked.await;
        }
        let mut wanted = self.player.0.wanted.subscribe();
        tokio::select! {
            answer = asked => answer,
            _ = wanted.wait_for(|count| *count > 0) => Err(AppError::Cancelled),
        }
    }
}

impl<M: Machine> Releases for Shop<M> {
    async fn newest(&self) -> AppResult<(Vec<u8>, Vec<u8>)> {
        self.unless_wanted(self.player.0.machine.newest()).await
    }

    async fn fetch(&self, download: &Download) -> AppResult<Vec<u8>> {
        self.unless_wanted(self.player.0.machine.fetch(download)).await
    }

    fn downloading(&self) {}

    /// It runs here and talks the way we do.
    async fn prove(&self, placed: Installed) -> AppResult<()> {
        let (tell, mut heard) = tokio::sync::mpsc::unbounded_channel();
        let path = placed.program.path().to_owned();
        let input = self
            .player
            .blocking(move |player| {
                let hear = move |line: Option<&[u8]>, _: Instant| drop(tell.send(line.map(<[u8]>::to_vec)));
                player.0.machine.start(&path, &player.0.data, Box::new(hear)).map_err(|err| told(err.into()))
            })
            .await?;
        let mut hello = serde_json::to_vec(&Request::Hello { contract: CONTRACT, settings: None }).map_err(|_| PlayerError::Failed)?;
        hello.push(b'\n');
        let _ = input.send(hello);
        let answer = async {
            while let Some(Some(line)) = heard.recv().await {
                if let Ok(Event::Ready { contract, .. }) = serde_json::from_slice(&line) {
                    return contract == CONTRACT;
                }
            }
            false
        };
        let answered = tokio::time::timeout(ANSWER_WITHIN, answer).await.unwrap_or(false);
        drop(input);
        // Its folder gets another name now: it has to be gone.
        let _ = tokio::time::timeout(ANSWER_WITHIN, async { while let Some(Some(_)) = heard.recv().await {} }).await;
        if answered { Ok(()) } else { Err(PlayerError::Failed.into()) }
    }
}

#[cfg(test)]
#[path = "service_tests.rs"]
mod tests;
