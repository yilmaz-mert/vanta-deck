//! Films that are watched while they arrive, and the ones somebody waits for.
//!
//! One loop ([`Player::follow`]) runs as long as there is one of either. It
//! asks the downloads how much is there, hands that to the film's own server
//! ([`Stream`]), says which place comes first, tells the player why it waits
//! and rings once a film can be watched without a break. Nothing of it is
//! kept: a film that is closed is forgotten with the next round.

use std::ops::Range;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use super::super::contract::{Request, SideSubtitle, Wait};
use super::super::episodes::{self, Video};
use super::super::flow::{self, Flow};
use super::super::model::{Coming, CallNote, NONE, PlayerError, spoken};
use super::super::repo::{self, Call};
use super::super::stream::{HEADER, Stream};
use super::super::{contract::Source, duration};
use super::{Film, Machine, Player, STILL, State};
use crate::core::error::{AppError, AppResult};
use crate::core::playable::{Arrival, DownloadRef, Fetch, FileRef, Playable, PlayFileState, Wish};

const ROUND: Duration = Duration::from_millis(if cfg!(test) { 10 } else { 500 });
/// Nobody watches, somebody only waits to be called.
const SLOW_ROUND: Duration = Duration::from_millis(if cfg!(test) { 20 } else { 5_000 });
/// The film's own subtitle files are small: it opens with them if they come this soon.
const SUBTITLES_WITHIN: Duration = Duration::from_millis(if cfg!(test) { 200 } else { 5_000 });
/// And they go before the film for that long.
const SUBTITLES_FIRST: Duration = Duration::from_secs(20);
/// The start of a film: its header, and enough of it for the first picture.
const HEAD: u64 = 2 * 1024 * 1024;
/// With so much ahead there is time for something else.
const AHEAD: u64 = 64 * 1024 * 1024;
/// So much of the next episode is fetched meanwhile.
const NEXT_HEAD: u64 = 16 * 1024 * 1024;
/// What has to come before the player goes on, for the guess on its screen.
const GOES_ON: u64 = 16 * 1024 * 1024;
/// Its words on the screen are said again no more often than that.
const SAY_EVERY: Duration = Duration::from_secs(1);
/// One that was opened instead: its player may not have read that line yet.
const PARTING: Duration = Duration::from_secs(10);
/// One quick second is no steady download: so many rounds in a row.
const SURE: u32 = 2;
/// The map of what is there is a few hundred pixels wide.
const FINEST: u64 = 400;

/// A film that arrives, for as long as it is open.
pub struct Arriving {
    stream: Stream,
    file: FileRef,
    /// Its own subtitle files that were not there yet.
    subtitles: Vec<FileRef>,
    /// The episode after it, whatever its state.
    next: Option<FileRef>,
    begun: Instant,
    /// Where it will begin.
    from: u64,
    course: Mutex<Course>,
}

struct Course {
    /// The other downloads have made way for it.
    alone: bool,
    /// The player knows of it: what is said about a film before that is lost.
    sent: bool,
    said: Option<(Wait, Instant)>,
    /// When something of it came, or somebody went on in it.
    moved: Instant,
    stood: (u64, u64),
    /// Subtitles that came after the film was opened wait for its picture.
    late: Vec<(FileRef, SideSubtitle)>,
}

/// What a film that arrives is opened with.
pub struct Plan {
    file: FileRef,
    arrival: Arrival,
    subtitles: Vec<FileRef>,
    next: Option<FileRef>,
    from: u64,
}

impl Arriving {
    pub async fn open(plan: Plan) -> AppResult<Self> {
        let Plan { file, arrival, subtitles, next, from } = plan;
        let stood = (there(&arrival), 0);
        let course = Mutex::new(Course { alone: false, sent: false, said: None, moved: Instant::now(), stood, late: Vec::new() });
        Ok(Self { stream: Stream::open(arrival).await?, file, subtitles, next, begun: Instant::now(), from, course })
    }

    fn course(&self) -> MutexGuard<'_, Course> {
        self.course.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn source(&self) -> Source<'_> {
        Source::Stream { url: self.stream.url(), headers: [(HEADER, self.stream.secret())] }
    }

    /// The player was told to open it.
    pub fn is_sent(&self) {
        self.course().sent = true;
    }

    /// Somebody went elsewhere in it `age` seconds before `said`.
    pub fn cut(&self, age: f64, said: Instant) {
        self.stream.cut(age, said);
    }

    /// The player asked for something of it after `then`.
    pub fn asked_since(&self, then: Instant) -> bool {
        self.stream.asked().is_some_and(|asked| asked > then)
    }

    /// Whether it is the download that keeps it from going on.
    pub fn waits(&self) -> bool {
        self.stream.waits()
    }

    /// Nothing of it has come for so long, and nobody went on in it.
    pub fn stands_still(&self) -> bool {
        self.course().moved.elapsed() >= STILL
    }

    #[cfg(test)]
    pub fn whole_to(&self, at: u64) -> u64 {
        self.stream.arrival().whole_to(at)
    }

    #[cfg(test)]
    pub fn stood_since(&self, moved: Instant) {
        self.course().moved = moved;
    }

    /// Takes in how much is there now.
    fn arrived(&self, mut arrival: Arrival) -> Arc<Arrival> {
        // After a failure the engine cannot say what is there; the bytes are where they were. While
        // it checks them again nobody knows, and the film waits.
        if arrival.whole.is_empty() && arrival.fetch == Fetch::Failed {
            arrival.whole.clone_from(&self.stream.arrival().whole);
        }
        let stands = (there(&arrival), self.stream.reading());
        let mut course = self.course();
        if course.stood != stands {
            (course.stood, course.moved) = (stands, Instant::now());
        }
        drop(course);
        self.stream.arrived(arrival);
        self.stream.arrival()
    }
}

fn there(arrival: &Arrival) -> u64 {
    arrival.whole.iter().map(|part| part.end - part.start).sum()
}

fn hole(arrival: &Arrival, within: Range<u64>) -> Option<u64> {
    arrival.holes(within.start.min(arrival.bytes)..within.end.min(arrival.bytes)).first().map(|hole| hole.start)
}

/// The header and the index: nothing plays without them.
fn ends(arrival: &Arrival, head: u64) -> Option<u64> {
    hole(arrival, 0..head).or_else(|| hole(arrival, arrival.bytes.saturating_sub(flow::TAIL)..arrival.bytes))
}

/// Its first picture could be shown.
pub fn is_begun(arrival: &Arrival) -> bool {
    arrival.bytes > 0 && ends(arrival, HEAD).is_none()
}

/// What is said on the player's screen while it waits at `at`.
#[expect(clippy::cast_precision_loss, clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "seconds of an hour")]
fn reason(arrival: &Arrival, at: u64) -> Wait {
    match arrival.fetch {
        Fetch::Arriving { .. } if arrival.limit.is_some_and(|limit| arrival.speed as f64 >= limit as f64 * 0.9) => Wait::SpeedLimit,
        Fetch::Arriving { peers } => {
            let missing = arrival.missing(at..at.saturating_add(GOES_ON).min(arrival.bytes));
            let seconds = (arrival.speed > 0).then(|| (missing as f64 / arrival.speed as f64).ceil().max(1.0)).filter(|seconds| *seconds <= 3600.0);
            Wait::Arriving { peers, seconds: seconds.map(|seconds| seconds as u32) }
        }
        Fetch::Nobody => Wait::Nobody,
        Fetch::Offline => Wait::Offline,
        Fetch::Paused | Fetch::MakesWay => Wait::Paused,
        Fetch::GameMode => Wait::GameMode,
        Fetch::Checking => Wait::Checking,
        Fetch::Failed | Fetch::Done => Wait::Unknown,
    }
}

/// The parts that are there, for the map on the page: from 0 to 1, no finer than it can be drawn.
#[expect(clippy::cast_precision_loss, reason = "a file is smaller than 2^53 bytes")]
fn map(arrival: &Arrival) -> Vec<(f64, f64)> {
    let share = |at: u64| (at as f64 / arrival.bytes.max(1) as f64 * 10_000.0).round() / 10_000.0;
    let mut parts: Vec<Range<u64>> = Vec::new();
    for part in &arrival.whole {
        match parts.last_mut().filter(|last| part.start - last.end < arrival.bytes / FINEST) {
            Some(last) => last.end = part.end,
            None => parts.push(part.clone()),
        }
    }
    parts.iter().map(|part| (share(part.start), share(part.end))).collect()
}

/// A film that is open, as one round of the loop sees it.
struct Open {
    film: Film,
    arriving: Arc<Arriving>,
    /// Its picture is there.
    opened: bool,
    over: bool,
}

impl State {
    fn arriving(&self) -> Vec<Open> {
        let opening = self.opening.iter().map(|opening| (&opening.film, false, false));
        let playing = self.playing.iter().map(|playing| (&playing.film, true, playing.over.is_some()));
        // What is wanted now comes first.
        opening.chain(playing).filter_map(|(film, opened, over)| Some(Open { film: film.clone(), arriving: film.arriving.clone()?, opened, over })).collect()
    }
}

impl<M: Machine> Player<M> {
    // ── Asked by the rest of the player ───────────────────────────────────

    /// How much of every video that arrives is there. Those the engine cannot speak for now are
    /// with them: why that is, is said too. Blocking.
    pub(super) fn arrivals(&self, info_hash: &str, videos: &[Video]) -> std::collections::HashMap<String, Arrival> {
        let coming = videos.iter().filter(|video| matches!(video.file.state, PlayFileState::Arriving | PlayFileState::Checking));
        coming.filter_map(|video| Some((video.id.clone(), self.0.films.arrival(&file_of(info_hash, &video.file.listed)).ok()?))).collect()
    }

    /// The same for the one that comes after another. Blocking.
    pub(super) fn has_begun<'a>(&'a self, info_hash: &'a str) -> impl Fn(&Video) -> bool + 'a {
        move |video| self.0.films.arrival(&file_of(info_hash, &video.file.listed)).is_ok_and(|arrival| is_begun(&arrival))
    }

    /// How a video that arrives stands, for the page. Blocking.
    pub(super) fn coming(&self, id: &str, arrival: &Arrival, position: Option<f64>, duration: Option<f64>) -> Coming {
        let duration = self.length(id, arrival, duration);
        let from = flow::byte(arrival.bytes, position.unwrap_or_default(), duration);
        let called = self.state().calls.iter().any(|(call, _)| call.film == id);
        Coming { parts: map(arrival), flow: flow::of(arrival, from, duration), fetch: arrival.fetch.into(), called }
    }

    /// Seconds; read from what is there of the file if nobody has measured it. Blocking.
    fn length(&self, id: &str, arrival: &Arrival, known: Option<f64>) -> Option<f64> {
        if let Some(known) = known.or_else(|| self.state().lengths.get(id).copied()) {
            return Some(known);
        }
        let mut file = None;
        let read = |at: u64, len: usize| {
            use std::io::{Read, Seek, SeekFrom};
            if arrival.whole_to(at) < at.checked_add(len as u64)? {
                return None;
            }
            if file.is_none() {
                file = std::fs::File::open(&arrival.path).ok();
            }
            let file = file.as_mut()?;
            let mut bytes = vec![0; len];
            file.seek(SeekFrom::Start(at)).ok()?;
            file.read_exact(&mut bytes).ok()?;
            Some(bytes)
        };
        let found = duration::of(arrival.bytes, read)?;
        self.state().lengths.insert(id.to_owned(), found);
        Some(found)
    }

    /// Blocking.
    pub(super) fn plan(&self, download: &Playable, videos: &[Video], video: &Video) -> AppResult<Plan> {
        let of = |listed: &str| file_of(&download.info_hash, listed);
        let file = of(&video.file.listed);
        let arrival = self.0.films.arrival(&file)?;
        let id = video.id.as_str();
        let place = self.0.db.run_blocking(|c| repo::places(c, [id].into_iter()))?.remove(id);
        let begun = place.as_ref().filter(|place| episodes::is_begun(place)).map_or(0.0, |place| place.position);
        let from = flow::byte(arrival.bytes, begun, self.length(id, &arrival, place.and_then(|place| place.duration)));
        Ok(Plan {
            subtitles: episodes::subtitles_to_come(video, videos, &download.files).iter().map(|listed| of(listed)).collect(),
            next: episodes::following(videos, id).map(|next| of(&next.file.listed)),
            file,
            arrival,
            from,
        })
    }

    /// Waits a moment for the film's own subtitle files: only what the film
    /// is opened with takes part in choosing one.
    pub(super) async fn await_subtitles(&self, serial: u64, arriving: &Arc<Arriving>) {
        let begun = Instant::now();
        while begun.elapsed() < SUBTITLES_WITHIN && self.state().opening.as_ref().is_some_and(|opening| opening.serial == serial) {
            let subtitles = arriving.subtitles.clone();
            let all_there = self.blocking(move |player| Ok(subtitles.iter().all(|file| player.0.films.arrival(file).map_or(true, |arrival| arrival.is_whole())))).await.unwrap_or(true);
            if all_there || !matches!(arriving.stream.arrival().fetch, Fetch::Arriving { .. }) {
                return;
            }
            tokio::time::sleep(ROUND / 2).await;
        }
    }

    /// `given`: the subtitle files the film is opened with.
    pub(super) fn keep_late_subtitles(&self, arriving: &Arriving, download: &Playable, videos: &[Video], video: &Video, given: &[SideSubtitle]) {
        // As if they were all there: what they are called and which language they are in.
        let files: Vec<_> = download.files.iter().cloned().map(|file| crate::core::playable::PlayFile { state: PlayFileState::Ready, ..file }).collect();
        let all = episodes::subtitles(video, videos, &files, &[]);
        let forced = |name: &str| episodes::is_forced(name, &video.file.listed);
        // One the film is opened with is not in its tracks when they are told.
        let has = |language: &Option<String>| given.iter().any(|given| given.language == *language && !given.path.file_name().is_some_and(|name| forced(&name.to_string_lossy())));
        let missing = arriving.subtitles.iter().filter(|file| !forced(&file.listed)).filter_map(|file| {
            let path = &files.iter().find(|known| known.listed == file.listed)?.path;
            Some((file.clone(), all.iter().find(|side| side.path == *path && !has(&side.language))?.clone()))
        });
        arriving.course().late = missing.collect();
    }

    /// A film that another one took the place of before it was open.
    pub(super) fn part_with(&self, state: &mut State, film: Film) {
        state.parting.extend(film.arriving.map(|arriving| (Instant::now(), arriving)));
    }

    // ── The bell ──────────────────────────────────────────────────────────

    /// "Tell me when it is ready", or no more.
    pub async fn call(&self, download: DownloadRef, id: String, on: bool) -> AppResult<()> {
        self.blocking(move |player| {
            if !on {
                return player.end_call(&id);
            }
            let download = player.0.films.of(&download)?;
            let video = episodes::videos(&download).into_iter().find(|video| video.id == id).ok_or(PlayerError::Missing)?;
            let call = Call { film: id, info_hash: download.info_hash, listed: video.file.listed };
            let now = player.0.machine.now();
            player.0.db.run_blocking(|c| repo::call(c, &call, now))?;
            let mut state = player.state();
            if !state.calls.iter().any(|(known, _)| known.film == call.film) {
                state.calls.push((call, 0));
            }
            Ok(())
        })
        .await?;
        self.follow();
        Ok(())
    }

    /// Blocking.
    pub(super) fn end_call(&self, id: &str) -> AppResult<()> {
        if self.state().calls.iter().any(|(call, _)| call.film == id) {
            self.0.db.run_blocking(|c| repo::end_call(c, id))?;
            self.state().calls.retain(|(call, _)| call.film != id);
        }
        Ok(())
    }

    /// Those that wait to be called. The place of the first one that is not
    /// ready, if nobody watches. Blocking.
    fn ring(&self, calls: &[(Call, u32)]) -> AppResult<Option<Wish>> {
        let mut wish = None;
        for (call, sure) in calls {
            let file = file_of(&call.info_hash, &call.listed);
            let arrival = match self.0.films.arrival(&file) {
                Ok(arrival) => arrival,
                // It was taken out of the list. Anything else may be over in a moment.
                Err(AppError::NotFound(_)) => {
                    self.end_call(&call.film)?;
                    continue;
                }
                Err(_) => continue,
            };
            let place = self.0.db.run_blocking(|c| repo::places(c, [call.film.as_str()].into_iter()))?.remove(&call.film);
            let duration = self.length(&call.film, &arrival, place.as_ref().and_then(|place| place.duration));
            let begun = place.as_ref().filter(|place| episodes::is_begun(place)).map_or(0.0, |place| place.position);
            let from = flow::byte(arrival.bytes, begun, duration);
            let ready = arrival.is_whole() || (is_begun(&arrival) && flow::of(&arrival, from, duration) == Flow::Now);
            let sure = if ready { sure + 1 } else { 0 };
            if let Some((_, known)) = self.state().calls.iter_mut().find(|(known, _)| known.film == call.film) {
                *known = sure;
            }
            if sure >= SURE && self.0.machine.may_call() {
                // By its name of now; nobody is called for one without.
                let title = self.0.films.of(&DownloadRef::Hash(call.info_hash.clone())).ok().and_then(|download| episodes::videos(&download).into_iter().find(|video| video.id == call.film)).map(|video| video.title);
                self.end_call(&call.film)?;
                if let Some(title) = title {
                    tracing::info!("a film can be watched without a break");
                    self.0.machine.call(CallNote::Ready { info_hash: call.info_hash.clone(), id: call.film.clone(), title });
                }
                continue;
            }
            if wish.is_none() && !ready {
                let at = ends(&arrival, HEAD).or_else(|| hole(&arrival, from..arrival.bytes)).or_else(|| hole(&arrival, 0..arrival.bytes));
                wish = at.map(|at| Wish { file, at, alone: false });
            }
        }
        Ok(wish)
    }

    // ── The loop ──────────────────────────────────────────────────────────

    /// Starts it unless it runs, and makes it look now.
    pub(super) fn follow(&self) {
        {
            let mut state = self.state();
            if state.closing {
                return;
            }
            if std::mem::replace(&mut state.following, true) {
                drop(state);
                self.0.nudge.notify_one();
                return;
            }
        }
        let player = self.clone();
        tauri::async_runtime::spawn(async move {
            while let Ok(Some(next)) = player.blocking(|player| Ok(player.round())).await {
                let _ = tokio::time::timeout(next, player.0.nudge.notified()).await;
            }
        });
    }

    /// One look at everything; how long until the next. Blocking.
    fn round(&self) -> Option<Duration> {
        let (open, calls) = {
            let mut state = self.state();
            state.parting.retain(|(since, _)| since.elapsed() < PARTING);
            (state.arriving(), state.calls.clone())
        };
        for one in &open {
            match self.0.films.arrival(&one.arriving.file) {
                Ok(arrival) => drop(one.arriving.arrived(arrival)),
                // For a moment nobody knows: between the engine and the list of the finished ones.
                Err(err) => tracing::debug!(error = %err, "it is not known how much of an open film is there"),
            }
        }
        let called = self.ring(&calls).unwrap_or_else(|err| {
            tracing::warn!(error = %err, "the films somebody waits for could not be looked at");
            None
        });
        let wish = match open.first() {
            Some(lead) => Some(self.wish(lead)),
            None => called,
        };
        // Said last: it is the newest film that counts.
        let wished = wish.is_some();
        self.0.films.want(wish);
        for one in &open {
            self.explain(one);
            if one.opened && !one.over {
                self.add_late_subtitle(one);
            }
        }
        let mut state = self.state();
        // Not right after a wish: the film may have been closed since, and the wish would stand for ever.
        if state.closing || (!wished && state.arriving().is_empty() && state.calls.is_empty() && state.parting.is_empty()) {
            state.following = false;
            drop(state);
            return None;
        }
        Some(if open.is_empty() && state.arriving().is_empty() { SLOW_ROUND } else { ROUND })
    }

    /// What comes first now. Blocking.
    fn wish(&self, lead: &Open) -> Wish {
        let Open { film, arriving, opened, over } = lead;
        let arrival = arriving.stream.arrival();
        let place = if arriving.stream.asked().is_some() { arriving.stream.reading() } else { arriving.from };
        let waits = arriving.stream.waits();
        let rest = || hole(&arrival, place..arrival.bytes);
        let of_film = |at: u64| (arriving.file.clone(), at);
        let first_of = |file: &FileRef, of: fn(&Arrival) -> Option<u64>| {
            let arrival = self.0.films.arrival(file).ok()?;
            of(&arrival).map(|at| (file.clone(), at))
        };
        let subtitles = || arriving.subtitles.iter().find_map(|file| first_of(file, |arrival| hole(arrival, 0..arrival.bytes)));
        let has_time = arriving.begun.elapsed() < SUBTITLES_FIRST || rest().is_none_or(|at| at - place >= AHEAD);
        let found = (waits && !over)
            .then(rest)
            .flatten()
            .map(of_film)
            .or_else(|| has_time.then(subtitles).flatten())
            .or_else(|| ends(&arrival, HEAD).map(of_film))
            .or_else(|| rest().filter(|_| !over).map(of_film))
            .or_else(|| arriving.next.as_ref().and_then(|next| first_of(next, |arrival| ends(arrival, NEXT_HEAD))));
        // Nothing is missing: the place behind the end keeps the film known as the one that is watched.
        let (file, at) = found.unwrap_or_else(|| of_film(arrival.bytes));

        let (position, duration) = {
            let state = self.state();
            let playing = state.playing.as_ref().filter(|playing| playing.film.id == film.id);
            (playing.map(|playing| playing.position), playing.and_then(|playing| playing.duration))
        };
        let duration = self.length(&film.id, &arrival, duration);
        let from = position.filter(|_| *opened).map_or(place, |position| flow::byte(arrival.bytes, position, duration));
        let comes = matches!(arrival.fetch, Fetch::Arriving { .. }) && arrival.speed > 0;
        // For a moment: the downloads know how long they wait for that.
        let may_come = matches!(arrival.fetch, Fetch::Arriving { .. } | Fetch::Nobody | Fetch::Offline);
        let too_slow = matches!(flow::of(&arrival, from, duration), Flow::In { .. } | Flow::TooSlow) || (waits && *opened);
        let mut course = arriving.course();
        // Once they have made way it stays so: they would come and go with every quick minute.
        course.alone = !over && !arrival.is_whole() && ((may_come && course.alone) || (comes && too_slow));
        Wish { file, at, alone: course.alone }
    }

    /// Says on the player's screen why it waits.
    fn explain(&self, one: &Open) {
        let arriving = &one.arriving;
        if one.over || (one.opened && !arriving.stream.waits()) {
            arriving.course().said = None;
            return;
        }
        let place = if arriving.stream.asked().is_some() { arriving.stream.reading() } else { arriving.from };
        let now = reason(&arriving.stream.arrival(), place);
        {
            let mut course = arriving.course();
            if !course.sent || course.said.is_some_and(|(said, at)| said == now || at.elapsed() < SAY_EVERY) {
                return;
            }
            course.said = Some((now, Instant::now()));
        }
        self.say(&Request::Availability { id: &one.film.id, ranges: [], reason: now });
    }

    /// A subtitle file that came after the film was open, if it is in the
    /// language the user wants first, the film has none in it, and the user
    /// has picked none: the player shows an added one at once. Blocking.
    fn add_late_subtitle(&self, one: &Open) {
        let late = one.arriving.course().late.clone();
        if late.is_empty() {
            return;
        }
        let Ok(choice) = self.0.db.run_blocking(|c| repo::choice(c, &one.film.series)) else { return };
        let locale = self.0.machine.locale();
        let wanted = match choice.subtitle {
            Some(picked) => Some(picked),
            None => spoken(&self.state().settings.subtitles, locale).into_iter().next(),
        };
        let Some(wanted) = wanted.filter(|wanted| wanted != NONE) else { return one.arriving.course().late.clear() };
        let Some((file, side)) = late.into_iter().find(|(_, side)| side.language.as_deref() == Some(wanted.as_str())) else { return one.arriving.course().late.clear() };
        if !self.0.films.arrival(&file).is_ok_and(|arrival| arrival.is_whole()) {
            return;
        }
        one.arriving.course().late.clear();
        {
            let mut state = self.state();
            let Some(playing) = state.playing.as_mut().filter(|playing| playing.film.id == one.film.id) else { return };
            if playing.subtitle_picked || playing.subtitle_languages.contains(&wanted) {
                return;
            }
            playing.subtitle_added = true;
        }
        self.say(&Request::AddSubtitle(side));
    }
}

fn file_of(info_hash: &str, listed: &str) -> FileRef {
    FileRef { info_hash: info_hash.to_owned(), listed: listed.to_owned() }
}
