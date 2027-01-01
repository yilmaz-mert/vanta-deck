//! Orchestration of the torrent module: the `librqbit` session, previews,
//! downloads and their progress. Pure rules live in `paths` and `inspect`.
//!
//! Nothing starts on its own: a source is first previewed (metadata only),
//! and only a preview the user confirmed is added. Downloaded files are never
//! opened or run on their own: the only exception is a download's installer,
//! started after the user clicked "Kurulumu başlat" and confirmed the folder,
//! or — only for a download the user marked "Bitince kur" (Step 16.17,
//! `autopilot`) — the silent install engine once it finished, behind a UAC
//! prompt every time. The repack's wizard never opens by itself.
//!
//! A finished download leaves the engine (`completed_torrents` keeps it):
//! librqbit holds a torrent's files open even while paused, and Windows then
//! refuses installers and deletes with "in use by another process".
//!
//! The session itself (with its DHT and the DHT's minute-by-minute file
//! write) stops once it held nothing — no download, paused, failed or
//! seeding, no preview being read — for [`IDLE_STOP`]; the next preview or
//! download starts a new one.

use std::cell::LazyCell;
use std::collections::{HashMap, HashSet};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant, SystemTime};

use librqbit::api::{Api, TorrentIdOrHash};
use librqbit::dht::DhtPersistenceConfig;
use librqbit::limits::LimitsConfig;
use librqbit::{
    AddTorrent, AddTorrentOptions, AddTorrentResponse, DhtSessionConfig, ListOnlyResponse, ManagedTorrent, PeerConnectionOptions, Session,
    SessionOptions, SessionPersistenceConfig, TorrentStatsState,
};
use tauri::async_runtime::JoinHandle;
use tauri::{AppHandle, Emitter, Manager};
use tokio::sync::broadcast::error::RecvError;
use tokio::sync::watch;

use super::ahead::{self, Pointer};
use super::announce::{self, Announcer, Card, Chain, News};
use super::automation::AutoHold;
use super::autopilot::{self, Autopilot, Halt, Situation};
use super::completion::{Phase, Watch};
use super::film_folder::{self, Around};
use super::inspect::{Inspections, Ready};
use super::engine::{self, EngineArgs};
use super::install_run::{self, EngineRun, Installs, KeptEntries, Started};
use super::installer::{self, VerifyProgress, VerifyReport};
use super::library_ask::{AfterRun, Answer, LibraryWaits, after_run};
use super::payload;
use super::model::{
    AfterDownload, AutoInstallStage, AutoInstallStop, AutoInstallView, CompletedDownload, CompletedFile, CompletedRecord, CompletedUpdate, Content, DeletedSetup, DestinationSpace, DownloadFailure, FilmFolder,
    InspectSource, InspectState, InspectUpdate, InstallEngine, InstallOptionsInput, InstallPhase, InstallPlan, InstallProgress, InstallTarget,
    JustFinished, PREVIEW_FILES, PartialInstall, PayloadKind, PlacedGame, PlanDrop, PlanDropped, PriorityMode, ProbeReport, Preview, PreviewFile, SetupFate, SetupInfo, TakenFilm, TorrentProgress, TorrentRow,
    TorrentSettings, TorrentSettingsInput, TorrentStatus, VerifyUpdate, Waiting, MAX_LIMIT_KBPS,
};
use super::pieces;
use super::playable::{self, Listed};
use super::played::{self, LibraryGames};
use super::progress::Meter;
use super::sidecar::{self, RunDir, RunMeta};
use super::space;
use super::stall::{self, Change, Flow};
use super::taskbar::Feed;
use super::paths::{self, Forbidden};
use std::num::NonZeroU32;
use super::repo::{self, LibraryGame};
use super::saved::{self, Mended, NotLoaded, Saved};
use crate::core::appearance::{AppearanceStore, system_locale};
use crate::core::busy::{Busy, BusyItem, BusyKind};
use crate::core::clock::unix_now;
use crate::core::db::{self, Db};
use crate::core::error::{AppError, AppResult, ErrorCode};
use crate::core::event_bus::{DomainEvent, DownloadSource, EventBus, InstallLibraryOutcome, TorrentAutomationCommand};
use crate::core::fence::Fence;
use crate::core::film_files::content_of;
use crate::core::folder_move::{self, MoveError, MoveProgress, Route};
use crate::core::folder_remove::{TreeSize, holds_something, tree_size};
use crate::core::folder_rights;
use crate::core::held_folders::{Held, HeldFolders, Hold, Holder};
use crate::core::inno::same_folder;
use crate::core::links::is_link;
use crate::core::playable::{Arrival, DownloadRef, Fetch, FileRef, Listing, Playable, PlayableFiles, PlayFileState, Supply, Wish};
use crate::core::sidecar::LockedBinary;
use crate::core::title::named_alike;
use crate::core::{internet, magnet, shell, toast};

/// A preview step (`InspectUpdate`), to every window.
pub const CONFIRM_EVENT: &str = "vanta://torrent-confirm";
/// The downloads (`TorrentProgress`): looked at every second, sent to each
/// shown window that does not have them yet.
pub const PROGRESS_EVENT: &str = "vanta://torrent-progress";
/// Finished downloads out of the engine (`CompletedUpdate`), on every change.
pub const COMPLETED_EVENT: &str = "vanta://torrent-completed";
/// MD5 verification progress (`VerifyUpdate`), a few times a second.
pub const VERIFY_EVENT: &str = "vanta://install-verify";
/// A ready game being moved (`MoveProgress`, `gameId` = the download's id).
pub const PLACE_EVENT: &str = "vanta://download-move-progress";
/// A film being taken into the film folder (`MoveProgress`; one at a time, `gameId` empty).
pub const FILM_EVENT: &str = "vanta://film-move-progress";

/// `$APPDATA/torrent-session/`: the session's own state (list, resume data, DHT).
pub const SESSION_DIR: &str = "torrent-session";
/// Downloads automation paused (ids), kept until it resumes them: librqbit
/// saves the paused flag, so after a crash they would stay paused for good.
const HOLD_FILE: &str = "automation-paused.json";
/// Created inside the user's Downloads folder while no folder was chosen.
const DEFAULT_SUBFOLDER: &str = "Vanta Deck";

const MAGNET_TIMEOUT: Duration = Duration::from_secs(25);
const MAX_TORRENT_BYTES: usize = 10 * 1024 * 1024;
const TICK: Duration = Duration::from_secs(1);
const STOP_TIMEOUT: Duration = Duration::from_secs(5);
const ALREADY_ADDED: &str = "Bu torrent zaten indirmeler listesinde";
const OVERLAPS_DOWNLOAD: &str = "Oyun indirme klasörünün içine ya da onu kapsayan bir klasöre kurulamaz";
/// What the install engine leaves free on the game's drive (`install.rs`).
const ENGINE_MARGIN: u64 = 1024 * 1024 * 1024;
/// "Kur ve unut": how often the line is looked at without a reason to.
const PUMP_TICK: Duration = Duration::from_secs(3);
/// After the start, before a chain left from the last run may start (the
/// library first finds the games that are open).
const PUMP_FIRST: Duration = Duration::from_secs(15);
/// How long the library gets to answer `GameInstalled`.
const LIBRARY_WAIT: Duration = Duration::from_secs(120);
const BYTES_PER_MIB: f64 = 1_048_576.0;
/// How long an answer to "which windows can be seen" is used without asking
/// again, and at most how often a running install's snapshot reaches the
/// windows nobody sees.
const SHOWN_FOR: Duration = Duration::from_secs(1);
/// A session that held no download and was not asked for this long stops
/// (its DHT and its file writes with it); the next preview or download
/// starts a new one.
const IDLE_STOP: Duration = Duration::from_secs(10 * 60);
/// How often the place a film is watched at is looked at without a new one:
/// its download may have been started again, and new ones may have come.
const AHEAD_TICK: Duration = Duration::from_secs(2);
/// The downloads that made way for a film stay paused for so long when nobody sends it anything.
const LULL: Duration = Duration::from_secs(45);
/// What each peer of a film is asked for at once (the engine's own is 128):
/// with less on its way, the place one goes to comes sooner. Not less than
/// this, or one far away is never asked for as much as it could send.
const FILM_WINDOW: usize = 64;
/// How long an answer to "is the internet there" is used for a film.
const ONLINE_FOR: Duration = Duration::from_secs(60);

/// The running session and when it was last needed.
struct SessionSlot<S = Session> {
    running: Option<Arc<S>>,
    /// Last asked for ([`SessionSlot::in_use`]) or seen holding a download.
    needed_at: Instant,
}

impl<S> SessionSlot<S> {
    /// The running session for a use that may add to it (a preview, a new
    /// download): it is not stopped as idle under that use.
    fn in_use(&mut self, now: Instant) -> Option<Arc<S>> {
        self.needed_at = now;
        self.running.clone()
    }

    /// One look at session `seen`: it holds downloads (or previews), or not.
    /// Gives the session back to stop when it is still the running one and
    /// has held nothing, unasked for, for [`IDLE_STOP`]; it is then no
    /// longer running.
    fn idle_check(&mut self, seen: &Arc<S>, holds: bool, now: Instant) -> Option<Arc<S>> {
        if !self.running.as_ref().is_some_and(|running| Arc::ptr_eq(running, seen)) {
            return None;
        }
        if holds {
            self.needed_at = now;
            return None;
        }
        if now.saturating_duration_since(self.needed_at) < IDLE_STOP {
            return None;
        }
        self.running.take()
    }
}

/// A source checked on the Rust side, ready to be read.
enum Source {
    /// A magnet the catalog sent.
    Catalog(String),
    /// A magnet the user pasted.
    Magnet(String),
    File(PathBuf),
}

impl Source {
    /// The word for the log: never the link or the path.
    fn kind(&self) -> &'static str {
        match self {
            Self::Catalog(_) => "catalog",
            Self::Magnet(_) => "magnet",
            Self::File(_) => "file",
        }
    }
}

/// Cheap `Clone` handle; all clones share state.
#[derive(Clone)]
pub struct Torrents {
    inner: Arc<Inner>,
}

struct Inner {
    app: AppHandle,
    db: Db,
    bus: EventBus,
    session_dir: PathBuf,
    forbidden: Forbidden,
    /// Started on first use (or at launch when there are downloads to
    /// resume), stopped after [`IDLE_STOP`] with nothing in it.
    session: Mutex<SessionSlot>,
    /// Sessions start one at a time.
    session_start: tokio::sync::Mutex<()>,
    /// The version of the saved list last copied (`saved::keep_copy`).
    copied: Mutex<Option<saved::Stamp>>,
    /// Saved downloads the engine did not take at its last start. They keep
    /// their ids: librqbit gives those to no other download.
    not_loaded: Mutex<Vec<NotLoaded>>,
    /// The user was told that the list cannot be written, and it still cannot.
    list_stuck: AtomicBool,
    /// Every saved download is in the engine or in `not_loaded` (`Listing::ready`).
    all_known: AtomicBool,
    /// Told when a film came, went or moved.
    films: PlayableFiles,
    /// What the films of the engine were like at the last look (`film_mark`).
    films_seen: Mutex<u64>,
    inspections: Mutex<Inspections>,
    /// Running previews, so a cancel stops the work too.
    resolving: Mutex<HashMap<u64, JoinHandle<()>>>,
    seed_on_complete: AtomicBool,
    /// Finished torrents already paused (or left seeding) this run: a torrent
    /// the user resumes afterwards is not paused again.
    settled: Mutex<HashSet<usize>>,
    /// What the automation engine paused or limited, so only that is undone.
    auto: Mutex<AutoHold>,
    /// Knows when the last running download finished (`AllDownloadsCompleted`).
    completion: Mutex<Watch>,
    /// Torrents seen downloading this run: their archiving is "just finished".
    downloading_seen: Mutex<HashSet<usize>>,
    /// The last figures of every download, the last minute and this session.
    meter: Mutex<Meter>,
    /// Running downloads that get nothing.
    stall: Mutex<stall::Clock>,
    /// Whoever pauses or resumes for automation or a film: one at a time, from
    /// reading how they stand to having carried it out.
    holding: tokio::sync::Mutex<()>,
    /// The place a film is watched at (`ahead`).
    ahead: watch::Sender<Option<Wish>>,
    /// When it was asked last if the internet is there, and that it was not.
    offline: Mutex<(Option<Instant>, bool)>,
    /// What the windows have.
    sent: Mutex<Sent>,
    /// Which windows can be seen (progress goes only to those).
    viewers: Arc<Viewers>,
    /// Completed records being verified (one run per record).
    verifying: Mutex<HashSet<i64>>,
    /// What each finished download's folder held when last read, by record.
    surveys: Mutex<HashMap<i64, Survey>>,
    /// The ready game being moved into its place, or the film being taken into
    /// the film folder: one move at a time.
    placing: Mutex<Option<Placing>>,
    /// What the taskbar button shows of all this.
    taskbar: Arc<Feed>,
    /// The installer run on screen: one at a time (`install_run`).
    installs: Installs,
    /// `$APPLOCALDATA/install-runs`: one folder per engine run.
    runs_root: PathBuf,
    /// The last engine probe of each finished download (the allow-list its
    /// install's components are checked against).
    probes: Mutex<HashMap<i64, ProbeReport>>,
    /// "Kur ve unut": the plans and the chains of finished downloads.
    autopilot: Mutex<Autopilot>,
    /// Who waits for the library's answer to a game no chain installed.
    library_waits: LibraryWaits,
    /// Held while a chain ends and says so, and while finished downloads that
    /// are over leave the list: the end is told before the card goes.
    ending: tokio::sync::Mutex<()>,
    /// Which of the engine's torrents are films (`TorrentRow.content`), by its
    /// ids: their files never change, and the rows are made every second.
    contents: Mutex<HashMap<usize, Option<Content>>>,
    /// What the app is in the middle of (games open, for the line).
    busy: Busy,
    /// The folders every module uses now, this one too: asked before files go.
    holders: HeldFolders,
    /// Moves the line now rather than at the next tick.
    autopilot_wake: Arc<tokio::sync::Notify>,
    /// What the Windows notifications said, and what waits for a game to end.
    announcer: Mutex<Announcer>,
}

/// A finished download or a film being moved.
struct Placing {
    /// The finished downloads whose files go.
    ids: Vec<i64>,
    /// It is a film from another folder.
    film: bool,
    /// Where that film lies and where it goes, once checked.
    route: Option<Route>,
    name: String,
    cancel: Arc<AtomicBool>,
}

/// The downloads last sent, and the windows that have them.
#[derive(Default)]
struct Sent {
    progress: Option<TorrentProgress>,
    to: HashSet<String>,
}

/// Which windows can be seen. Asking waits for the main thread, so it is
/// asked off the async workers; the last answer serves whoever cannot wait.
#[derive(Default)]
struct Viewers {
    /// The windows shown at the last look, and when that was.
    last: Mutex<Option<(Instant, Vec<String>)>>,
    asking: AtomicBool,
}

impl Viewers {
    /// Looks now.
    async fn ask(&self, app: &AppHandle) -> Vec<String> {
        let handle = app.clone();
        let shown = tauri::async_runtime::spawn_blocking(move || shell::shown_windows(&handle))
            .await
            // What cannot be told counts as shown.
            .unwrap_or_else(|_| app.webview_windows().into_keys().collect());
        *lock(&self.last) = Some((Instant::now(), shown.clone()));
        shown
    }

    /// The last answer (`None`: there is none yet); one older than
    /// [`SHOWN_FOR`] is asked again in the background.
    fn known(self: &Arc<Self>, app: &AppHandle) -> Option<Vec<String>> {
        let last = lock(&self.last).clone();
        let stale = last.as_ref().is_none_or(|(at, _)| at.elapsed() >= SHOWN_FOR);
        if stale && !self.asking.swap(true, Ordering::SeqCst) {
            let (viewers, app) = (self.clone(), app.clone());
            tauri::async_runtime::spawn(async move {
                viewers.ask(&app).await;
                viewers.asking.store(false, Ordering::SeqCst);
            });
        }
        last.map(|(_, shown)| shown)
    }
}

/// What `payload::detect` found in a finished download's folder, and the
/// facts it holds for.
struct Survey {
    key: SurveyKey,
    payload: payload::Payload,
}

/// A record's facts and its folder's last change (an entry added, removed or
/// renamed in it): when any differs, the folder is read again.
#[derive(PartialEq, Eq)]
struct SurveyKey {
    folder: String,
    files: usize,
    bytes: u64,
    installed_at: Option<i64>,
    wiped: bool,
    modified: Option<SystemTime>,
}

/// Holds `Inner::placing` for one move; free again when dropped.
struct PlacingSlot {
    inner: Arc<Inner>,
    cancel: Arc<AtomicBool>,
}

impl Drop for PlacingSlot {
    fn drop(&mut self) {
        *lock(&self.inner.placing) = None;
    }
}

/// A game or a film is open: notifications wait.
fn games_open(busy: &Busy) -> bool {
    busy.current().iter().any(|item| item.kind.fills_the_screen())
}

/// What the notifications read of a card.
fn card_of(item: &CompletedDownload) -> Card<'_> {
    Card {
        id: item.id,
        name: &item.name,
        kind: item.kind,
        chain: item.auto_install.as_ref().map(|chain| Chain { stage: chain.stage, stop: chain.stop, library: chain.library }),
    }
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The engine's own message may hold a tracker address (and its passkey), so
/// only a fixed text reaches the user and the log.
fn fixed_error<E>(message: &'static str) -> impl Fn(E) -> AppError {
    move |_| AppError::Remote(message.into())
}

impl Torrents {
    pub fn new(app: AppHandle, db: Db, bus: EventBus, busy: Busy, holders: HeldFolders, films: PlayableFiles, session_dir: PathBuf) -> AppResult<Self> {
        let (_, seed) = db.run_blocking(|c| repo::settings(c))?;
        // Before the session resumes: a download finishing then finds its plan.
        let autopilot = restored_autopilot(&db)?;
        let runs_root = app.path().app_local_data_dir()?.join(sidecar::RUNS_DIR);
        let taskbar = Arc::new(Feed::new(app.clone()));
        let viewers = Arc::new(Viewers::default());
        Ok(Self {
            inner: Arc::new(Inner {
                installs: Installs::with_emitter(install_emitter(app.clone(), db.clone(), taskbar.clone(), viewers.clone())),
                taskbar,
                app,
                db,
                bus,
                session_dir,
                forbidden: Forbidden::of_this_system(),
                session: Mutex::new(SessionSlot { running: None, needed_at: Instant::now() }),
                session_start: tokio::sync::Mutex::new(()),
                copied: Mutex::new(None),
                not_loaded: Mutex::new(Vec::new()),
                list_stuck: AtomicBool::new(false),
                all_known: AtomicBool::new(false),
                films,
                films_seen: Mutex::new(0),
                inspections: Mutex::new(Inspections::default()),
                resolving: Mutex::new(HashMap::new()),
                seed_on_complete: AtomicBool::new(seed),
                settled: Mutex::new(HashSet::new()),
                auto: Mutex::new(AutoHold::default()),
                completion: Mutex::new(Watch::default()),
                downloading_seen: Mutex::new(HashSet::new()),
                meter: Mutex::new(Meter::default()),
                stall: Mutex::new(stall::Clock::default()),
                holding: tokio::sync::Mutex::default(),
                ahead: watch::Sender::new(None),
                offline: Mutex::new((None, false)),
                sent: Mutex::new(Sent::default()),
                viewers,
                verifying: Mutex::new(HashSet::new()),
                surveys: Mutex::new(HashMap::new()),
                placing: Mutex::new(None),
                runs_root,
                probes: Mutex::new(HashMap::new()),
                autopilot: Mutex::new(autopilot),
                library_waits: LibraryWaits::default(),
                ending: tokio::sync::Mutex::new(()),
                contents: Mutex::new(HashMap::new()),
                busy,
                holders,
                announcer: Mutex::new(Announcer::default()),
                autopilot_wake: Arc::new(tokio::sync::Notify::new()),
            }),
        })
    }

    /// At launch: an engine run that ended while the app was closed is shown
    /// again (`interrupted`), and old run folders beyond the last 5 go.
    pub fn restore_install_runs(&self) {
        let torrents = self.clone();
        tauri::async_runtime::spawn(async move {
            let root = torrents.inner.runs_root.clone();
            let found = blocking(move || {
                let found = RunDir::unfinished(&root).map(|(dir, meta)| {
                    let events = dir.read_events();
                    let alive = install_run::restored_pid(&events).is_some_and(process_exists);
                    let (progress, fresh) = install_run::restored_progress(&meta, &events, alive);
                    dir.mark_ended();
                    (progress, dir, fresh)
                });
                RunDir::prune(&root, sidecar::RUNS_KEPT);
                Ok(found)
            })
            .await;
            match found {
                Ok(Some((progress, dir, fresh))) => {
                    tracing::info!(phase = ?progress.phase, "an install run ended while the app was closed");
                    torrents.inner.installs.restore(progress, dir, fresh);
                }
                Ok(None) => {}
                Err(err) => tracing::warn!(error = %err, "could not read the last install runs"),
            }
        });
    }

    // ── Session ──────────────────────────────────────────────────────────

    /// Downloads left from the last run resume at launch; without any, no
    /// socket is opened until the user previews something.
    pub fn resume_saved_session(&self) {
        let torrents = self.clone();
        tauri::async_runtime::spawn(async move {
            let saved = {
                // Not under a session that starts right now.
                let _starting = torrents.inner.session_start.lock().await;
                if torrents.running().is_some() {
                    return;
                }
                torrents.open_saved().await
            };
            match saved {
                Ok(saved) if saved.is_empty() => {
                    let stuck = torrents.inner.list_stuck.load(Ordering::SeqCst);
                    return torrents.knows_all(!stuck);
                }
                Ok(_) => {}
                Err(err) => return tracing::warn!(error = %err, "could not read the list of downloads"),
            }
            if let Err(err) = torrents.session().await {
                tracing::warn!(error = %err, "could not resume the torrent session");
            }
        });
    }

    /// The running session for a preview or a new download; started when
    /// there is none (at first use, or after it stopped for being idle).
    async fn session(&self) -> AppResult<Arc<Session>> {
        let running = lock(&self.inner.session).in_use(Instant::now());
        if let Some(session) = running {
            return Ok(session);
        }
        let _starting = self.inner.session_start.lock().await;
        let running = lock(&self.inner.session).in_use(Instant::now());
        if let Some(session) = running {
            return Ok(session);
        }
        let saved = self.open_saved().await?;
        // Until each of them is on one side or the other.
        self.inner.all_known.store(false, Ordering::SeqCst);
        let started = if self.inner.list_stuck.load(Ordering::SeqCst) {
            Err(AppError::Remote("İndirme listesi yazılamadı; Windows sürücüsünde yer açıp yeniden dene".into()))
        } else {
            self.start_session().await
        };
        let loaded: HashSet<usize> = started.iter().flat_map(handles).map(|handle| handle.id()).collect();
        let not_loaded = blocking(move || Ok(saved::not_loaded(saved, &loaded))).await?;
        if !not_loaded.is_empty() {
            tracing::warn!(count = not_loaded.len(), "saved downloads are not in the torrent session");
        }
        *lock(&self.inner.not_loaded) = not_loaded;
        let session = match started {
            Ok(session) => session,
            Err(err) => {
                self.publish_rows(self.rows(None));
                self.knows_all(!self.inner.list_stuck.load(Ordering::SeqCst));
                return Err(err);
            }
        };
        self.resume_after_crash(&session).await;
        {
            let mut slot = lock(&self.inner.session);
            slot.running = Some(session.clone());
            slot.needed_at = Instant::now();
        }
        self.knows_all(true);
        self.spawn_progress_loop(&session);
        tracing::info!("torrent session started");
        Ok(session)
    }

    fn knows_all(&self, all: bool) {
        self.inner.all_known.store(all, Ordering::SeqCst);
        self.inner.films.changed();
    }

    /// The downloads the last run left, in a list the engine can read
    /// (`saved`). Told to the user when that took a repair, window or not: the
    /// downloads they remember are paused, or not there. When it cannot be
    /// repaired now (`list_stuck`), that is told once and the engine is not
    /// started. Only while no session runs.
    async fn open_saved(&self) -> AppResult<Vec<Saved>> {
        let dir = self.inner.session_dir.clone();
        let (saved, mended) = blocking(move || saved::open(&dir)).await?;
        let stuck = mended == Some(Mended::Stuck);
        let told = self.inner.list_stuck.swap(stuck, Ordering::SeqCst) && stuck;
        if let Some(mended) = mended.filter(|_| !told) {
            tracing::warn!(?mended, "the list of downloads had to be repaired");
            let news = match mended {
                Mended::Restored(count) => News::ListRestored { count },
                Mended::Lost => News::ListLost,
                Mended::Stuck => News::ListStuck,
            };
            let torrents = self.clone();
            tauri::async_runtime::spawn_blocking(move || torrents.toast(&[news]));
        }
        Ok(saved)
    }

    /// Copies the saved list after a change (`saved`).
    async fn keep_list(&self) {
        let (dir, last) = (self.inner.session_dir.clone(), *lock(&self.inner.copied));
        if let Ok(stamp) = blocking(move || Ok(saved::keep_copy(&dir, last))).await {
            *lock(&self.inner.copied) = stamp;
        }
    }

    /// The session if it runs; never starts one.
    fn running(&self) -> Option<Arc<Session>> {
        lock(&self.inner.session).running.clone()
    }

    async fn start_session(&self) -> AppResult<Arc<Session>> {
        let dir = self.inner.session_dir.clone();
        tokio::fs::create_dir_all(&dir).await?;
        let (down, up) = self.inner.db.run(|c| repo::limits(c)).await?;
        // A game started before the first download: its temporary limit
        // applies, never looser than the user's own.
        let down = lock(&self.inner.auto).effective_limit(down);
        let mut options = session_options(&dir, down, up);
        // A start that fails (or is given up half-way) takes the DHT it had
        // already opened with it; librqbit alone would leave that running.
        let unfinished = options.cancellation_token.get_or_insert_default().clone().drop_guard();
        // Every torrent gets its own folder, so the default is never used.
        let session = Session::new_with_opts(dir, options).await.map_err(|_| {
            tracing::warn!("torrent session did not start");
            AppError::Remote("Torrent istemcisi başlatılamadı".into())
        })?;
        unfinished.disarm();
        Ok(session)
    }

    /// Stops a session the progress loop found idle ([`IDLE_STOP`]): it held
    /// no download, so nothing is paused and no resume data is lost. What is
    /// kept by engine id goes with it (a new session numbers anew).
    async fn stop_idle(&self, session: Arc<Session>) {
        lock(&self.inner.settled).clear();
        lock(&self.inner.downloading_seen).clear();
        lock(&self.inner.contents).clear();
        if lock(&self.inner.auto).let_go_all(&[]) {
            self.save_hold().await;
        }
        match tokio::time::timeout(STOP_TIMEOUT, session.stop()).await {
            Ok(()) => tracing::info!(idle_minutes = IDLE_STOP.as_secs() / 60, "idle torrent session stopped"),
            Err(_) => tracing::warn!("idle torrent session did not stop in time"),
        }
    }

    /// Stops the session (pauses everything, writes resume data). Bounded, so
    /// closing the app never hangs on the network.
    pub async fn shutdown(&self) {
        self.stop_placing().await;
        let Some(session) = self.running() else { return };
        // Downloads automation paused for a game must not stay paused in the
        // saved session: the next run would find them stopped for no reason.
        self.automation(TorrentAutomationCommand::ResumeAll).await;
        // Nor those that made way for a film.
        self.make_way(&session, None).await;
        match tokio::time::timeout(STOP_TIMEOUT, session.stop()).await {
            Ok(()) => tracing::info!("torrent session stopped"),
            Err(_) => tracing::warn!("torrent session did not stop in time"),
        }
        self.keep_list().await;
    }

    // ── Previews ─────────────────────────────────────────────────────────

    /// Starts a preview; the result arrives as [`CONFIRM_EVENT`] updates.
    pub async fn inspect(&self, source: InspectSource) -> AppResult<u64> {
        let (source, title) = match source {
            InspectSource::Magnet { value } => (Source::Magnet(magnet::parse(&value)?), "Magnet bağlantısı".to_owned()),
            InspectSource::File { path } => {
                let path = torrent_file_path(&path)?;
                let title = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                (Source::File(path), title)
            }
            InspectSource::Completed { id } => {
                let record = self.inner.db.run(move |c| repo::get_completed(c, id)).await?;
                (Source::Magnet(same_torrent(&record.info_hash)?), record.name)
            }
        };
        self.begin(source, title)
    }

    fn begin(&self, source: Source, title: String) -> AppResult<u64> {
        let id = lock(&self.inner.inspections).begin(unix_now())?;
        self.confirm(InspectUpdate { id, title: title.clone(), state: InspectState::Resolving });
        // Held while spawning, so the task's own removal happens after the insert.
        let mut resolving = lock(&self.inner.resolving);
        let torrents = self.clone();
        let task = tauri::async_runtime::spawn(async move {
            let state = match torrents.resolve(source).await {
                Ok(ready) => {
                    let preview = ready.preview.clone();
                    lock(&torrents.inner.inspections).ready(id, ready).then_some(InspectState::Ready { preview })
                }
                Err(err) => {
                    lock(&torrents.inner.inspections).fail(id).then(|| InspectState::failed(&err))
                }
            };
            lock(&torrents.inner.resolving).remove(&id);
            if let Some(state) = state {
                torrents.confirm(InspectUpdate { id, title, state });
            }
        });
        resolving.insert(id, task);
        Ok(id)
    }

    pub fn cancel_inspect(&self, id: u64) {
        lock(&self.inner.inspections).cancel(id);
        if let Some(task) = lock(&self.inner.resolving).remove(&id) {
            task.abort();
        }
    }

    fn confirm(&self, update: InspectUpdate) {
        if let Err(err) = self.inner.app.emit(CONFIRM_EVENT, &update) {
            tracing::warn!(error = %err, "could not emit torrent-confirm");
        }
    }

    /// Reads the metadata only: no file is created and no piece downloaded.
    async fn resolve(&self, source: Source) -> AppResult<Ready> {
        let kind = source.kind();
        let add = match source {
            Source::Catalog(link) | Source::Magnet(link) => AddTorrent::from_url(link),
            Source::File(path) => AddTorrent::from_bytes(read_torrent_file(path).await?),
        };
        let session = self.session().await?;
        let options = AddTorrentOptions { list_only: true, ..AddTorrentOptions::default() };
        let response = tokio::time::timeout(MAGNET_TIMEOUT, session.add_torrent(add, Some(options)))
            .await
            .map_err(|_| AppError::MetadataTimeout { secs: MAGNET_TIMEOUT.as_secs() })?
            .map_err(fixed_error("Torrent okunamadı (geçersiz ya da bozuk)"))?;
        let AddTorrentResponse::ListOnly(listed) = response else {
            return Err(AppError::Conflict(ALREADY_ADDED.into()));
        };
        let info_hash = listed.info_hash.as_string();
        if lock(&self.inner.not_loaded).iter().any(|waiting| waiting.saved.info_hash.eq_ignore_ascii_case(&info_hash)) {
            return Err(AppError::Conflict(ALREADY_ADDED.into()));
        }
        // Only the folder this one goes to has to be known.
        let (downloads, films) = (self.preview_destination(false).await, self.preview_destination(true).await);
        ready_from(&listed, |content| if content.is_some() { films } else { downloads }, kind)
    }

    // ── Downloads ────────────────────────────────────────────────────────

    /// Adds a confirmed preview into a new folder of its own inside
    /// `destination` (or the folder of the settings: films have their own, the
    /// one the preview named whatever is then chosen). A film takes no install
    /// plan, nor does a choice that leaves only a film.
    pub async fn add(&self, id: u64, destination: Option<String>, selected_files: Option<Vec<usize>>, plan: Option<InstallPlan>) -> AppResult<()> {
        // Confirmation first: an unknown or stale id creates nothing. The
        // preview is used up even if the folder or the plan is refused below.
        let ready = lock(&self.inner.inspections).take_ready(id, unix_now())?;
        let film = ready.preview.content.is_some();
        let installs = !film && ready.chosen_content(selected_files.as_deref()).is_none();
        let only_files = ready.only_files(selected_files)?;
        let all_files = only_files.is_none();
        let plan = match plan.filter(|_| installs) {
            Some(plan) => Some(self.checked_plan(plan, ready.preview.name.clone(), None).await?),
            None => None,
        };
        let destination = match destination {
            Some(raw) => {
                let forbidden = self.inner.forbidden.clone();
                blocking(move || paths::check_destination(&raw, &forbidden)).await?
            }
            None => self.download_dir(film, true).await?,
        };
        let name = paths::folder_name(&ready.preview.name, &ready.info_hash);
        // Started first: only then it is known which saved downloads it left out.
        let session = self.session().await?;
        let taken: Vec<PathBuf> = self.listed_folders().await?.into_iter().map(|listed| listed.folder).collect();
        let game = plan.as_ref().map(|plan| PathBuf::from(plan.target(&ready.preview.name)));
        let (folder, refused) = blocking(move || {
            let folder = paths::unique_folder(&destination, &name, &taken)?;
            std::fs::create_dir(&folder)?;
            let refused = game.is_some_and(|game| installer::overlaps(&game, &folder));
            Ok((folder, refused))
        })
        .await?;
        let Some(output) = folder.to_str().filter(|_| !refused).map(str::to_owned) else {
            if let Err(err) = blocking(move || Ok(std::fs::remove_dir(&folder)?)).await {
                tracing::warn!(error = %err, "could not remove an unused download folder");
            }
            let why = if refused { OVERLAPS_DOWNLOAD } else { "İndirme klasörünün yolu desteklenmiyor; başka bir klasör seçin" };
            return Err(AppError::InvalidInput(why.into()));
        };
        let options = AddTorrentOptions {
            output_folder: Some(output),
            // The folder was just made empty for this torrent alone.
            overwrite: true,
            only_files,
            // Only here: the engine does not write it down, and takes its own again after a restart.
            peer_opts: film.then(|| PeerConnectionOptions { max_request_window: Some(FILM_WINDOW), ..PeerConnectionOptions::default() }),
            ..AddTorrentOptions::default()
        };
        let added = session.add_torrent(AddTorrent::from_bytes(ready.torrent), Some(options)).await;
        let result = match added {
            Ok(AddTorrentResponse::Added(..)) => Ok(()),
            Ok(_) => Err(AppError::Conflict(ALREADY_ADDED.into())),
            Err(err) => Err(fixed_error("Torrent eklenemedi")(err)),
        };
        if result.is_err()
            && let Err(err) = blocking(move || Ok(std::fs::remove_dir(&folder)?)).await
        {
            tracing::warn!(error = %err, "could not remove an unused download folder");
        }
        result?;
        // The size of the whole torrent; no name, no folder.
        tracing::info!(kind = ready.kind, bytes = ready.preview.total_bytes, all_files, "download added");
        if let Some(plan) = plan {
            self.save_plan(ready.info_hash, plan).await?;
        }
        self.publish_progress(&session);
        Ok(())
    }

    /// The room on the drive a new download would go to (`None` = the folder
    /// of the settings, the one for films with `film`). Reads only.
    pub async fn destination_space(&self, destination: Option<String>, film: bool) -> AppResult<DestinationSpace> {
        let path = match destination {
            Some(raw) => {
                let forbidden = self.inner.forbidden.clone();
                blocking(move || paths::check_destination(&raw, &forbidden)).await?
            }
            None => self.preview_destination(film).await?,
        };
        let unfinished: Vec<(PathBuf, u64)> = match self.running() {
            Some(session) => {
                let meter = lock(&self.inner.meter);
                handles(&session)
                    .iter()
                    .filter_map(|h| meter.left(h.id()).map(|left| (h.output_folder().to_path_buf(), left)))
                    .collect()
            }
            None => Vec::new(),
        };
        blocking(move || Ok(space::for_download(&space::drives(), &path, &unfinished))).await
    }

    pub fn list(&self) -> Vec<TorrentRow> {
        self.rows(self.running().as_ref())
    }

    /// Every download as the windows show it, by id: those of `session`, and
    /// the saved ones that are not in it.
    fn rows(&self, session: Option<&Arc<Session>>) -> Vec<TorrentRow> {
        let mut rows = Vec::new();
        if let Some(session) = session {
            let api = Api::new(session.clone(), None);
            let all = handles(session);
            let mut flows = Vec::new();
            for handle in &all {
                let (row, flow) = row_of(&api, handle);
                rows.push(row);
                flows.extend(flow);
            }
            self.watch_stalls(&flows, &mut rows);
            let mut contents = lock(&self.inner.contents);
            contents.retain(|id, _| all.iter().any(|handle| handle.id() == *id));
            let pilot = self.pilot();
            for (row, handle) in rows.iter_mut().zip(&all) {
                row.content = known_content(&mut contents, handle);
                row.install_plan = pilot.planned(&handle.info_hash().as_string(), &row.name);
            }
        }
        let loaded: HashSet<usize> = rows.iter().map(|row| row.id).collect();
        rows.extend(lock(&self.inner.not_loaded).iter().filter(|waiting| !loaded.contains(&waiting.saved.id)).map(NotLoaded::row));
        rows.sort_by_key(|r| r.id);
        lock(&self.inner.meter).fill(&mut rows);
        rows
    }

    /// Marks the rows of running downloads that get nothing (`stall`). The log
    /// says when one starts to wait and when data comes again, without its name.
    fn watch_stalls(&self, flows: &[Flow], rows: &mut [TorrentRow]) {
        let mut stall = lock(&self.inner.stall);
        for change in stall.look(flows, Instant::now()) {
            match change {
                Change::Stalled { id, reason } => tracing::info!(torrent_id = id, ?reason, "a download gets no data"),
                Change::Moving { id, after } => tracing::info!(torrent_id = id, after_secs = after.as_secs(), "a stalled download gets data again"),
            }
        }
        let auto = lock(&self.inner.auto);
        for row in rows {
            let makes_way = row.status == TorrentStatus::Paused && auto.makes_way(row.id);
            row.waiting = if makes_way { Some(Waiting::Film) } else { stall.waiting(row.id) };
        }
    }

    /// Finds out whether the internet is there when that decides if a stuck
    /// download still holds up a sleep someone asked for. Not awaited: the
    /// progress goes on meanwhile.
    fn ask_internet(&self) {
        if !self.pilot().wants_sleep() || !lock(&self.inner.stall).must_ask() {
            return;
        }
        let torrents = self.clone();
        tauri::async_runtime::spawn(async move {
            // No answer counts as no internet: the sleep waits.
            let online = blocking(|| Ok(internet::connected())).await.ok().flatten().unwrap_or(false);
            let let_go = lock(&torrents.inner.stall).answer(online);
            if let_go > 0 {
                tracing::info!(count = let_go, "stuck downloads no longer hold up the sleep");
            }
        });
    }

    /// What this module is in the middle of (`core::busy`). A download that has
    /// been stuck for long is not going on (`stall`).
    pub fn busy(&self) -> Vec<BusyItem> {
        let install = self.inner.installs.status().filter(|run| run.phase == InstallPhase::Running).map(|run| BusyItem {
            kind: match run.engine {
                InstallEngine::Arc => BusyKind::Install,
                InstallEngine::Wizard => BusyKind::SetupWizard,
            },
            title: run.name,
        });
        let all = self.running().as_ref().map(handles).unwrap_or_default();
        let downloads = all.iter().filter(|h| {
            let stats = h.stats();
            matches!(stats.state, TorrentStatsState::Live) && !stats.finished && lock(&self.inner.stall).holds_sleep(h.id())
        });
        let placing = lock(&self.inner.placing).as_ref().map(|p| BusyItem { kind: BusyKind::GameMove, title: p.name.clone() });
        // "Kur ve unut": waiting in line or in a step (the engine run is `install`).
        let planned = self.pilot().busy().into_iter().map(|title| BusyItem { kind: BusyKind::Install, title });
        let checking = self.settling_run().map(|run| BusyItem { kind: BusyKind::Install, title: run.name });
        install
            .into_iter()
            .chain(checking)
            .chain(planned)
            .chain(placing)
            .chain(downloads.map(|h| BusyItem { kind: BusyKind::Download, title: name_of(h) }))
            .collect()
    }

    /// The ended run whose game is added and checked before its setup files go.
    fn settling_run(&self) -> Option<InstallProgress> {
        self.inner.installs.status().filter(InstallProgress::is_settling)
    }

    /// Folders that must not go with a game that is deleted
    /// (`core::held_folders`): where downloads and films are put, every finished one,
    /// and what is downloading, seeding, waiting to be loaded, being checked,
    /// moved or installed right now. Blocking.
    pub fn held_folders(&self) -> AppResult<Vec<Held>> {
        let (stored, films, records) = self.inner.db.run_blocking(|c| Ok((repo::settings(c)?.0, repo::media_dir(c)?, repo::list_completed(c)?)))?;
        // Windows may not know its Downloads folder: nothing was put there then.
        let shared = stored.map_or_else(|| self.default_dir(), |dir| Ok(PathBuf::from(dir)));
        if let Err(err) = &shared {
            tracing::warn!(error = %err, "no default download folder to protect");
        }
        let mut at_work: Vec<i64> = lock(&self.inner.verifying).iter().copied().collect();
        let film = lock(&self.inner.placing).as_ref().and_then(|placing| {
            at_work.extend(&placing.ids);
            placing.route.clone()
        });
        let mut held: Vec<Held> = shared.ok().into_iter().map(|folder| Held { folder, hold: Hold::Shared }).collect();
        held.extend(films.map(|films| Held { folder: films.into(), hold: Hold::Shared }));
        held.extend(film.into_iter().flat_map(|route| [route.source, route.dest]).map(|folder| Held { folder, hold: Hold::InUse(Holder::Install) }));
        if let Some(run) = self.inner.installs.status().filter(|run| run.phase == InstallPhase::Running) {
            at_work.push(run.completed_id);
            held.push(Held { folder: PathBuf::from(run.target), hold: Hold::InUse(Holder::Install) });
        }
        if let Some(run) = self.settling_run() {
            held.push(Held { folder: PathBuf::from(run.target), hold: Hold::InUse(Holder::Install) });
        }
        held.extend(records.into_iter().map(|(id, record)| Held {
            folder: PathBuf::from(record.output_folder),
            hold: if at_work.contains(&id) { Hold::InUse(Holder::Install) } else { Hold::Own },
        }));
        let running = self.running().as_ref().map(handles).unwrap_or_default();
        held.extend(running.iter().map(|h| {
            let holder = if h.stats().finished { Holder::Sharing } else { Holder::Download };
            Held { folder: h.output_folder().to_path_buf(), hold: Hold::InUse(holder) }
        }));
        held.extend(lock(&self.inner.not_loaded).iter().map(NotLoaded::held));
        held.extend(self.pilot().working_targets().into_iter().map(|target| Held { folder: PathBuf::from(target), hold: Hold::InUse(Holder::Install) }));
        Ok(held)
    }

    fn handle(&self, id: usize) -> AppResult<(Arc<Session>, Arc<ManagedTorrent>)> {
        let session = self.running().ok_or_else(|| AppError::NotFound("İndirme".into()))?;
        let handle = session.get(TorrentIdOrHash::Id(id)).ok_or_else(|| AppError::NotFound("İndirme".into()))?;
        Ok((session, handle))
    }

    /// For the player (`core::playable`). Starts no session. Blocking.
    pub fn playable(&self, download: &DownloadRef) -> AppResult<Playable> {
        let (id, record) = match download {
            DownloadRef::Engine(id) => {
                let (session, handle) = self.handle(*id)?;
                return playable_of(session, &handle);
            }
            DownloadRef::Hash(hash) => {
                // The record is written before the engine lets go of it: one of the two has it.
                if let Some((session, handle)) = self.in_engine(hash) {
                    return playable_of(session, &handle);
                }
                self.inner.db.run_blocking(|c| repo::completed_of(c, hash))?
            }
            DownloadRef::Finished(id) => (*id, self.inner.db.run_blocking(|c| repo::get_completed(c, *id))?),
        };
        self.ensure_not_moving(id)?;
        let listed = if record.setup_wiped { Vec::new() } else { record.files };
        let listed = listed.into_iter().map(|file| Listed { file, whole: Some(true) }).collect();
        Ok(Playable { info_hash: record.info_hash, name: record.name, shares_folder: false, files: playable::files(Path::new(&record.output_folder), listed)? })
    }

    fn in_engine(&self, info_hash: &str) -> Option<(Arc<Session>, Arc<ManagedTorrent>)> {
        let session = self.running()?;
        let handle = handles(&session).into_iter().find(|handle| handle.info_hash().as_string() == info_hash)?;
        Some((session, handle))
    }

    /// Every film and series of the list (`core::playable`). Starts no session. Blocking.
    fn listing(&self) -> AppResult<Listing> {
        let mut listing = Listing { ready: self.inner.all_known.load(Ordering::SeqCst), ..Listing::default() };
        listing.film_folder = self.inner.db.run_blocking(|c| repo::media_dir(c))?.map(PathBuf::from);
        listing.taken = self.held_folders()?.into_iter().filter(|held| held.hold != Hold::Shared).map(|held| held.folder).collect();
        listing.waiting.extend(lock(&self.inner.not_loaded).iter().map(|waiting| waiting.saved.info_hash.clone()));
        if let Some(session) = self.running() {
            for handle in handles(&session) {
                let hash = handle.info_hash().as_string();
                if handle.metadata.load().is_none() {
                    listing.waiting.push(hash);
                } else if known_content(&mut lock(&self.inner.contents), &handle) == Some(Content::Video) {
                    match playable_of(session.clone(), &handle) {
                        Ok(film) => listing.films.push(film),
                        Err(_) => listing.waiting.push(hash),
                    }
                }
            }
        }
        // Read after the engine: a download that finishes meanwhile is in both, never in neither.
        for (id, record) in self.inner.db.run_blocking(|c| repo::list_completed(c))? {
            let known = listing.films.iter().any(|film| film.info_hash == record.info_hash);
            if known || record.setup_wiped || payload::content_of_files(&record.files) != Some(Content::Video) {
                continue;
            }
            if self.ensure_not_moving(id).is_err() {
                listing.waiting.push(record.info_hash);
                continue;
            }
            let files = record.files.into_iter().map(|file| Listed { file, whole: Some(true) }).collect();
            match playable::files(Path::new(&record.output_folder), files) {
                Ok(files) => listing.films.push(Playable { info_hash: record.info_hash, name: record.name, shares_folder: false, files }),
                // One that cannot be told of stops none of the others.
                Err(_) => listing.waiting.push(record.info_hash),
            }
        }
        Ok(listing)
    }

    /// Says so when a film of the engine came, went, or has one more whole
    /// file than a second ago. Only a hint: what is whole is asked then.
    fn watch_films(&self, session: &Arc<Session>) {
        let mut hasher = DefaultHasher::new();
        for handle in handles(session) {
            if known_content(&mut lock(&self.inner.contents), &handle) != Some(Content::Video) {
                continue;
            }
            let stats = handle.stats();
            let status = status_of(&stats.state, stats.finished);
            let whole = handle.with_metadata(|meta| meta.file_infos.iter().zip(&stats.file_progress).filter(|(file, done)| **done >= file.len).count()).unwrap_or_default();
            let chosen = handle.only_files().map(|files| files.len());
            (handle.info_hash().as_string(), std::mem::discriminant(&status), whole, chosen).hash(&mut hasher);
        }
        let mark = hasher.finish();
        if std::mem::replace(&mut *lock(&self.inner.films_seen), mark) != mark {
            self.inner.films.changed();
        }
    }

    /// Not in the engine, but nobody can say yet that it is gone.
    fn may_come_back(&self, info_hash: &str) -> bool {
        self.running().is_none() || lock(&self.inner.not_loaded).iter().any(|waiting| waiting.saved.info_hash == info_hash)
    }

    /// What the download of a film is doing.
    fn fetch_of(&self, handle: &ManagedTorrent) -> Fetch {
        let stats = handle.stats();
        match stats.state {
            _ if stats.finished => Fetch::Done,
            TorrentStatsState::Initializing { .. } => Fetch::Checking,
            TorrentStatsState::Error => Fetch::Failed,
            TorrentStatsState::Paused => {
                let hold = lock(&self.inner.auto);
                if hold.holds(handle.id()) {
                    Fetch::GameMode
                } else if hold.makes_way(handle.id()) {
                    Fetch::MakesWay
                } else {
                    Fetch::Paused
                }
            }
            TorrentStatsState::Live => match stats.live.map_or(0, |live| live.snapshot.peer_stats.live) {
                0 if self.is_offline() => Fetch::Offline,
                0 => Fetch::Nobody,
                peers => Fetch::Arriving { peers },
            },
        }
    }

    /// The last answer; asked again in the background once that is old.
    fn is_offline(&self) -> bool {
        let mut offline = lock(&self.inner.offline);
        if offline.0.is_none_or(|asked| asked.elapsed() >= ONLINE_FOR) {
            offline.0 = Some(Instant::now());
            let torrents = self.clone();
            tauri::async_runtime::spawn_blocking(move || {
                let away = internet::connected() == Some(false);
                lock(&torrents.inner.offline).1 = away;
            });
        }
        offline.1
    }

    /// Fetches the place a film is watched at first, for as long as one is.
    pub fn spawn_ahead(&self) {
        let torrents = self.clone();
        tauri::async_runtime::spawn(async move {
            let mut wishes = torrents.inner.ahead.subscribe();
            let mut pointer = Pointer::default();
            let mut film: Option<String> = None;
            // What it has fetched, and when that last grew.
            let (mut fetched, mut came): (u64, Option<Instant>) = (0, None);
            loop {
                let wish = wishes.borrow_and_update().clone();
                let found = wish.as_ref().and_then(|wish| torrents.in_engine(&wish.file.info_hash));
                let handle = found.as_ref().map(|(_, handle)| handle);
                pointer.point(wish.as_ref().zip(handle).map(|(wish, handle)| (handle, wish.file.listed.as_str(), wish.at))).await;
                if let Some(session) = torrents.running() {
                    let now = wish.as_ref().map(|wish| wish.file.info_hash.clone());
                    if now != film {
                        (film, fetched, came) = (now, 0, None);
                        let _one = torrents.inner.holding.lock().await;
                        let made_way = lock(&torrents.inner.auto).film_is(handle.map(|handle| handle.id()));
                        if let Some(handle) = handle.filter(|_| made_way) {
                            let _ = start(&session, handle).await;
                            torrents.save_hold().await;
                        }
                    }
                    let alone = wish.as_ref().is_some_and(|wish| wish.alone);
                    let got = handle.and_then(|handle| handle.stats().live).map_or(0, |live| live.snapshot.fetched_bytes);
                    if got != fetched {
                        (fetched, came) = (got, (got > 0).then(Instant::now));
                    }
                    // It is not worth it for one that gets nothing itself, connected or not. But each
                    // pause costs the others their connections and half-finished pieces, so they wait
                    // a while for it.
                    let comes = came.is_some_and(|came| came.elapsed() < LULL);
                    match handle.filter(|_| alone && comes).map(|handle| (handle, torrents.fetch_of(handle))) {
                        Some((handle, Fetch::Arriving { .. })) => torrents.make_way(&session, Some(handle)).await,
                        Some((_, Fetch::Nobody | Fetch::Offline)) => {}
                        _ => torrents.make_way(&session, None).await,
                    }
                }
                drop(found);
                let next = wishes.changed();
                let closed = if wish.is_none() { next.await.is_err() } else { tokio::time::timeout(AHEAD_TICK, next).await.is_ok_and(|next| next.is_err()) };
                if closed {
                    return;
                }
            }
        });
    }

    /// The other running downloads stop for `film`; without one those go on
    /// that stopped for it (`AutoHold`).
    async fn make_way(&self, session: &Arc<Session>, film: Option<&Arc<ManagedTorrent>>) {
        let _one = self.inner.holding.lock().await;
        let all = handles(session);
        let ids = {
            let mut hold = lock(&self.inner.auto);
            match film {
                Some(film) => {
                    let running = all.iter().filter(|handle| {
                        let stats = handle.stats();
                        // One that is being checked takes nothing from the film, and would begin again.
                        !stats.finished && matches!(stats.state, TorrentStatsState::Live) && !handle.is_paused()
                    });
                    let running: Vec<(usize, bool)> = running.map(|handle| (handle.id(), false)).collect();
                    hold.make_way(&running, film.id())
                }
                None => {
                    let states: Vec<(usize, bool)> = all.iter().map(|handle| (handle.id(), handle.is_paused())).collect();
                    hold.end_way(&states)
                }
            }
        };
        if ids.is_empty() {
            return;
        }
        // Written down before the first is paused, crossed out after the last goes on: a crash leaves
        // none of them paused for good.
        if film.is_some() {
            self.save_hold().await;
        }
        for handle in all.iter().filter(|handle| ids.contains(&handle.id())) {
            let done = if film.is_some() { session.pause(handle).await } else { session.unpause(handle).await };
            if let Err(err) = done {
                tracing::debug!(error = %err, "a download did not make way for a film, or did not go on after it");
            }
        }
        if film.is_none() {
            self.save_hold().await;
        }
        tracing::info!(count = ids.len(), pausing = film.is_some(), "downloads made way for a film, or go on after it");
        self.publish_progress(session);
    }

    pub async fn pause(&self, id: usize) -> AppResult<()> {
        self.let_go(Some(id)).await;
        let (session, handle) = self.handle(id)?;
        session.pause(&handle).await.map_err(fixed_error("İndirme duraklatılamadı"))?;
        self.publish_progress(&session);
        Ok(())
    }

    /// Lets a paused download run on, or tries one again that stopped with an
    /// error (see [`start`]).
    pub async fn resume(&self, id: usize) -> AppResult<()> {
        self.let_go(Some(id)).await;
        if self.not_loaded(id).is_some() {
            return self.load_again(id).await;
        }
        let (session, handle) = self.handle(id)?;
        start(&session, &handle).await?;
        self.publish_progress(&session);
        Ok(())
    }

    /// The saved download `id` that is not in the engine.
    fn not_loaded(&self, id: usize) -> Option<Saved> {
        lock(&self.inner.not_loaded).iter().find(|waiting| waiting.saved.id == id).map(|waiting| waiting.saved.clone())
    }

    /// Gives a saved download to the engine that did not take it at its start
    /// (the drive is connected again), and lets it run.
    async fn load_again(&self, id: usize) -> AppResult<()> {
        // A session that starts for this has just tried every saved download.
        let session = self.session().await?;
        let result = match (self.not_loaded(id), session.get(TorrentIdOrHash::Id(id))) {
            (_, Some(handle)) => start(&session, &handle).await,
            (Some(saved), None) => load(&session, &self.inner.session_dir, &saved).await,
            (None, None) => Err(AppError::NotFound("İndirme".into())),
        };
        if result.is_ok() {
            lock(&self.inner.not_loaded).retain(|waiting| waiting.saved.id != id);
        } else if let Some(saved) = self.not_loaded(id) {
            let why = blocking(move || Ok(saved.failure())).await?;
            lock(&self.inner.not_loaded).iter_mut().filter(|waiting| waiting.saved.id == id).for_each(|waiting| waiting.why = why);
        }
        self.publish_progress(&session);
        result
    }

    /// Removes a download that is not in the engine from the list. Its files
    /// stay: which ones are its own only the engine can tell.
    async fn forget_saved(&self, saved: Saved, delete_files: bool) -> AppResult<()> {
        if delete_files {
            return Err(AppError::Conflict("Yüklenemeyen bir indirmenin dosyaları silinemez; yalnızca listeden çıkarılabilir".into()));
        }
        let (dir, gone) = (self.inner.session_dir.clone(), saved.clone());
        blocking(move || saved::forget(&dir, &gone)).await?;
        lock(&self.inner.not_loaded).retain(|waiting| waiting.saved.id != saved.id);
        self.inner.films.changed();
        self.drop_plan(saved.info_hash).await;
        self.gone(saved.id).await;
        self.publish_rows(self.list());
        Ok(())
    }

    /// The install plan of a removed download goes with it.
    async fn drop_plan(&self, info_hash: String) {
        if self.pilot().has_plan(&info_hash)
            && let Err(err) = self.forget_plan(info_hash).await
        {
            tracing::warn!(error = %err, "could not forget the install plan of a removed download");
        }
    }

    /// Every download of the list and its folder: finished, in the engine or
    /// not loaded.
    async fn listed_folders(&self) -> AppResult<Vec<ListedFolder>> {
        let records = self.inner.db.run(|c| repo::list_completed(c)).await?;
        let mut listed: Vec<ListedFolder> = records
            .into_iter()
            .map(|(id, record)| ListedFolder { entry: Entry::Record(id), info_hash: record.info_hash, folder: record.output_folder.into(), wiped: record.setup_wiped })
            .collect();
        listed.extend(self.running().as_ref().map(handles).unwrap_or_default().iter().map(|h| ListedFolder {
            entry: Entry::Torrent(h.id()),
            info_hash: h.info_hash().as_string(),
            folder: h.output_folder().to_path_buf(),
            wiped: false,
        }));
        listed.extend(lock(&self.inner.not_loaded).iter().map(|waiting| ListedFolder {
            entry: Entry::Torrent(waiting.saved.id),
            info_hash: waiting.saved.info_hash.clone(),
            folder: waiting.saved.folder.clone(),
            wiped: false,
        }));
        Ok(listed)
    }

    /// Removes a download; with `delete_files` its files go too, and the
    /// folders they came in once those are empty. Refused while the library
    /// plays a game from them, another download uses the folder or another
    /// module one of the files (`played`). A finished one whose files could not all be deleted stays in the list
    /// as such: it can be tried again there.
    pub async fn remove(&self, id: usize, delete_files: bool) -> AppResult<()> {
        if let Some(saved) = self.not_loaded(id) {
            return self.forget_saved(saved, delete_files).await;
        }
        let (session, handle) = self.handle(id)?;
        let folder = handle.output_folder().to_path_buf();
        let info_hash = handle.info_hash().as_string();
        let mut files = None;
        let mut finished = None;
        if delete_files {
            // The engine made a file for each of them, also for what the user left out.
            let all = [torrent_files(&handle, true)?, torrent_files(&handle, false)?].concat();
            let games = self.library_games().await?;
            let others = folders_beside(self.listed_folders().await?, Entry::Torrent(id), &info_hash);
            let (own, checked, holders) = (folder.clone(), all.clone(), self.inner.holders.clone());
            blocking(move || ensure_deletable(&own, &checked, &games, &others, &holders)).await?;
            finished = handle.stats().finished.then(|| completed_record(&handle, unix_now())).transpose()?;
            files = Some(all);
        } else if !handle.stats().finished {
            // Nothing is deleted, but the rest of a film that is watched would never come.
            let all = torrent_files(&handle, true)?;
            let (own, holders) = (folder.clone(), self.inner.holders.clone());
            blocking(move || played::ensure_not_watched(&own, &all, &holders.current()?)).await?;
        }
        let rest = if delete_files { None } else { left_behind(session.clone(), &handle) };
        drop(handle);
        let deleted = take_out(&session, id, folder, files).await?;
        if let Some(rest) = rest {
            let films = self.inner.films.clone();
            blocking(move || {
                films.left_behind(&rest);
                Ok(())
            })
            .await?;
        }
        self.inner.films.changed();
        lock(&self.inner.settled).remove(&id);
        lock(&self.inner.contents).remove(&id);
        self.drop_plan(info_hash).await;
        self.gone(id).await;
        self.publish_progress(&session);
        let Err(err) = deleted else { return Ok(()) };
        tracing::warn!(error = %err, "could not delete all files of a removed download");
        let (message, code) = match finished {
            Some(record) => {
                self.inner.db.run(move |c| repo::insert_completed(c, &record)).await?;
                self.publish_completed().await;
                ("Bazı dosyalar silinemedi; indirme tamamlananlarda duruyor", "torrent.filesKept")
            }
            None => ("İndirme listeden çıktı ama bazı dosyaları silinemedi; kalanlar klasöründe duruyor", "torrent.filesLeft"),
        };
        Err(AppError::InvalidCoded { message: message.into(), code: ErrorCode::new(code) })
    }

    /// Shows the download's folder in Explorer. The path comes from the
    /// session, never from the webview.
    pub async fn open_folder(&self, id: usize) -> AppResult<()> {
        let folder = match self.not_loaded(id) {
            Some(saved) => saved.folder,
            None => self.handle(id)?.1.output_folder().to_path_buf(),
        };
        blocking(move || {
            tauri_plugin_opener::open_path(folder, None::<&str>)
                .map_err(|_| AppError::Remote("İndirme klasörü açılamadı".into()))
        })
        .await
    }

    /// Pauses every download (the user's choice: automation lets go of them).
    /// All are tried; the error says how many still run.
    pub async fn pause_all(&self) -> AppResult<()> {
        self.let_go(None).await;
        let Some(session) = self.running() else { return Ok(()) };
        let runs = |handle: &ManagedTorrent| pauses_with_all(&handle.stats().state, handle.is_paused());
        let mut failed = 0;
        for handle in handles(&session) {
            if runs(&handle)
                && let Err(err) = session.pause(&handle).await
            {
                tracing::debug!(error = %err, "could not pause a download");
                // It may have stopped by itself in the meantime.
                failed += usize::from(runs(&handle));
            }
        }
        self.publish_progress(&session);
        all_done(failed, "torrent.notPaused", "indirme duraklatılamadı")
    }

    /// Resumes every paused download that is not complete and tries the
    /// failed ones again, also those that are not in the engine (the user's
    /// choice: automation lets go of them). All are tried; the error says how
    /// many did not start.
    pub async fn resume_all(&self) -> AppResult<()> {
        self.let_go(None).await;
        let any_waiting = !lock(&self.inner.not_loaded).is_empty();
        // No session to give them to: it would not start for the next one either.
        if any_waiting {
            self.session().await?;
        }
        // Read only now: a session that has just started took what it could by itself.
        let waiting: Vec<usize> = lock(&self.inner.not_loaded).iter().map(|waiting| waiting.saved.id).collect();
        // By id: one that could not be loaded may be tried once more below.
        let mut failed = HashSet::new();
        for id in waiting {
            if let Err(err) = self.load_again(id).await {
                tracing::debug!(error = %err, "could not load a saved download");
                failed.insert(id);
            }
        }
        if let Some(session) = self.running() {
            for handle in handles(&session) {
                let stats = handle.stats();
                if !resumes_with_all(&stats.state, handle.is_paused(), stats.finished) {
                    continue;
                }
                match start(&session, &handle).await {
                    Ok(()) => {
                        failed.remove(&handle.id());
                    }
                    Err(err) => {
                        tracing::debug!(error = %err, "could not resume a download");
                        failed.insert(handle.id());
                    }
                }
            }
            self.publish_progress(&session);
        }
        all_done(failed.len(), "torrent.notResumed", "indirme sürdürülemedi")
    }

    // ── Progress ─────────────────────────────────────────────────────────

    /// Right after a change the user made.
    fn publish_progress(&self, session: &Arc<Session>) {
        self.publish_rows(self.rows(Some(session)));
    }

    fn publish_rows(&self, rows: Vec<TorrentRow>) {
        self.inner.taskbar.downloads(&rows);
        let progress = lock(&self.inner.meter).report(rows);
        let torrents = self.clone();
        tauri::async_runtime::spawn(async move {
            let shown = torrents.inner.viewers.ask(&torrents.inner.app).await;
            torrents.send(progress, &shown);
        });
    }

    /// Sends the downloads to the windows in `shown` that do not have exactly
    /// this already.
    fn send(&self, progress: TorrentProgress, shown: &[String]) {
        // Held while sending, so two of them never overtake each other.
        let mut guard = lock(&self.inner.sent);
        let sent = &mut *guard;
        if sent.progress.as_ref() != Some(&progress) {
            sent.progress = Some(progress);
            sent.to.clear();
        }
        let Some(progress) = &sent.progress else { return };
        for label in shown {
            if sent.to.contains(label) {
                continue;
            }
            match self.inner.app.emit_to(label.as_str(), PROGRESS_EVENT, progress) {
                Ok(()) => {
                    sent.to.insert(label.clone());
                }
                Err(err) => tracing::warn!(error = %err, "could not emit torrent-progress"),
            }
        }
    }

    /// Whether a window lacks `progress`: it changed, or a window has not had
    /// it (it was hidden then). Asks nothing of the windows.
    fn lacking(&self, progress: &TorrentProgress) -> bool {
        let sent = lock(&self.inner.sent);
        sent.progress.as_ref() != Some(progress) || self.inner.app.webview_windows().keys().any(|label| !sent.to.contains(label))
    }

    /// Looks at `session` every [`TICK`] until it stops (the app closes, or
    /// it is found idle here and stopped).
    fn spawn_progress_loop(&self, session: &Arc<Session>) {
        let torrents = self.clone();
        let weak = Arc::downgrade(session);
        tauri::async_runtime::spawn(async move {
            loop {
                tokio::time::sleep(TICK).await;
                let Some(session) = weak.upgrade() else { break };
                let session = &session;
                if session.cancellation_token().is_cancelled() {
                    break;
                }
                let archived = torrents.settle_finished(session).await;
                let rows = torrents.rows(Some(session));
                torrents.watch_films(session);
                torrents.ask_internet();
                // A preview being read needs the session as much as a download.
                let holds = !handles(session).is_empty() || !lock(&torrents.inner.resolving).is_empty();
                torrents.inner.taskbar.downloads(&rows);
                {
                    // Seen downloading → announced when it leaves the engine. One
                    // that finished while seeding was announced by the list itself.
                    let mut seen = lock(&torrents.inner.downloading_seen);
                    for row in &rows {
                        match row.status {
                            TorrentStatus::Downloading => {
                                seen.insert(row.id);
                            }
                            TorrentStatus::Seeding | TorrentStatus::Completed => {
                                seen.remove(&row.id);
                            }
                            _ => {}
                        }
                    }
                }
                let mut phases: Vec<(usize, Phase)> = rows.iter().map(|r| (r.id, phase_of(r.status))).collect();
                // Archived this tick: gone from the list, but they did finish.
                phases.extend(archived.iter().map(|id| (*id, Phase::Done)));
                let all_done = lock(&torrents.inner.completion).observe(&phases);
                if let Some(completed) = all_done {
                    torrents.inner.bus.publish(DomainEvent::AllDownloadsCompleted { completed });
                }
                let progress = {
                    let mut meter = lock(&torrents.inner.meter);
                    meter.second(&rows);
                    meter.report(rows)
                };
                // Nothing new (all paused, stalled, no downloads) and every
                // window has it: no event. Nobody looking (a game is played,
                // the app is in the tray): none either; a window shown again
                // gets it with the next tick.
                if torrents.lacking(&progress) {
                    let shown = torrents.inner.viewers.ask(&torrents.inner.app).await;
                    torrents.send(progress, &shown);
                }
                torrents.keep_list().await;
                let idle = lock(&torrents.inner.session).idle_check(session, holds, Instant::now());
                if let Some(idle) = idle {
                    torrents.stop_idle(idle).await;
                    break;
                }
            }
        });
    }

    /// Without "keep seeding", a finished download leaves the engine at once
    /// and is kept in `completed_torrents`, so its files are free (also the
    /// ones finished in an earlier run). While seeding is on nothing happens:
    /// turning it off later archives what is seeding. Returns the engine ids
    /// archived.
    async fn settle_finished(&self, session: &Arc<Session>) -> Vec<usize> {
        // Seeding: only a download marked "Bitince kur" leaves (to be installed).
        let seeding = self.inner.seed_on_complete.load(Ordering::Relaxed);
        if seeding && self.pilot().plan_hashes().is_empty() {
            return Vec::new();
        }
        let mut archived = Vec::new();
        let (mut just_finished, mut plans_dropped) = (Vec::new(), Vec::new());
        for handle in handles(session) {
            let stats = handle.stats();
            let settled = lock(&self.inner.settled).contains(&handle.id());
            if !stats.finished || settled || !matches!(stats.state, TorrentStatsState::Live | TorrentStatsState::Paused) {
                continue;
            }
            if seeding && !self.pilot().has_plan(&handle.info_hash().as_string()) {
                continue;
            }
            match self.archive(session, &handle).await {
                Ok((id, after)) => {
                    archived.push(handle.id());
                    let name = name_of(&handle);
                    if lock(&self.inner.downloading_seen).remove(&handle.id()) {
                        just_finished.push(JustFinished { id, name, after });
                    } else if let AfterDownload::Dropped(why) = after {
                        plans_dropped.push(PlanDropped { name, why });
                    }
                }
                Err(err) => {
                    // Not retried every second; seeding it stays possible.
                    tracing::warn!(error = %err, "could not take a finished download out of the engine");
                    lock(&self.inner.settled).insert(handle.id());
                }
            }
        }
        if !archived.is_empty() {
            self.publish_told(just_finished, plans_dropped).await;
            // Only now: a finish is told before what its install becomes.
            self.inner.autopilot_wake.notify_one();
        }
        archived
    }

    // ── Finished downloads (out of the engine) ───────────────────────────

    /// Records a finished download and removes it from the engine without
    /// touching its files: every file handle librqbit held is closed. Returns
    /// its record and what its plan became (the caller tells, then wakes the line).
    async fn archive(&self, session: &Arc<Session>, handle: &Arc<ManagedTorrent>) -> AppResult<(i64, AfterDownload)> {
        if handle.metadata.load().is_none() {
            return Err(AppError::Remote("İndirmenin bilgileri henüz okunmadı".into()));
        }
        let record = completed_record(handle, unix_now())?;
        let finished = record.clone();
        let id = self.inner.db.run(move |c| repo::insert_completed(c, &record)).await?;
        self.inner.installs.downloaded_again(id);
        self.pilot().downloaded_again(id);
        let torrent_id = handle.id();
        lock(&self.inner.meter).complete(torrent_id);
        if let Err(err) = leave_engine(session, handle).await {
            if let Err(drop_err) = self.inner.db.run(move |c| repo::delete_completed(c, id)).await {
                tracing::warn!(error = %drop_err, "could not drop the record of a download still in the engine");
            }
            return Err(err);
        }
        lock(&self.inner.settled).remove(&torrent_id);
        // The engine gives the number to another torrent later.
        lock(&self.inner.contents).remove(&torrent_id);
        self.gone(torrent_id).await;
        tracing::info!(torrent_id, completed_id = id, "finished download left the engine; its files are free");
        Ok((id, self.plan_finished(id, finished).await))
    }

    /// "Dosya kilidini bırak": a finished (seeding or stopped) download leaves
    /// the engine now.
    pub async fn release(&self, id: usize) -> AppResult<CompletedDownload> {
        let (session, handle) = self.handle(id)?;
        if !handle.stats().finished {
            return Err(AppError::Conflict("Yalnızca tamamlanmış indirmelerin dosya kilidi bırakılabilir".into()));
        }
        let (completed_id, after) = self.archive(&session, &handle).await?;
        let name = name_of(&handle);
        drop(handle);
        self.publish_progress(&session);
        let dropped = if let AfterDownload::Dropped(why) = after { vec![PlanDropped { name, why }] } else { Vec::new() };
        self.publish_told(Vec::new(), dropped).await;
        self.inner.autopilot_wake.notify_one();
        self.completed(false)
            .await?
            .into_iter()
            .find(|c| c.id == completed_id)
            .ok_or_else(|| AppError::NotFound("Tamamlanan indirme".into()))
    }

    /// Every finished download out of the engine, newest first, with the
    /// installer found in its folder. A folder is read again when its record
    /// or its own entries changed, and for every record with `look_again`
    /// (the user came back to the list: something deeper may have changed).
    pub async fn completed(&self, look_again: bool) -> AppResult<Vec<CompletedDownload>> {
        let (records, games) = self.inner.db.run(|c| Ok((repo::list_completed(c)?, repo::library_games(c)?))).await?;
        let mut views = self.pilot().views();
        let torrents = self.clone();
        blocking(move || {
            let ids: HashSet<i64> = records.iter().map(|(id, _)| *id).collect();
            // Resolving every game's path takes a while: only once there are files to ask about.
            let games = LazyCell::new(|| LibraryGames::of(&games));
            let items = records
                .into_iter()
                .map(|(id, record)| {
                    let (present, found) = torrents.survey(id, &record, look_again);
                    let holds_game = present && games.live_in(Path::new(&record.output_folder), &record.files, found.kind);
                    CompletedDownload { auto_install: views.remove(&id), holds_game, ..describe(id, &record, present, &found) }
                })
                .collect();
            // A record that is gone takes its survey along.
            lock(&torrents.inner.surveys).retain(|id, _| ids.contains(id));
            Ok(items)
        })
        .await
    }

    /// Whether record `id`'s folder is there, and what it holds: the last
    /// survey while it still holds, else the folder is read. Blocking.
    fn survey(&self, id: i64, record: &CompletedRecord, look_again: bool) -> (bool, payload::Payload) {
        let folder = Path::new(&record.output_folder);
        let meta = std::fs::metadata(folder).ok();
        let present = meta.as_ref().is_some_and(std::fs::Metadata::is_dir);
        let key = SurveyKey {
            folder: record.output_folder.clone(),
            files: record.files.len(),
            bytes: record.total_bytes,
            installed_at: record.installed.as_ref().map(|game| game.at),
            wiped: record.setup_wiped,
            modified: meta.and_then(|m| m.modified().ok()),
        };
        if !look_again && let Some(known) = lock(&self.inner.surveys).get(&id).filter(|known| known.key == key) {
            return (present, known.payload.clone());
        }
        let payload = payload::detect(folder, &record.files);
        lock(&self.inner.surveys).insert(id, Survey { key, payload: payload.clone() });
        (present, payload)
    }

    async fn publish_completed(&self) {
        self.publish_told(Vec::new(), Vec::new()).await;
    }

    /// The list, with the downloads that just finished and the plans that were
    /// let go: told once, by the window or by Windows.
    async fn publish_told(&self, just_finished: Vec<JustFinished>, plans_dropped: Vec<PlanDropped>) {
        self.inner.films.changed();
        match self.completed(false).await {
            Ok(items) => {
                let news = {
                    let cards: Vec<Card<'_>> = items.iter().map(card_of).collect();
                    lock(&self.inner.announcer).seen(&cards, &just_finished, &plans_dropped)
                };
                self.announce(news);
                if let Err(err) = self.inner.app.emit(COMPLETED_EVENT, CompletedUpdate { items, just_finished, plans_dropped }) {
                    tracing::warn!(error = %err, "could not emit torrent-completed");
                }
            }
            Err(err) => tracing::warn!(error = %err, "could not list finished downloads"),
        }
    }

    /// Tells the user away from the window (Windows notification), once;
    /// while a game is open it waits for the game to end.
    fn announce(&self, news: Vec<News>) {
        if news.is_empty() {
            return;
        }
        let torrents = self.clone();
        // Asking about the window waits for the main thread.
        tauri::async_runtime::spawn_blocking(move || {
            if shell::main_in_view(&torrents.inner.app) {
                return;
            }
            if games_open(&torrents.inner.busy) {
                lock(&torrents.inner.announcer).hold(news);
                return;
            }
            torrents.toast(&news);
        });
    }

    /// What waited for a game, now that none is open: said if the window is
    /// still away, else the window has said it already.
    fn announce_held(&self) {
        let held = lock(&self.inner.announcer).take_held();
        if held.is_empty() {
            return;
        }
        let torrents = self.clone();
        tauri::async_runtime::spawn_blocking(move || {
            if !shell::main_in_view(&torrents.inner.app) {
                torrents.toast(&held);
            }
        });
    }

    fn toast(&self, news: &[News]) {
        // A repaired list is told at launch, maybe before the settings are there.
        let store = self.inner.app.try_state::<AppearanceStore>();
        let locale = store.map_or_else(system_locale, |store| store.get().locale(system_locale()));
        if let Some((title, text)) = announce::toast_text(locale, news) {
            toast::show(&self.inner.app, title, text, shell::open_downloads);
        }
    }

    fn ensure_not_moving(&self, id: i64) -> AppResult<()> {
        let moving = lock(&self.inner.placing).as_ref().is_some_and(|p| p.ids.contains(&id));
        if moving { Err(MoveError::InProgress.into()) } else { Ok(()) }
    }

    /// Refuses while this record is being verified, moved or installed from.
    fn ensure_idle(&self, id: i64) -> AppResult<()> {
        self.ensure_not_moving(id)?;
        if self.inner.installs.is_running_for(id) || lock(&self.inner.verifying).contains(&id) || self.pilot().is_running(id) {
            return Err(AppError::Conflict("Doğrulama ya da kurulum sürerken bu indirmeye dokunulamaz".into()));
        }
        Ok(())
    }

    /// Forgets a finished download; with `delete_files` the files it
    /// downloaded go too (nothing else in its folder), unless they are a game
    /// of the library or another download uses the folder (`played`). It is
    /// forgotten only once its files are known to be gone. Returns bytes freed.
    pub async fn remove_completed(&self, id: i64, delete_files: bool) -> AppResult<u64> {
        self.ensure_idle(id)?;
        let record = self.inner.db.run(move |c| repo::get_completed(c, id)).await?;
        let freed = if delete_files {
            if in_place(&record) {
                return Err(AppError::Conflict("Bu klasör oyunun kendisi; dosyaları buradan silinmez".into()));
            }
            let games = self.library_games().await?;
            let others = folders_beside(self.listed_folders().await?, Entry::Record(id), &record.info_hash);
            let holders = self.inner.holders.clone();
            blocking(move || delete_download(&record, &games, &others, &holders)).await?
        } else {
            0
        };
        self.inner.db.run(move |c| repo::delete_completed(c, id)).await?;
        self.inner.installs.forget(id);
        self.drop_auto(id).await?;
        self.publish_completed().await;
        Ok(freed)
    }

    /// "Sil" at the end of an install: the downloaded files of record `id` go
    /// under the rules of [`Self::remove_completed`], the installed game stays.
    /// The record goes with them once the library has the game; until then it
    /// stays: it is the only trace of where the game is.
    pub async fn delete_setup(&self, id: i64) -> AppResult<DeletedSetup> {
        self.ensure_idle(id)?;
        let record = self.inner.db.run(move |c| repo::get_completed(c, id)).await?;
        let games = self.library_games().await?;
        let others = folders_beside(self.listed_folders().await?, Entry::Record(id), &record.info_hash);
        let run = self.inner.installs.status().filter(|run| run.completed_id == id);
        let answered = run.and_then(|run| run.game_id).is_some_and(|game| still_there(&game, &games));
        let holders = self.inner.holders.clone();
        // `None` = it goes the way every finished download does.
        let freed = blocking(move || {
            let kept = !answered && !in_place(&record) && awaits_library(&record, &games);
            kept.then(|| delete_download(&record, &games, &others, &holders)).transpose()
        })
        .await?;
        let Some(freed) = freed else { return Ok(DeletedSetup { freed: self.remove_completed(id, true).await?, kept: false }) };
        self.inner.db.run(move |c| repo::set_setup_wiped(c, id, unix_now())).await?;
        tracing::info!(completed_id = id, freed, "the setup files went; the download stays until its game is in the library");
        self.publish_completed().await;
        // The library may have answered while they were deleted.
        let left = self.forget_settled().await;
        Ok(DeletedSetup { freed, kept: !left.contains(&id) })
    }

    /// Forgets the finished downloads that are over: their files were deleted
    /// after the install, and the library has the game now ([`settled`]).
    /// Returns the ones that went.
    async fn forget_settled(&self) -> Vec<i64> {
        let read = self.inner.db.run(|c| Ok((repo::list_completed(c)?, repo::library_games(c)?))).await;
        let over = match read {
            Ok((records, games)) => blocking(move || Ok(records.into_iter().filter(|(_, record)| settled(record, &games)).map(|(id, _)| id).collect::<Vec<_>>())).await,
            Err(err) => Err(err),
        };
        let over = over.unwrap_or_else(|err| {
            tracing::warn!(error = %err, "could not look for finished downloads that are over");
            Vec::new()
        });
        let _turn = self.inner.ending.lock().await;
        let mut gone = Vec::new();
        for id in over {
            if self.ensure_idle(id).is_err() {
                continue;
            }
            let done = self.inner.db.run(move |c| repo::delete_completed(c, id)).await;
            // After the record: a run that is answered in between looks for it (`tell_library`).
            if done.is_ok() {
                self.inner.installs.forget(id);
            }
            match done.and(self.drop_auto(id).await.map(|_| ())) {
                Ok(()) => gone.push(id),
                Err(err) => tracing::warn!(completed_id = id, error = %err, "could not forget a finished download that is over"),
            }
        }
        if !gone.is_empty() {
            tracing::info!(count = gone.len(), "finished downloads left the list: their games are in the library, their files are gone");
            self.publish_completed().await;
        }
        gone
    }

    /// The library removed the game installed into `folder`. A download whose
    /// files are gone too (deleted after the install, or the game was the
    /// download itself) is forgotten: nothing of it is left, and removing it
    /// by hand freed nothing. That goes too for a ready game a scan had found
    /// where it was downloaded. One whose files are still there stays, ready
    /// to install again, without its install mark and its finished chain.
    async fn game_folder_removed(&self, folder: String) {
        let records = match self.inner.db.run(|c| repo::list_completed(c)).await {
            Ok(records) => records,
            Err(err) => return tracing::warn!(error = %err, "could not read finished downloads after a game was removed"),
        };
        let mut changed = false;
        for (id, record) in records {
            if self.ensure_idle(id).is_err() {
                continue;
            }
            let game = folder.clone();
            let effect = blocking(move || Ok(after_removal(&record, &game))).await;
            let Ok(Some(effect)) = effect else { continue };
            let done = match effect {
                GameGone::Forget => {
                    let done = self.inner.db.run(move |c| repo::delete_completed(c, id)).await;
                    if done.is_ok() {
                        self.inner.installs.forget(id);
                    }
                    done
                }
                GameGone::Unmark => self.inner.db.run(move |c| repo::clear_installed(c, id)).await,
            };
            match done.and(self.drop_auto(id).await.map(|_| ())) {
                Ok(()) => {
                    tracing::info!(completed_id = id, ?effect, "the game installed from a finished download was removed");
                    changed = true;
                }
                Err(err) => tracing::warn!(completed_id = id, error = %err, "could not update a finished download after its game was removed"),
            }
        }
        if changed {
            self.publish_completed().await;
        }
    }

    /// The library moved a game: the finished downloads and installs that lay
    /// in its folder are in the new place.
    async fn game_folder_moved(&self, from: String, to: String) {
        // A film in it may be in no download any more.
        let (films, paths) = (self.inner.films.clone(), (PathBuf::from(&from), PathBuf::from(&to)));
        let told = blocking(move || {
            films.moved(&paths.0, &paths.1);
            films.changed();
            Ok(())
        });
        if let Err(err) = told.await {
            tracing::warn!(error = %err, "the library of films was not told of a moved game");
        }
        match self.inner.db.run(move |c| repo::relocate(c, Path::new(&from), Path::new(&to))).await {
            Ok(true) => {
                tracing::info!("a finished download followed its moved game");
                self.publish_completed().await;
            }
            Ok(false) => {}
            Err(err) => tracing::warn!(error = %err, "could not update a finished download after its game was moved"),
        }
    }

    /// Shows a finished download's folder; the path comes from the record.
    pub async fn open_completed_folder(&self, id: i64) -> AppResult<()> {
        let record = self.inner.db.run(move |c| repo::get_completed(c, id)).await?;
        blocking(move || {
            let folder = PathBuf::from(&record.output_folder);
            if !folder.is_dir() {
                return Err(AppError::NotFound("İndirme klasörü".into()));
            }
            tauri_plugin_opener::open_path(folder, None::<&str>).map_err(|_| AppError::Remote("İndirme klasörü açılamadı".into()))
        })
        .await
    }

    // ── Repack installer assistant ───────────────────────────────────────

    /// Checks an install folder the user typed or picked; reports the room
    /// on its drive.
    pub async fn install_target(&self, raw: String) -> AppResult<InstallTarget> {
        let forbidden = self.inner.forbidden.clone();
        blocking(move || {
            let path = installer::check_new_target(&raw, &forbidden)?;
            Ok(InstallTarget {
                exists: path.is_dir(),
                free_bytes: space::free_space(&path),
                path: path.to_string_lossy().into_owned(),
            })
        })
        .await
    }

    /// Verifies the repack's files against its MD5 manifests; progress as
    /// [`VERIFY_EVENT`]. Reads only: nothing is run or changed.
    pub async fn verify_setup(&self, id: i64) -> AppResult<VerifyReport> {
        if !lock(&self.inner.verifying).insert(id) {
            return Err(AppError::Conflict("Bu indirme zaten doğrulanıyor".into()));
        }
        let result = self.run_verify(id).await;
        lock(&self.inner.verifying).remove(&id);
        // Read again with the next list.
        lock(&self.inner.surveys).remove(&id);
        result
    }

    async fn run_verify(&self, id: i64) -> AppResult<VerifyReport> {
        if self.inner.installs.is_running_for(id) || self.pilot().is_running(id) {
            return Err(AppError::Conflict("Kurulum sürerken doğrulanamaz".into()));
        }
        self.ensure_not_moving(id)?;
        let record = self.inner.db.run(move |c| repo::get_completed(c, id)).await?;
        let progress = verify_emitter(self.inner.app.clone(), id);
        blocking(move || {
            let folder = PathBuf::from(&record.output_folder);
            let setup = payload::detect(&folder, &record.files).setup(&folder, None)?;
            installer::verify(&folder, &setup.manifests, &record.files, progress)
        })
        .await
    }

    /// Verifies the game the last install put on disk against the MD5 list
    /// the repack left next to it (`_Redist\*.md5`); progress as
    /// [`VERIFY_EVENT`]. The folder comes from the install run, never from
    /// the webview. Reads only.
    pub async fn verify_installed(&self, id: i64) -> AppResult<VerifyReport> {
        let target = self.inner.installs.finished_target(id).ok_or_else(|| AppError::NotFound("Kurulu oyun".into()))?;
        if !lock(&self.inner.verifying).insert(id) {
            return Err(AppError::Conflict("Bu indirme zaten doğrulanıyor".into()));
        }
        let progress = verify_emitter(self.inner.app.clone(), id);
        let result = blocking(move || {
            let manifests = installer::installed_manifests(&target);
            if manifests.is_empty() {
                return Err(AppError::NotFound("Kurulu oyunun MD5 listesi".into()));
            }
            installer::verify(&target, &manifests, &[], progress)
        })
        .await;
        lock(&self.inner.verifying).remove(&id);
        result
    }

    pub fn install_status(&self) -> Option<InstallProgress> {
        self.inner.installs.status()
    }

    /// "Takibi bırak": stops following the running installer of record `id`.
    /// Nothing is ended; another install may start.
    pub fn install_dismiss(&self, id: i64) -> AppResult<InstallProgress> {
        self.inner.installs.dismiss(id)
    }

    /// Puts the ready game of record `id` into `target` — only ever from the
    /// user's confirmed dialog — or, without one, leaves it where it is. From
    /// then on the download's folder is the game's own. Moving is instant on
    /// the same drive; to another one the game is copied, checked and only
    /// then deleted (`core::folder_move`), progress as [`PLACE_EVENT`]. The
    /// library is asked about it then; whatever it says, the move stands.
    pub async fn place_ready(&self, id: i64, target: Option<String>) -> AppResult<PlacedGame> {
        // No install may start meanwhile: it could be into or from this folder.
        let installing = self.inner.installs.claim()?;
        self.ensure_idle(id)?;
        // The user acts on it by hand: its "Kur ve unut" chain goes.
        self.drop_auto(id).await?;
        let record = self.inner.db.run(move |c| repo::get_completed(c, id)).await?;
        let slot = self.begin_placing(vec![id], false, &record.name)?;
        let title = installer::suggested_name(&record.name);
        self.release_engine_lock(&record).await;
        // The folders all downloads and films go into, and the other downloads' own.
        let shared = [self.preview_destination(false).await?, self.preview_destination(true).await?];
        let others = folders_beside(self.listed_folders().await?, Entry::Record(id), &record.info_hash);
        let torrents = self.clone();
        let mut placed = blocking(move || {
            // Both are given back when the work ends, whichever way.
            let (_installing, slot) = (installing, slot);
            let source = ready_folder(&record, &shared, &others)?;
            torrents.place_blocking(id, source, target.as_deref(), &slot.cancel)
        })
        .await
        .inspect_err(|err| tracing::info!(completed_id = id, error = %err, "a ready game was not put in its place"))?;
        tracing::info!(completed_id = id, leftover = placed.leftover.is_some(), "a ready game is in its place");
        self.publish_completed().await;
        (placed.library, placed.game_id) = self.library_answer(id, placed.folder.clone(), title, false).await;
        Ok(placed)
    }

    fn begin_placing(&self, ids: Vec<i64>, film: bool, name: &str) -> AppResult<PlacingSlot> {
        let mut placing = lock(&self.inner.placing);
        if placing.is_some() {
            return Err(MoveError::Busy.into());
        }
        let cancel = Arc::new(AtomicBool::new(false));
        *placing = Some(Placing { ids, film, route: None, name: name.to_owned(), cancel: cancel.clone() });
        Ok(PlacingSlot { inner: self.inner.clone(), cancel })
    }

    fn place_blocking(&self, id: i64, source: PathBuf, target: Option<&str>, cancel: &AtomicBool) -> AppResult<PlacedGame> {
        let commit = |folder: &Path| -> AppResult<()> {
            let folder = folder.to_string_lossy();
            // On the disk before the original goes: a power cut must not bring
            // back a record that points at the deleted folder.
            let known = self.inner.db.run_blocking(|c| db::durably(c, |c| repo::set_in_place(c, id, &folder, unix_now())))?;
            if known { Ok(()) } else { Err(MoveError::RecordChanged.into()) }
        };
        let Some(target) = target else {
            commit(&source)?;
            return Ok(placed_game(&source, None));
        };
        let dest = installer::check_new_target(target, &self.inner.forbidden)?;
        if installer::overlaps(&dest, &source) {
            return Err(MoveError::Overlap.into());
        }
        // Another module's: this record itself is held as "being placed".
        let held = self.inner.holders.current()?;
        if held.iter().filter(|held| played::other_user(held.hold).is_some()).any(|held| held.blocks(&source) || held.blocks(&dest)) {
            return Err(MoveError::InUse.into());
        }
        let parent = dest.parent().ok_or(MoveError::TargetInvalid)?.to_path_buf();
        let made = !parent.exists();
        std::fs::create_dir_all(&parent)?;
        let route = Route { source, dest };
        let leftover = self.move_folder(PLACE_EVENT, &id.to_string(), &route, cancel, &commit);
        if leftover.is_err() && made {
            drop(std::fs::remove_dir(&parent));
        }
        let leftover = leftover?;
        Ok(placed_game(&route.dest, leftover.as_deref()))
    }

    /// Instantly on one drive; else copied, checked and only then deleted,
    /// told as `event`. What stayed in the old folder comes back. Blocking.
    fn move_folder(&self, event: &str, id: &str, route: &Route, cancel: &AtomicBool, commit: &dyn Fn(&Path) -> AppResult<()>) -> AppResult<Option<PathBuf>> {
        if folder_move::rename(route, commit)? {
            return Ok(None);
        }
        let emit = |progress: &MoveProgress| {
            if let Err(err) = self.inner.app.emit(event, progress) {
                tracing::warn!(error = %err, event, "could not emit the progress of a move");
            }
        };
        Ok(folder_move::transfer(id, route, cancel, &space::free_space, &emit, commit)?.leftover)
    }

    pub fn cancel_place(&self, id: i64) -> AppResult<()> {
        self.cancel_move(|placing| !placing.film && placing.ids.contains(&id))
    }

    pub fn film_cancel(&self) -> AppResult<()> {
        self.cancel_move(|placing| placing.film)
    }

    fn cancel_move(&self, this: impl Fn(&Placing) -> bool) -> AppResult<()> {
        match lock(&self.inner.placing).as_ref().filter(|placing| this(placing)) {
            Some(placing) => {
                placing.cancel.store(true, Ordering::SeqCst);
                Ok(())
            }
            None => Err(AppError::NotFound("Süren taşıma".into())),
        }
    }

    /// What taking the folder at `source` into the film folder would do
    /// ([`film_folder::route`]); changes nothing.
    pub async fn film_look(&self, source: String) -> AppResult<FilmFolder> {
        let films = self.download_dir(true, false).await?;
        let listed = self.listed_folders().await?;
        let torrents = self.clone();
        blocking(move || {
            let route = torrents.film_route(&source, &films, &listed)?;
            let free_bytes = space::free_space(&films);
            // A copy to a drive whose room Windows does not tell (a network
            // folder) would be refused after the question.
            if free_bytes.is_none() && !same_drive(&route.source, &route.dest) {
                return Err(MoveError::SpaceUnknown.into());
            }
            let size = tree_size(&route.source);
            let text = |path: &Path| path.to_string_lossy().into_owned();
            Ok(FilmFolder {
                name: route.source.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default(),
                source: text(&route.source),
                target: text(&route.dest),
                files: size.files,
                bytes: size.bytes,
                free_bytes,
            })
        })
        .await
    }

    /// Moves the folder at `source` into the film folder, only ever from the
    /// user's confirmed dialog; everything is checked again. Finished
    /// downloads in it follow. Progress as [`FILM_EVENT`].
    pub async fn film_take(&self, source: String) -> AppResult<TakenFilm> {
        let name = Path::new(source.trim()).file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default();
        let slot = self.begin_placing(Vec::new(), true, &name)?;
        let films = self.download_dir(true, true).await?;
        let listed = self.listed_folders().await?;
        let torrents = self.clone();
        let (taken, followed) = blocking(move || {
            // The slot is this closure's: given back when the work ends, whichever way.
            let route = torrents.film_route(&source, &films, &listed)?;
            let ids = records_in(&listed, &route.source);
            if let Some(placing) = lock(&torrents.inner.placing).as_mut() {
                placing.ids = ids.clone();
                placing.route = Some(route.clone());
            }
            // Asked once an install that begins now sees them moving (`install_start`).
            torrents.ensure_unworked(&ids)?;
            // The same for a film that was opened since the way was worked out.
            if torrents.inner.holders.current()?.iter().any(|held| played::other_user(held.hold).is_some() && held.blocks(&route.source)) {
                return Err(MoveError::InUse.into());
            }
            let spellings = other_spellings(&listed, &route.source);
            let films = &torrents.inner.films;
            let film_spellings = films.spellings(&route.source);
            let followed = std::cell::Cell::new(false);
            // Joining an empty rest would leave a separator at the end.
            let below = |folder: &Path, rest: &Path| if rest.as_os_str().is_empty() { folder.to_path_buf() } else { folder.join(rest) };
            let commit = |folder: &Path| -> AppResult<()> {
                // On the disk before the original goes, as for a ready game.
                let any = torrents.inner.db.run_blocking(|c| {
                    db::durably(c, |c| {
                        let mut any = repo::relocate(c, &route.source, folder)?;
                        for (stored, rest) in &spellings {
                            any |= repo::relocate(c, stored, &below(folder, rest))?;
                        }
                        Ok(any)
                    })
                })?;
                followed.set(any);
                // One that is in no download any more.
                films.moved(&route.source, folder);
                for (stored, rest) in &film_spellings {
                    films.moved(stored, &below(folder, rest));
                }
                Ok(())
            };
            let leftover = torrents.move_folder(FILM_EVENT, "", &route, &slot.cancel, &commit)?;
            let text = |path: &Path| path.to_string_lossy().into_owned();
            Ok((TakenFilm { folder: text(&route.dest), leftover: leftover.as_deref().map(text) }, followed.get()))
        })
        .await
        .inspect_err(|err| tracing::info!(error = %err, "a film was not taken into the film folder"))?;
        tracing::info!(followed, leftover = taken.leftover.is_some(), "a film is in the film folder");
        self.inner.films.changed();
        if followed {
            self.publish_completed().await;
        }
        Ok(taken)
    }

    /// Refuses while one of the finished downloads `ids` is being checked or
    /// installed from, also before its installer runs. With none of them, an
    /// install is no reason to wait.
    fn ensure_unworked(&self, ids: &[i64]) -> AppResult<()> {
        let worked_on = |id: &i64| self.pilot().is_running(*id) || lock(&self.inner.verifying).contains(id);
        if !ids.is_empty() && (self.inner.installs.is_claimed() || ids.iter().any(worked_on)) {
            return Err(MoveError::InUse.into());
        }
        Ok(())
    }

    /// Blocking.
    fn film_route(&self, source: &str, films: &Path, listed: &[ListedFolder]) -> AppResult<Route> {
        let games = self.inner.db.run_blocking(|c| repo::library_games(c))?;
        let held = self.inner.holders.current()?;
        let listed: Vec<PathBuf> = listed.iter().filter(|listed| !listed.wiped).map(|listed| listed.folder.clone()).collect();
        film_folder::route(source, films, &Around { fence: &Fence::of_this_pc(), forbidden: &self.inner.forbidden, games: &games, listed: &listed, held: &held })
    }

    /// The app is closing: stops a move and waits for its clean-up.
    async fn stop_placing(&self) {
        if let Some(placing) = lock(&self.inner.placing).as_ref() {
            placing.cancel.store(true, Ordering::SeqCst);
        }
        let deadline = tokio::time::Instant::now() + STOP_TIMEOUT;
        while lock(&self.inner.placing).is_some() && tokio::time::Instant::now() < deadline {
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    }

    /// What installing record `id` into `target` with the Vanta install
    /// engine would be (`arc-unpack-vanta probe`, as the user, changes
    /// nothing). The binary is checked against its pin first (`Integrity`);
    /// a missing engine is `NotFound`. The answer is kept as the allow-list
    /// for the install's components.
    pub async fn install_probe(&self, id: i64, target: String) -> AppResult<ProbeReport> {
        let record = self.inner.db.run(move |c| repo::get_completed(c, id)).await?;
        let forbidden = self.inner.forbidden.clone();
        let report = blocking(move || {
            let folder = PathBuf::from(&record.output_folder);
            let setup = repack_setup(&folder, &record.files)?;
            let target = installer::check_new_target(&target, &forbidden)?;
            let repack = setup.setup.parent().map(Path::to_path_buf).unwrap_or(folder);
            let binary = LockedBinary::open(&sidecar::locate()?)?;
            let mut report = sidecar::probe(&binary, &repack, &target)?;
            report.memory = engine::memory_advice(total_ram());
            Ok(report)
        })
        .await?;
        lock(&self.inner.probes).insert(id, report.clone());
        Ok(report)
    }

    /// Installs record `id` into `target` from the user's confirmed dialog
    /// (the "Kur ve unut" chain starts the engine itself: `auto_start`); its
    /// plan, if it had one, goes. `options.engine` picks the Vanta install engine (one
    /// UAC prompt, no window; components checked against the probe) or the
    /// repack's own `setup.exe` wizard. The download leaves the engine first
    /// if it is still there (its files must not be locked). One install at a
    /// time: the slot is held until the run ends (or the user stops following
    /// a wizard) and freed on every error path.
    pub async fn install_start(&self, id: i64, target: String, options: InstallOptionsInput) -> AppResult<InstallProgress> {
        let slot = self.inner.installs.claim()?;
        // Its setup files may be on their way into the film folder.
        self.ensure_not_moving(id)?;
        if lock(&self.inner.verifying).contains(&id) {
            return Err(AppError::Conflict("Doğrulama bitmeden kurulum başlatılamaz".into()));
        }
        if self.drop_auto(id).await? {
            self.publish_completed().await;
        }
        let record = self.inner.db.run(move |c| repo::get_completed(c, id)).await?;
        self.release_engine_lock(&record).await;
        let forbidden = self.inner.forbidden.clone();
        let folder = PathBuf::from(&record.output_folder);
        let started_at = unix_now();
        let probe = lock(&self.inner.probes).get(&id).cloned();
        let runs_root = self.inner.runs_root.clone();
        let (name, files) = (record.name.clone(), record.files.clone());
        let engine_kind = options.engine;
        // Nothing vouches for what a wizard installed.
        let wipe_setup = options.wipe_setup && engine_kind == InstallEngine::Arc;
        let shortcut = options.shortcut;
        let games = self.library_places().await;
        let (target, started) = blocking(move || {
            let setup = match options.engine {
                InstallEngine::Arc => repack_setup(&folder, &files)?,
                InstallEngine::Wizard => payload::detect(&folder, &files).setup(&folder, options.setup.as_deref())?,
            };
            let target = installer::check_new_target(&target, &forbidden)?;
            if installer::overlaps(&target, &folder) {
                return Err(AppError::Conflict(OVERLAPS_DOWNLOAD.into()));
            }
            let repack = setup.setup.parent().map(Path::to_path_buf).unwrap_or_else(|| folder.clone());
            let started = match options.engine {
                InstallEngine::Wizard => {
                    let created = !target.exists();
                    make_target(&target, installer::is_fresh_target(&target))?;
                    // Another maker's installer gets no switches: they could mean anything to it.
                    let args = if setup.inno { installer::inno_args(&target)? } else { String::new() };
                    let running = install_run::start_setup(&setup.setup, &repack, &args, options.priority_mode.start_priority());
                    if running.is_err() && created {
                        // Nothing ran (the prompt was refused): no folder of ours is left behind. Only an empty one goes.
                        drop(std::fs::remove_dir(&target));
                    }
                    Started::Wizard(running?)
                }
                InstallEngine::Arc => {
                    let start = EngineStart { id, name, repack: &repack, target: &target, started_at, runs_root: &runs_root, games };
                    Started::Engine(start_engine(&start, &options, probe)?)
                }
            };
            Ok((target, started))
        })
        .await?;
        let (pid, elevated) = match &started {
            Started::Wizard(running) => (running.pid(), running.elevated()),
            Started::Engine(run) => (run.process.pid(), true),
        };
        tracing::info!(completed_id = id, ?pid, elevated, engine = ?engine_kind, "repack install started by the user");
        let mut progress = install_run::new_progress(
            id,
            record.name,
            target.to_string_lossy().into_owned(),
            engine_kind,
            pid,
            elevated,
            started_at,
        );
        progress.setup_fate = wipe_setup.then_some(SetupFate::Waiting);
        progress.shortcut = shortcut;
        Ok(self.inner.installs.begin(slot, progress, started, started_at))
    }

    /// For a run that starts: without them its clean-up only refuses more.
    async fn library_places(&self) -> Vec<String> {
        self.inner.db.run(|c| repo::all_game_places(c)).await.unwrap_or_else(|err| {
            tracing::warn!(error = %err, "could not read the library's folders before an install");
            Vec::new()
        })
    }

    /// For a deletion: a library that cannot be read is an error, never an
    /// empty one ([`Self::library_places`] is not for that).
    async fn library_games(&self) -> AppResult<Vec<LibraryGame>> {
        self.inner.db.run(|c| repo::library_games(c)).await
    }

    /// Asks the running engine install of record `id` to stop (its cancel
    /// file); the result arrives as the run's last snapshot.
    pub fn install_cancel(&self, id: i64) -> AppResult<InstallProgress> {
        self.inner.installs.cancel(id)
    }

    /// What [`Self::install_clean_partial`] would delete: the folder, and all
    /// that is in it now. Reads only.
    pub async fn install_partial_info(&self, id: i64) -> AppResult<PartialInstall> {
        let (_, target, _) = self.inner.installs.partial_target(id)?;
        blocking(move || {
            let TreeSize { files, bytes, .. } = tree_size(&target);
            Ok(PartialInstall { target: target.to_string_lossy().into_owned(), files, bytes })
        })
        .await
    }

    /// Removes the files an unfinished engine install of record `id` wrote,
    /// only when its folder was new or empty before it and nothing else lives
    /// there now ([`occupied`]). Returns bytes freed.
    pub async fn install_clean_partial(&self, id: i64) -> AppResult<u64> {
        // No install may start meanwhile (it could be into the same folder).
        let slot = self.inner.installs.claim()?;
        let (run, target, fresh) = self.inner.installs.partial_target(id)?;
        let forbidden = self.inner.forbidden.clone();
        let torrents = self.clone();
        let removal = blocking(move || {
            let target = installer::check_target(&target.to_string_lossy(), &forbidden)?;
            let games = torrents.inner.db.run_blocking(|c| repo::game_places(c))?;
            let games = newer_places(&target, games, &torrents.inner.installs.kept_entries(run));
            if occupied(&target, torrents.inner.holders.current()?, games) {
                return Err(AppError::InvalidCoded {
                    message: "Bu klasörü artık bir indirme, kütüphanedeki bir oyun ya da süren bir iş kullanıyor; hiçbir şey silinmedi".into(),
                    code: ErrorCode::new("torrent.partialOccupied"),
                });
            }
            installer::remove_partial(&target, fresh)
        })
        .await?;
        tracing::info!(id, files = removal.files, freed = removal.freed_bytes, left = removal.left, "removed an unfinished install");
        // Links stay on purpose; files do not, and the user can try again.
        if removal.left > 0 || removal.drive_gone {
            self.inner.installs.partly_removed(run);
        }
        if removal.drive_gone {
            return Err(installer::drive_missing());
        }
        if removal.left > 0 {
            return Err(AppError::InvalidCoded {
                message: "Yarım kalan dosyaların bir kısmı silinemedi; başka bir programda açık olabilirler".into(),
                code: ErrorCode::with("torrent.partialLeft", "count", removal.left),
            });
        }
        self.inner.installs.partial_removed(run);
        drop(slot);
        Ok(removal.freed_bytes)
    }

    /// `record`'s own download, if it is still in the engine, leaves it
    /// (files kept). Only that one ([`record_downloads`]): the same torrent
    /// downloaded again since runs on.
    async fn release_engine_lock(&self, record: &CompletedRecord) {
        let Some(session) = self.running() else { return };
        let session = &session;
        let all: Vec<(usize, String, PathBuf)> =
            handles(session).iter().map(|h| (h.id(), h.info_hash().as_string(), h.output_folder().to_path_buf())).collect();
        let held = record_downloads(record, &all);
        for torrent_id in held {
            match session.delete(TorrentIdOrHash::Id(torrent_id), false).await {
                Ok(()) => tracing::info!(torrent_id, "released the files of a download before installing"),
                Err(err) => tracing::warn!(error = %err, "could not release a download before installing"),
            }
            lock(&self.inner.settled).remove(&torrent_id);
        }
        self.publish_progress(session);
    }

    // ── Settings ─────────────────────────────────────────────────────────

    pub async fn settings(&self) -> AppResult<TorrentSettings> {
        let (stored, seed_on_complete) = self.inner.db.run(|c| repo::settings(c)).await?;
        let ((download_limit_kbps, upload_limit_kbps), films) = self.inner.db.run(|c| Ok((repo::limits(c)?, repo::media_dir(c)?))).await?;
        let (download_dir, is_default) = match stored {
            Some(dir) => (dir, false),
            None => (self.default_dir()?.to_string_lossy().into_owned(), true),
        };
        let (media_dir, media_is_default) = films.map_or_else(|| (download_dir.clone(), true), |dir| (dir, false));
        Ok(TorrentSettings { download_dir, is_default, media_dir, media_is_default, seed_on_complete, download_limit_kbps, upload_limit_kbps })
    }

    pub async fn set_settings(&self, input: TorrentSettingsInput) -> AppResult<TorrentSettings> {
        let forbidden = self.inner.forbidden.clone();
        let (had_dir, had_films) = self.inner.db.run(|c| Ok((repo::settings(c)?.0, repo::media_dir(c)?))).await?;
        let (dir, films) = blocking(move || {
            Ok((folder_setting(input.download_dir, had_dir.as_deref(), &forbidden)?, folder_setting(input.media_dir, had_films.as_deref(), &forbidden)?))
        })
        .await?;
        let seed = input.seed_on_complete;
        let down = checked_limit(input.download_limit_kbps)?;
        let up = checked_limit(input.upload_limit_kbps)?;
        self.inner
            .db
            .run(move |c| {
                repo::set_settings(c, dir.as_deref(), seed)?;
                repo::set_media_dir(c, films.as_deref())?;
                repo::set_limits(c, down, up)
            })
            .await?;
        self.inner.seed_on_complete.store(seed, Ordering::Relaxed);
        lock(&self.inner.auto).drop_temp_limit();
        // The library reads the film folder.
        self.inner.films.changed();
        // A running session takes the new limits at once; a session started
        // later reads them from the database.
        if let Some(session) = self.running() {
            session.ratelimits.set_download_bps(limit_bps(down));
            session.ratelimits.set_upload_bps(limit_bps(up));
        }
        self.settings().await
    }

    fn default_dir(&self) -> AppResult<PathBuf> {
        Ok(self.inner.app.path().download_dir()?.join(DEFAULT_SUBFOLDER))
    }

    /// The folder the user chose for downloads, or for films with `film` (then
    /// the one for downloads when there is none).
    async fn stored_dir(&self, film: bool) -> AppResult<Option<String>> {
        let read = move |c: &mut rusqlite::Connection| {
            let films = if film { repo::media_dir(c)? } else { None };
            Ok(films.or(repo::settings(c)?.0))
        };
        self.inner.db.run(read).await
    }

    /// Where a preview says the files will go (nothing is created yet).
    async fn preview_destination(&self, film: bool) -> AppResult<PathBuf> {
        self.stored_dir(film).await?.map_or_else(|| self.default_dir(), |dir| Ok(PathBuf::from(dir)))
    }

    /// The folder of the settings, checked; the default one is created inside
    /// the user's Downloads folder (itself checked first) when missing.
    async fn download_dir(&self, film: bool, create_default: bool) -> AppResult<PathBuf> {
        let forbidden = self.inner.forbidden.clone();
        match self.stored_dir(film).await? {
            Some(dir) => blocking(move || paths::check_destination(&dir, &forbidden)).await,
            None => {
                let downloads = self.inner.app.path().download_dir()?;
                blocking(move || {
                    let parent = paths::check_destination(&downloads.to_string_lossy(), &forbidden)?;
                    let dir = parent.join(DEFAULT_SUBFOLDER);
                    if create_default {
                        std::fs::create_dir_all(&dir)?;
                    }
                    Ok(dir)
                })
                .await
            }
        }
    }

    // ── Kur ve unut (Step 16.17) ─────────────────────────────────────────

    fn pilot(&self) -> MutexGuard<'_, Autopilot> {
        lock(&self.inner.autopilot)
    }

    /// A plan for a download called `name`: the game's folder (the root plus
    /// the proposed name) is checked like `install_target`, and never inside
    /// or around the download's own folder.
    async fn checked_plan(&self, plan: InstallPlan, name: String, download_folder: Option<PathBuf>) -> AppResult<autopilot::Plan> {
        let forbidden = self.inner.forbidden.clone();
        blocking(move || {
            let root = plan.install_root.trim();
            if root.is_empty() {
                return Err(AppError::InvalidInput("Kurulum klasörü seçilmedi".into()));
            }
            let target = installer::check_new_target(&autopilot::target_of(root, &name), &forbidden)?;
            if download_folder.is_some_and(|folder| installer::overlaps(&target, &folder)) {
                return Err(AppError::InvalidInput(OVERLAPS_DOWNLOAD.into()));
            }
            let root = target.parent().ok_or_else(|| AppError::InvalidInput("Kurulum klasörü kullanılamaz".into()))?;
            Ok(autopilot::Plan {
                install_root: root.to_string_lossy().into_owned(),
                wipe_setup: plan.wipe_setup,
                sleep_after: plan.sleep_after,
                shortcut: plan.shortcut,
                created_at: unix_now(),
            })
        })
        .await
    }

    async fn save_plan(&self, info_hash: String, plan: autopilot::Plan) -> AppResult<()> {
        let (hash, stored) = (info_hash.clone(), plan.clone());
        self.inner.db.run(move |c| repo::upsert_plan(c, &hash, &stored)).await?;
        self.pilot().set_plan(&info_hash, plan);
        Ok(())
    }

    async fn forget_plan(&self, info_hash: String) -> AppResult<()> {
        self.pilot().drop_plan(&info_hash);
        self.inner.db.run(move |c| repo::set_plan_row(c, &info_hash, None)).await
    }

    /// "Bitince kur" turned on, changed (`Some`) or off for running download
    /// `id`. A film has nothing to install.
    pub async fn set_install_plan(&self, id: usize, plan: Option<InstallPlan>) -> AppResult<()> {
        let (session, handle) = self.handle(id)?;
        let (info_hash, name, folder) = (handle.info_hash().as_string(), name_of(&handle), handle.output_folder().to_path_buf());
        if plan.is_some() && torrent_files(&handle, true).is_ok_and(|files| payload::content_of_files(&files).is_some()) {
            return Err(AppError::InvalidInput("Bu bir film ya da dizi; kurulacak bir şey yok".into()));
        }
        drop(handle);
        match plan {
            Some(plan) => {
                let plan = self.checked_plan(plan, name, Some(folder)).await?;
                self.save_plan(info_hash, plan).await?;
                tracing::info!(torrent_id = id, "install plan set");
            }
            None => {
                self.forget_plan(info_hash).await?;
                tracing::info!(torrent_id = id, "install plan dropped");
            }
        }
        self.publish_progress(&session);
        Ok(())
    }

    /// "Vazgeç" on a finished download's card: its chain and plan go, unless
    /// a step of it runs (`Conflict`).
    pub async fn cancel_auto_install(&self, id: i64) -> AppResult<()> {
        if self.drop_auto(id).await? {
            tracing::info!(completed_id = id, "the user let go of a planned install");
        }
        self.publish_completed().await;
        self.inner.autopilot_wake.notify_one();
        Ok(())
    }

    /// "İzin ver ve kur", "Yeniden dene": a chain that stopped for want of the
    /// permission or of room is back in line with its choices. In any other
    /// state (a second press) nothing changes.
    pub async fn retry_auto_install(&self, id: i64) -> AppResult<()> {
        if !self.pilot().retry(id) {
            return Ok(());
        }
        tracing::info!(completed_id = id, "the user sent a stopped install back in line");
        self.save_row(id).await;
        self.publish_completed().await;
        self.inner.autopilot_wake.notify_one();
        Ok(())
    }

    /// Record `id`'s chain and plan go (the user acts on it by hand). `true`
    /// = it had one; `Conflict` while a step of it runs.
    async fn drop_auto(&self, id: i64) -> AppResult<bool> {
        let dropped = self.pilot().cancel(id).map_err(|()| AppError::Conflict("Otomatik kurulumun bir adımı sürüyor".into()))?;
        let Some(info_hash) = dropped else { return Ok(false) };
        self.inner.db.run(move |c| repo::set_plan_row(c, &info_hash, None)).await?;
        Ok(true)
    }

    /// A download finished as `record` (`completed_id`): with a plan its chain
    /// gets in line, unless its files say that it cannot install by itself.
    async fn plan_finished(&self, completed_id: i64, record: CompletedRecord) -> AfterDownload {
        if !self.pilot().has_plan(&record.info_hash) {
            return AfterDownload::User;
        }
        let (folder, files) = (PathBuf::from(&record.output_folder), record.files.clone());
        let kind = blocking(move || Ok(kind_of(&folder, &files))).await.unwrap_or(None);
        let after = self.pilot().enqueue(completed_id, &record.info_hash, &record.name, record.total_bytes, kind);
        tracing::info!(completed_id, ?after, "a planned download finished");
        match after {
            AfterDownload::User => {}
            AfterDownload::Install | AfterDownload::OwnSetup => self.save_row(completed_id).await,
            AfterDownload::Dropped(_) => self.write_row(record.info_hash, None).await,
        }
        after
    }

    /// Writes where record `id`'s chain stands into its plan's row.
    async fn save_row(&self, completed_id: i64) {
        let found = {
            let pilot = self.pilot();
            pilot.ticket(completed_id).map(|t| t.info_hash.clone()).zip(pilot.row(completed_id))
        };
        let Some((info_hash, row)) = found else { return };
        self.write_row(info_hash, row).await;
    }

    async fn write_row(&self, info_hash: String, row: Option<autopilot::RowState>) {
        if let Err(err) = self.inner.db.run(move |c| repo::set_plan_row(c, &info_hash, row)).await {
            tracing::warn!(error = %err, "could not save where a planned install stands");
        }
    }

    /// Moves the line every [`PUMP_TICK`], and at once when woken.
    pub fn spawn_autopilot(&self) {
        let torrents = self.clone();
        tauri::async_runtime::spawn(async move {
            tokio::time::sleep(PUMP_FIRST).await;
            loop {
                torrents.pump().await;
                tokio::select! {
                    () = torrents.inner.autopilot_wake.notified() => {}
                    () = tokio::time::sleep(PUMP_TICK) => {}
                }
            }
        });
    }

    /// One move of the line: the next chain starts when nothing is in the
    /// way; when all is over and one asked for it, sleep is asked for.
    async fn pump(&self) {
        // Read before the line is locked: `Busy` asks this module too.
        let games: Vec<String> = self.inner.busy.current().into_iter().filter(|item| item.kind.fills_the_screen()).map(|item| item.title).collect();
        if games.is_empty() {
            self.announce_held();
        }
        let slot_holder = self
            .inner
            .installs
            .status()
            .filter(|run| run.phase == InstallPhase::Running)
            .map(|run| run.name)
            .or_else(|| lock(&self.inner.placing).as_ref().filter(|p| !p.film).map(|p| p.name.clone()));
        let verifying = lock(&self.inner.verifying).iter().copied().collect();
        let now = Situation { slot_holder, slot_claimed: self.inner.installs.is_claimed(), verifying, games };
        let (step, shown) = {
            let mut pilot = self.pilot();
            let shown = pilot.views();
            (pilot.pump(&now), shown)
        };
        match step.start {
            // Sent once the start goes ahead (`try_auto_start`).
            Some(id) => self.auto_start(id, shown).await,
            None if step.changed => self.publish_completed().await,
            None => {}
        }
        let planned = self.downloads_planned();
        if self.pilot().take_sleep(planned) {
            tracing::info!("every planned install is over; sleep was asked for");
            self.inner.bus.publish(DomainEvent::SleepRequested);
        }
    }

    /// A download with a plan is still coming ([`still_coming`]). One the
    /// engine did not take (`not_loaded`) is not.
    fn downloads_planned(&self) -> bool {
        let Some(session) = self.running() else { return false };
        let planned = self.pilot().plan_hashes();
        if planned.is_empty() {
            return false;
        }
        let held = lock(&self.inner.auto).held();
        handles(&session).iter().filter(|h| planned.contains(&h.info_hash().as_string())).any(|h| {
            let stats = h.stats();
            let id = h.id();
            still_coming(status_of(&stats.state, stats.finished), held.contains(&id), lock(&self.inner.stall).holds_sleep(id))
        })
    }

    /// Starts record `id`'s chain; `shown` = the cards as they were before the
    /// line moved.
    async fn auto_start(&self, id: i64, shown: HashMap<i64, AutoInstallView>) {
        let Err(halt) = self.try_auto_start(id).await else { return };
        tracing::info!(completed_id = id, ?halt, "a planned install did not start");
        if halt == Halt::Later {
            // Nothing was written or sent for this start: only a card that
            // changed otherwise is sent.
            let unchanged = {
                let mut pilot = self.pilot();
                pilot.not_started(id, halt);
                pilot.views() == shown
            };
            if !unchanged {
                self.publish_completed().await;
            }
            return;
        }
        let ticket = self.pilot().ticket(id).cloned();
        self.pilot().not_started(id, halt);
        let mut dropped = Vec::new();
        match (halt, ticket) {
            (Halt::Drop(why), Some(ticket)) => {
                self.write_row(ticket.info_hash, None).await;
                dropped.push(PlanDropped { name: ticket.name, why });
            }
            _ => self.save_row(id).await,
        }
        self.publish_told(Vec::new(), dropped).await;
        self.inner.autopilot_wake.notify_one();
    }

    /// Starts record `id`'s planned install with the engine: its default
    /// components, automatic memory, balanced priority, through UAC. Never
    /// the wizard. Blocks until the prompt is answered.
    async fn try_auto_start(&self, id: i64) -> Result<(), Halt> {
        let failed = move |err: AppError| {
            tracing::warn!(completed_id = id, error = %err, "a planned install could not start");
            Halt::Stop(AutoInstallStop::InstallFailed)
        };
        let slot = self.inner.installs.claim().map_err(|_| Halt::Later)?;
        if self.ensure_not_moving(id).is_err() || lock(&self.inner.verifying).contains(&id) {
            return Err(Halt::Later);
        }
        // It goes ahead: the card waits for the prompt.
        self.save_row(id).await;
        self.publish_completed().await;
        let record = self.inner.db.run(move |c| repo::get_completed(c, id)).await.map_err(failed)?;
        let target = self.pilot().ticket(id).map(|t| t.target.clone()).ok_or(Halt::Stop(AutoInstallStop::InstallFailed))?;
        if in_place(&record) {
            return Err(Halt::Drop(PlanDrop::Ready));
        }
        if record.engine_failed.as_deref() == Some(sidecar::PINNED_SHA256) {
            return Err(Halt::Stop(AutoInstallStop::Unsupported));
        }
        self.release_engine_lock(&record).await;
        let forbidden = self.inner.forbidden.clone();
        let name = record.name.clone();
        let Prepared { repack, target, probe } = blocking(move || Ok(prepare_auto(&record, &target, &forbidden))).await.map_err(failed)??;
        lock(&self.inner.probes).insert(id, probe.clone());
        let options = InstallOptionsInput {
            engine: InstallEngine::Arc,
            components: None,
            memory_limit_gb: None,
            priority_mode: PriorityMode::Balanced,
            setup: None,
            // Its chain sees to both.
            wipe_setup: false,
            shortcut: false,
        };
        let (runs_root, started_at) = (self.inner.runs_root.clone(), unix_now());
        let run_name = name.clone();
        let games = self.library_places().await;
        let started = blocking(move || {
            let start = EngineStart { id, name: run_name, repack: &repack, target: &target, started_at, runs_root: &runs_root, games };
            Ok(start_engine(&start, &options, Some(probe)).map(|run| (run, target)))
        })
        .await
        .map_err(failed)?;
        let (run, target) = match started {
            Ok(started) => started,
            Err(AppError::ElevationCancelled) => return Err(Halt::Stop(AutoInstallStop::PermissionDenied)),
            Err(err) => return Err(failed(err)),
        };
        let pid = run.process.pid();
        tracing::info!(completed_id = id, ?pid, "a planned install started with the install engine (Kur ve unut)");
        let mut progress = install_run::new_progress(id, name, target.to_string_lossy().into_owned(), InstallEngine::Arc, pid, true, started_at);
        progress.planned = true;
        self.pilot().started(id);
        self.save_row(id).await;
        self.inner.installs.begin(slot, progress, Started::Engine(run), started_at);
        self.publish_completed().await;
        Ok(())
    }

    /// A run ended (any run: the line may move), once per run. A planned one
    /// goes on to its check; the library is asked about any other that ended
    /// well.
    async fn run_ended(&self, progress: InstallProgress) {
        let id = progress.completed_id;
        let end = autopilot::install_end(progress.phase, progress.report.as_ref());
        let moved = progress.engine == InstallEngine::Arc && self.pilot().install_ended(id, end);
        if moved {
            tracing::info!(completed_id = id, phase = ?progress.phase, "a planned install ended");
            self.save_row(id).await;
            self.publish_completed().await;
            let verifying = self.pilot().stage(id) == Some(AutoInstallStage::Verifying);
            if verifying {
                let torrents = self.clone();
                tauri::async_runtime::spawn(async move { torrents.auto_verify(id).await });
            }
        }
        // The line does not wait for the library, only for setup files that are to go (`settle_setup`).
        self.inner.autopilot_wake.notify_one();
        let after = after_run(&progress, moved || self.pilot().is_running(id));
        if after == AfterRun::Nothing {
            self.keep_setup(&progress, None);
        } else {
            self.tell_library(progress, after).await;
        }
    }

    /// The setup files of an ended run stay without a look at the game;
    /// `told` says why, `None` when the user hears it otherwise.
    fn keep_setup(&self, progress: &InstallProgress, told: Option<SetupFate>) {
        if progress.is_settling() && self.inner.installs.setup_fate(progress.run_id, told, None) {
            self.inner.autopilot_wake.notify_one();
        }
    }

    /// An install no chain looks after ended well: the library is asked about
    /// it (one with damaged files is the user's to add), and the user told.
    async fn tell_library(&self, progress: InstallProgress, after: AfterRun) {
        let id = progress.completed_id;
        // A restart called its chain cut short before the run's end was read.
        let cut_short = self.pilot().was_cut_short(id);
        if cut_short {
            match self.drop_auto(id).await {
                Ok(_) => self.publish_completed().await,
                Err(err) => tracing::warn!(completed_id = id, error = %err, "could not let go of a chain whose install had ended"),
            }
        }
        // From here on nobody else touches the record: its files may go.
        let wanted = after == AfterRun::Ask && progress.is_settling();
        let wipes = wanted && lock(&self.inner.verifying).insert(id);
        let (outcome, game_id) = match after {
            AfterRun::Ask => self.library_answer(id, progress.target.clone(), installer::suggested_name(&progress.name), progress.shortcut).await,
            AfterRun::Pick | AfterRun::Nothing => (InstallLibraryOutcome::Pick, None),
        };
        self.inner.installs.answered(progress.run_id, outcome, game_id);
        // "Temizle" took the record away meanwhile: with the answer told, the run goes after it.
        if !wipes && matches!(self.inner.db.run(move |c| repo::get_completed(c, id)).await, Err(AppError::NotFound(_))) {
            self.inner.installs.forget(id);
        }
        self.announce(vec![match after {
            AfterRun::Pick => News::Damaged { name: progress.name.clone() },
            AfterRun::Ask | AfterRun::Nothing => News::Installed { name: progress.name.clone(), library: Some(outcome) },
        }]);
        if wipes {
            self.settle_setup(&progress).await;
        } else {
            // Another check of the record goes on, or its damaged files were just told about.
            self.keep_setup(&progress, wanted.then_some(SetupFate::Unchecked));
        }
    }

    /// "Kurulunca indirilen dosyaları sil" for a run the user started: the
    /// installed game is checked as a chain checks its own, and only when every
    /// file is whole do the downloaded ones go. The caller put the record into
    /// `verifying`; it is taken out here.
    async fn settle_setup(&self, progress: &InstallProgress) {
        let (id, run) = (progress.completed_id, progress.run_id);
        let target = PathBuf::from(&progress.target);
        self.inner.installs.setup_fate(run, SetupFate::Checking, None);
        let unchecked = autopilot::install_end(progress.phase, progress.report.as_ref()) == autopilot::InstallEnd::Unchecked;
        let checked = self.check_installed(id, target.clone()).await;
        let (fate, freed) = match checked.map(|(problems, listed)| wipe_verdict(problems, unchecked && !listed)) {
            Err(err) => {
                tracing::warn!(error = %err, completed_id = id, "could not check an installed game; its setup files stay");
                (Some(SetupFate::Unchecked), None)
            }
            Ok(Some(kept)) => (Some(kept), None),
            Ok(None) => match self.wipe_setup(id, &target, Some(progress.started_at)).await {
                Ok(Wiped::Gone(freed)) => (Some(SetupFate::Deleted), Some(freed)),
                Ok(Wiped::Kept) => (Some(SetupFate::Failed), None),
                Ok(Wiped::Replaced) => (None, None),
                Err(err) => {
                    tracing::warn!(error = %err, completed_id = id, "could not delete the setup files after an install");
                    (Some(SetupFate::Failed), None)
                }
            },
        };
        tracing::info!(completed_id = id, ?fate, ?freed, "the setup files of an install were seen to");
        // The result is told first, then the download may leave the list (`forget_settled`).
        let turn = self.inner.ending.lock().await;
        self.inner.installs.setup_fate(run, fate, freed);
        self.publish_completed().await;
        lock(&self.inner.verifying).remove(&id);
        drop(turn);
        self.forget_settled().await;
        // The next install in line waited for this.
        self.inner.autopilot_wake.notify_one();
    }

    /// Asks the library about the game record `id` put into `folder`
    /// (`GameInstalled`), at most [`LIBRARY_WAIT`]. Without an answer the user
    /// picks.
    async fn library_answer(&self, id: i64, folder: String, title: String, shortcut: bool) -> Answer {
        let publish = || {
            self.inner.bus.publish(DomainEvent::GameInstalled { completed_id: id, folder, title, shortcut });
        };
        match self.inner.library_waits.ask(id, LIBRARY_WAIT, publish).await {
            Some((outcome, game_id)) => {
                tracing::info!(completed_id = id, ?outcome, "the library answered for an installed game");
                (outcome, game_id)
            }
            None => {
                tracing::warn!(completed_id = id, "the library did not answer in time for an installed game");
                (InstallLibraryOutcome::Pick, None)
            }
        }
    }

    /// The game in `target` against the MD5 lists the repack left next to it:
    /// how many files are not whole, and whether a list was gone through at all
    /// (not: the engine's own check was all there is). Progress as
    /// [`VERIFY_EVENT`]. Reads only.
    async fn check_installed(&self, id: i64, target: PathBuf) -> AppResult<(u32, bool)> {
        let progress = verify_emitter(self.inner.app.clone(), id);
        blocking(move || look_at_installed(&target, progress)).await
    }

    /// The check of a planned install ([`Self::check_installed`]).
    async fn auto_verify(&self, id: i64) {
        let Some(target) = self.pilot().ticket(id).map(|t| PathBuf::from(&t.target)) else { return };
        lock(&self.inner.verifying).insert(id);
        let checked = self.check_installed(id, target).await;
        lock(&self.inner.verifying).remove(&id);
        let checked = checked.inspect_err(|err| tracing::warn!(error = %err, "could not check a planned install")).ok();
        let (problems, listed) = (checked.map(|(problems, _)| problems), checked.is_some_and(|(_, listed)| listed));
        if !self.pilot().verified(id, problems, listed) {
            return;
        }
        tracing::info!(completed_id = id, ?problems, "a planned install was checked");
        self.save_row(id).await;
        self.publish_completed().await;
        let to_library = self.pilot().stage(id) == Some(AutoInstallStage::Library);
        if to_library {
            self.ask_library(id);
        } else {
            self.inner.autopilot_wake.notify_one();
        }
    }

    /// Asks the library to add the game (`GameInstalled`); without an answer
    /// in [`LIBRARY_WAIT`] the chain goes on.
    fn ask_library(&self, id: i64) {
        let Some(ticket) = self.pilot().ticket(id).cloned() else { return };
        let title = installer::suggested_name(&ticket.name);
        self.inner.bus.publish(DomainEvent::GameInstalled { completed_id: id, folder: ticket.target, title, shortcut: ticket.shortcut });
        let torrents = self.clone();
        tauri::async_runtime::spawn(async move {
            tokio::time::sleep(LIBRARY_WAIT).await;
            torrents.library_answered(id, None, None).await;
        });
    }

    async fn library_answered(&self, id: i64, outcome: Option<InstallLibraryOutcome>, game_id: Option<String>) {
        if !self.pilot().library_done(id, outcome, game_id) {
            return;
        }
        match outcome {
            Some(outcome) => tracing::info!(completed_id = id, ?outcome, "the library answered for a planned install"),
            None => tracing::warn!(completed_id = id, "the library did not answer in time; the planned install goes on"),
        }
        self.save_row(id).await;
        self.publish_completed().await;
        let cleaning = self.pilot().stage(id) == Some(AutoInstallStage::Cleaning);
        let mut turn = None;
        if cleaning {
            let target = self.pilot().ticket(id).map(|t| PathBuf::from(&t.target));
            let wiped = match target {
                Some(target) => self
                    .wipe_setup(id, &target, None)
                    .await
                    .inspect_err(|err| tracing::warn!(error = %err, "could not delete the setup files of a planned install"))
                    .is_ok_and(|wiped| matches!(wiped, Wiped::Gone(_))),
                None => false,
            };
            // Its end is told first, then it may leave the list (`forget_settled`).
            turn = Some(self.inner.ending.lock().await);
            self.pilot().cleaned(id, wiped);
        }
        tracing::info!(completed_id = id, "a planned install is done");
        self.save_row(id).await;
        self.publish_completed().await;
        drop(turn);
        self.forget_settled().await;
        self.inner.autopilot_wake.notify_one();
    }

    /// Deletes the files record `id` downloaded (nothing else in its folder)
    /// after its game was installed into `target`; the record stays. Never for a game that lives in that folder (the
    /// library's word counts too: `played`), never when the game's folder and
    /// the download's touch. `since`: when the install began; a record that
    /// finished later is of new files, downloaded once more.
    async fn wipe_setup(&self, id: i64, target: &Path, since: Option<i64>) -> AppResult<Wiped> {
        let record = self.inner.db.run(move |c| repo::get_completed(c, id)).await?;
        if since.is_some_and(|since| record.completed_at > since) {
            return Ok(Wiped::Replaced);
        }
        let (game, download) = (target.to_path_buf(), PathBuf::from(&record.output_folder));
        if in_place(&record) || blocking(move || Ok(installer::overlaps(&game, &download))).await? {
            return Ok(Wiped::Kept);
        }
        let games = self.library_games().await?;
        // Still seeding: the engine lets go first (its files stay for us to delete).
        self.release_engine_lock(&record).await;
        let others = folders_beside(self.listed_folders().await?, Entry::Record(id), &record.info_hash);
        let holders = self.inner.holders.clone();
        let freed = blocking(move || delete_download(&record, &games, &others, &holders)).await?;
        self.inner.db.run(move |c| repo::set_setup_wiped(c, id, unix_now())).await?;
        tracing::info!(completed_id = id, freed, "the setup files of a verified install were deleted");
        Ok(Wiped::Gone(freed))
    }

    // ── Requests from other modules ──────────────────────────────────────

    /// Previews what another module asks to download (`DownloadRequested`).
    pub fn spawn_request_listener(&self, bus: &EventBus) {
        let torrents = self.clone();
        let mut rx = bus.subscribe();
        tauri::async_runtime::spawn(async move {
            loop {
                match rx.recv().await {
                    Ok(DomainEvent::GamesAdded { .. }) => {
                        let torrents = torrents.clone();
                        tauri::async_runtime::spawn(async move { torrents.forget_settled().await });
                    }
                    Ok(DomainEvent::DownloadRequested { source, title }) => torrents.requested(source, title),
                    Ok(DomainEvent::TorrentAutomation { command }) => torrents.automation(command).await,
                    // A game closed: a planned install that waited for it may start.
                    Ok(DomainEvent::GameExited { .. } | DomainEvent::NeverStarted { .. }) => torrents.inner.autopilot_wake.notify_one(),
                    Ok(DomainEvent::GameFolderRemoved { folder }) => {
                        let torrents = torrents.clone();
                        tauri::async_runtime::spawn(async move { torrents.game_folder_removed(folder).await });
                    }
                    Ok(DomainEvent::GameFolderMoved { from, to }) => {
                        let torrents = torrents.clone();
                        tauri::async_runtime::spawn(async move { torrents.game_folder_moved(from, to).await });
                    }
                    Ok(DomainEvent::InstalledGameAdded { completed_id, outcome, game_id }) => {
                        // Asked for a run or a ready game; else it is a chain's answer.
                        if torrents.inner.library_waits.answered(completed_id, outcome, game_id.clone()) {
                            continue;
                        }
                        let torrents = torrents.clone();
                        tauri::async_runtime::spawn(async move { torrents.library_answered(completed_id, Some(outcome), game_id).await });
                    }
                    Ok(_) => {}
                    Err(RecvError::Lagged(skipped)) => tracing::warn!(skipped, "torrent request listener lagged"),
                    Err(RecvError::Closed) => break,
                }
            }
        });
    }

    /// Carries out an automation command; undoing touches only what an
    /// earlier command did (`AutoHold`). Without a session there is nothing
    /// to pause, and a limit waits for the session to start.
    async fn automation(&self, command: TorrentAutomationCommand) {
        let _one = self.inner.holding.lock().await;
        let session = self.running();
        let session = session.as_ref();
        match command {
            TorrentAutomationCommand::PauseAll | TorrentAutomationCommand::ResumeAll => {
                let Some(session) = session else { return };
                let all = handles(session);
                let states: Vec<(usize, bool)> = all.iter().map(|h| (h.id(), h.is_paused())).collect();
                let pausing = command == TorrentAutomationCommand::PauseAll;
                let ids = {
                    let mut hold = lock(&self.inner.auto);
                    if pausing { hold.pause(&states) } else { hold.resume(&states) }
                };
                if pausing {
                    self.save_hold().await;
                }
                for handle in all.iter().filter(|h| ids.contains(&h.id())) {
                    let done = if pausing { session.pause(handle).await } else { session.unpause(handle).await };
                    if let Err(err) = done {
                        tracing::debug!(error = %err, pausing, "automation could not change a download");
                    }
                }
                if !pausing {
                    self.save_hold().await;
                }
                tracing::info!(count = ids.len(), pausing, "automation changed downloads");
                self.publish_progress(session);
            }
            TorrentAutomationCommand::SetTempDownloadLimit(Some(kbps)) => {
                lock(&self.inner.auto).set_temp_limit(Some(kbps.min(MAX_LIMIT_KBPS)));
                let Some(session) = session else { return };
                match self.inner.db.run(|c| repo::limits(c)).await {
                    Ok((down, _)) => {
                        let limit = lock(&self.inner.auto).effective_limit(down);
                        session.ratelimits.set_download_bps(limit_bps(limit));
                    }
                    Err(err) => tracing::warn!(error = %err, "could not read the saved download limit"),
                }
            }
            TorrentAutomationCommand::SetTempDownloadLimit(None) => {
                if !lock(&self.inner.auto).set_temp_limit(None) {
                    return;
                }
                let Some(session) = session else { return };
                match self.inner.db.run(|c| repo::limits(c)).await {
                    Ok((down, _)) => session.ratelimits.set_download_bps(limit_bps(down)),
                    Err(err) => tracing::warn!(error = %err, "could not restore the saved download limit"),
                }
            }
        }
    }

    /// The user paused, resumed or removed a download (`None`: all of them)
    /// by hand: automation lets go of it, and the saved hold follows.
    /// It left the engine.
    async fn gone(&self, id: usize) {
        let _one = self.inner.holding.lock().await;
        let held = lock(&self.inner.auto).gone(id);
        if held {
            self.save_hold().await;
        }
    }

    async fn let_go(&self, id: Option<usize>) {
        let all: Vec<usize> = self.running().as_ref().map(handles).unwrap_or_default().iter().map(|handle| handle.id()).collect();
        let _one = self.inner.holding.lock().await;
        let changed = {
            let mut hold = lock(&self.inner.auto);
            match id {
                Some(id) => hold.let_go(id),
                None => hold.let_go_all(&all),
            }
        };
        if changed {
            self.save_hold().await;
        }
    }

    /// Writes the held downloads next to the session; none = no file.
    async fn save_hold(&self) {
        let held = lock(&self.inner.auto).held();
        let path = self.inner.session_dir.join(HOLD_FILE);
        let saved = if held.is_empty() {
            match tokio::fs::remove_file(&path).await {
                Err(err) if err.kind() != std::io::ErrorKind::NotFound => Err(err),
                _ => Ok(()),
            }
        } else {
            match serde_json::to_vec(&held) {
                Ok(bytes) => tokio::fs::write(&path, bytes).await,
                Err(err) => Err(std::io::Error::other(err)),
            }
        };
        if let Err(err) = saved {
            tracing::warn!(error = %err, "could not save the downloads automation paused");
        }
    }

    /// The last run ended (crashed) while automation held downloads paused:
    /// resume those that are still paused. The user's own pauses stay.
    async fn resume_after_crash(&self, session: &Arc<Session>) {
        let Ok(bytes) = tokio::fs::read(self.inner.session_dir.join(HOLD_FILE)).await else { return };
        let saved: Vec<usize> = serde_json::from_slice(&bytes).unwrap_or_default();
        let all = handles(session);
        let states: Vec<(usize, bool)> = all.iter().map(|h| (h.id(), h.is_paused())).collect();
        let ids = {
            let mut hold = lock(&self.inner.auto);
            hold.adopt(&saved);
            hold.resume(&states)
        };
        for handle in all.iter().filter(|h| ids.contains(&h.id())) {
            if let Err(err) = session.unpause(handle).await {
                tracing::debug!(error = %err, "could not resume a download after a crash");
            }
        }
        tracing::info!(count = ids.len(), "resumed downloads automation had paused before a crash");
        self.save_hold().await;
    }

    fn requested(&self, source: DownloadSource, title: String) {
        let DownloadSource::Magnet(link) = source;
        if let Err(err) = magnet::parse_listed(&link).and_then(|link| self.begin(Source::Catalog(link), title.clone())) {
            // No preview id exists yet; `0` is never issued and only shows the error.
            self.confirm(InspectUpdate { id: 0, title, state: InspectState::failed(&err) });
        }
    }
}

/// What an engine start needs to know.
struct EngineStart<'a> {
    id: i64,
    name: String,
    repack: &'a Path,
    target: &'a Path,
    started_at: i64,
    runs_root: &'a Path,
    /// Folders and programs of the library's games; empty when not known.
    games: Vec<String>,
}

/// Makes the folder an install goes into. A `fresh` one (`is_fresh_target`,
/// asked before) is the user's to change from the start: what an administrator
/// then writes into it could otherwise be left to administrators alone
/// (`core::folder_rights`). A folder that holds files keeps its rights. That
/// the right could not be given never stops an install. Blocking.
fn make_target(target: &Path, fresh: bool) -> AppResult<()> {
    std::fs::create_dir_all(target)?;
    if fresh && let Err(err) = folder_rights::let_user_change(target) {
        tracing::warn!(error = %err, "the user got no right of their own on a new install folder; the install goes on");
    }
    Ok(())
}

/// Checks and starts the install engine through UAC (blocking until the
/// prompt is answered). The binary is held locked and checked from before
/// the prompt until Windows started it; the components are an allow-list
/// from the probe (run now when the dialog had none).
fn start_engine(start: &EngineStart<'_>, options: &InstallOptionsInput, probe: Option<ProbeReport>) -> AppResult<EngineRun> {
    let binary = LockedBinary::open(&sidecar::locate()?)?;
    let total = total_ram();
    let memory = match options.memory_limit_gb {
        Some(gb) => engine::chosen_memory_plan(gb, total)?,
        None => engine::memory_plan(total),
    };
    let components = match &options.components {
        Some(wanted) => {
            let probe = match probe {
                Some(probe) => probe,
                None => sidecar::probe(&binary, start.repack, start.target)?,
            };
            if !probe.supported {
                return Err(AppError::InvalidInput("Vanta kurulum motoru bu repack'i desteklemiyor".into()));
            }
            Some(engine::allowed_components(&probe, wanted)?)
        }
        None => None,
    };
    let fresh_target = installer::is_fresh_target(start.target);
    let mut kept = KeptEntries::default();
    if fresh_target {
        kept.places = start.games.iter().filter(|place| library_place(place).blocks(start.target)).cloned().collect();
    }
    let created = !start.target.exists();
    make_target(start.target, fresh_target)?;
    let dir = RunDir::create(start.runs_root, start.started_at)?;
    dir.write_meta(&RunMeta {
        completed_id: start.id,
        name: start.name.clone(),
        target: start.target.to_string_lossy().into_owned(),
        started_at: start.started_at,
        fresh_target,
    })?;
    let events = dir.events();
    let cancel = dir.cancel_file();
    let args = engine::engine_args(&EngineArgs {
        repack: start.repack,
        target: start.target,
        events_file: &events,
        cancel_file: &cancel,
        components: components.as_deref(),
        memory,
    })?;
    let priority = options.priority_mode.start_priority();
    match crate::core::elevate::spawn_elevated_engine(binary.path(), start.repack, &args, std::process::id(), priority) {
        Ok(process) => {
            // Started: the binary may change from now on, the run is the one checked.
            drop(binary);
            Ok(EngineRun { process, dir, fresh_target, kept })
        }
        Err(err) => {
            // Nothing ran: no folder of ours is left behind.
            dir.mark_ended();
            if created {
                drop(std::fs::remove_dir(start.target));
            }
            Err(err)
        }
    }
}

/// The plans of the last run back ("Kur ve unut"), their rows brought up
/// to date. Blocking (at launch).
fn restored_autopilot(db: &Db) -> AppResult<Autopilot> {
    let (rows, records) = db.run_blocking(|c| Ok((repo::list_plans(c)?, repo::list_completed(c)?)))?;
    let unexplained: HashSet<String> = rows.iter().filter(|row| autopilot::unexplained(row)).map(|row| row.info_hash.clone()).collect();
    let finished: Vec<autopilot::Finished> = records
        .into_iter()
        .map(|(id, r)| autopilot::Finished {
            completed_id: id,
            kind: if unexplained.contains(&r.info_hash) { kind_of(Path::new(&r.output_folder), &r.files) } else { None },
            info_hash: r.info_hash,
            name: r.name,
            total_bytes: r.total_bytes,
            completed_at: r.completed_at,
            installed_at: r.installed.map(|game| game.at),
        })
        .collect();
    let mut pilot = Autopilot::default();
    let writes = autopilot::restore(&mut pilot, rows, &finished);
    if !writes.is_empty() {
        db.run_blocking(|c| writes.iter().try_for_each(|(info_hash, row)| repo::set_plan_row(c, info_hash, *row)))?;
        tracing::info!(count = writes.len(), "install plans of the last run were brought up to date");
    }
    Ok(pilot)
}

/// A planned install ready to ask for UAC.
struct Prepared {
    repack: PathBuf,
    target: PathBuf,
    probe: ProbeReport,
}

/// What the files of a finished download are; `None` when its folder is not
/// there to read. Blocking.
fn kind_of(folder: &Path, files: &[CompletedFile]) -> Option<PayloadKind> {
    folder.is_dir().then(|| payload::detect(folder, files).kind)
}

/// Whether the torrent of `handle` is a film, told once: `None` also while its
/// files are not known (asked again then).
fn known_content(contents: &mut HashMap<usize, Option<Content>>, handle: &ManagedTorrent) -> Option<Content> {
    if let Some(content) = contents.get(&handle.id()) {
        return *content;
    }
    let content = payload::content_of_files(&torrent_files(handle, true).ok()?);
    contents.insert(handle.id(), content);
    content
}

/// Checks a planned install before the prompt: a repack the engine can
/// install with its default components (else the user installs it, or there is
/// nothing to install), a folder that may be used and is new or empty (an
/// install never goes over files that are there), room for the unpacked game.
/// The probe runs as the user. Blocking.
fn prepare_auto(record: &CompletedRecord, target: &str, forbidden: &Forbidden) -> Result<Prepared, Halt> {
    let folder = PathBuf::from(&record.output_folder);
    if !folder.is_dir() {
        return Err(Halt::Stop(AutoInstallStop::InstallFailed));
    }
    let found = payload::detect(&folder, &record.files);
    autopilot::installs_alone(found.kind)?;
    let setup = found.setup(&folder, None).map_err(probe_failed)?;
    let target = installer::check_new_target(target, forbidden).map_err(|_| Halt::Stop(AutoInstallStop::NoTarget))?;
    if installer::overlaps(&target, &folder) {
        return Err(Halt::Stop(AutoInstallStop::NoTarget));
    }
    if !installer::is_fresh_target(&target) {
        let holds_files = std::fs::read_dir(&target).is_ok_and(|mut entries| entries.next().is_some());
        return Err(Halt::Stop(if holds_files { AutoInstallStop::NotEmpty } else { AutoInstallStop::NoTarget }));
    }
    let repack = setup.setup.parent().map(Path::to_path_buf).unwrap_or(folder);
    let probe = LockedBinary::open(&sidecar::locate().map_err(probe_failed)?).and_then(|binary| sidecar::probe(&binary, &repack, &target));
    let mut probe = probe.map_err(probe_failed)?;
    if !probe.supported {
        return Err(Halt::Stop(AutoInstallStop::Unsupported));
    }
    if !probe.missing_archives.is_empty() {
        return Err(Halt::Stop(AutoInstallStop::MissingFiles));
    }
    room_for(probe.output_bytes, space::free_space(&target))?;
    probe.memory = engine::memory_advice(total_ram());
    Ok(Prepared { repack, target, probe })
}

/// Whether a game of `needed` bytes fits into `free` ones, by the engine's own
/// rule: it keeps [`ENGINE_MARGIN`] free and refuses after the prompt.
fn room_for(needed: Option<u64>, free: Option<u64>) -> Result<(), Halt> {
    let needed = needed.map(|bytes| bytes.saturating_add(ENGINE_MARGIN));
    match (needed, free) {
        (Some(needed), Some(free)) if free <= needed => Err(Halt::NoRoom(needed)),
        _ => Ok(()),
    }
}

fn probe_failed(err: AppError) -> Halt {
    tracing::warn!(error = %err, "the install engine could not look at a planned download");
    Halt::Stop(AutoInstallStop::InstallFailed)
}

/// Physical memory in bytes; `0` when it cannot be read.
fn total_ram() -> u64 {
    let Ok(mut system) = sysinfo::System::new() else { return 0 };
    system.refresh_memory_specifics(sysinfo::MemoryRefreshKind::nothing().with_ram());
    system.total_memory()
}

/// The torrent of a finished download once more. Only its hash was kept, so who
/// has it is found without a tracker.
fn same_torrent(info_hash: &str) -> AppResult<String> {
    magnet::parse(&format!("magnet:?xt=urn:btih:{info_hash}"))
}

/// Whether a process with this id runs now.
fn process_exists(pid: u32) -> bool {
    let Ok(mut system) = sysinfo::System::new() else { return false };
    let pid = sysinfo::Pid::from_u32(pid);
    system.refresh_processes_specifics(
        sysinfo::ProcessesToUpdate::Some(&[pid]),
        true,
        sysinfo::ProcessRefreshKind::nothing(),
    );
    system.process(pid).is_some()
}

async fn blocking<T: Send + 'static>(f: impl FnOnce() -> AppResult<T> + Send + 'static) -> AppResult<T> {
    tauri::async_runtime::spawn_blocking(f).await?
}

impl Supply for Torrents {
    fn of(&self, download: &DownloadRef) -> AppResult<Playable> {
        self.playable(download)
    }

    fn all(&self) -> AppResult<Listing> {
        self.listing()
    }

    fn arrival(&self, file: &FileRef) -> AppResult<Arrival> {
        let gone = || AppError::NotFound("İndirme".into());
        let Some((session, handle)) = self.in_engine(&file.info_hash) else {
            // Finished, and out of the engine: all of it is there, or it is no film any more.
            let finished = self.playable(&DownloadRef::Hash(file.info_hash.clone())).map_err(|err| match err {
                // The engine has not read its list yet, or could not take this one.
                AppError::NotFound(_) if self.may_come_back(&file.info_hash) => AppError::Conflict("İndirme listesi henüz hazır değil".into()),
                err => err,
            })?;
            let listed = finished.files.into_iter().find(|known| known.listed == file.listed);
            let known = listed.filter(|known| known.state == PlayFileState::Ready).ok_or_else(gone)?;
            return Ok(Arrival { path: known.path, bytes: known.bytes, whole: std::iter::once(0..known.bytes).collect(), speed: 0, limit: None, fetch: Fetch::Done });
        };
        let limit = session.ratelimits.get_config().download_bps.map(|limit| u64::from(limit.get()));
        let (bytes, whole) = ahead::whole_parts(session, &handle, &file.listed).ok_or_else(gone)?;
        let path = playable::place(handle.output_folder(), &file.listed).ok_or_else(gone)?;
        let speed = lock(&self.inner.meter).pace(handle.id());
        Ok(Arrival { path, bytes, whole: whole.unwrap_or_default(), speed, limit, fetch: self.fetch_of(&handle) })
    }

    fn want(&self, wish: Option<Wish>) {
        self.inner.ahead.send_if_modified(|now| {
            let new = *now != wish;
            *now = wish;
            new
        });
    }
}

/// How the session runs, with its state in `dir`.
fn session_options(dir: &Path, down: Option<u32>, up: Option<u32>) -> SessionOptions {
    SessionOptions {
        dht: Some(DhtSessionConfig {
            bootstrap_addrs: None,
            // A free port from Windows every time. Without this librqbit
            // insists on the last one (kept in `dht.json`) and does not start
            // at all while something else holds it.
            port: Some(0),
            persistence: Some(DhtPersistenceConfig {
                dump_interval: None,
                config_filename: Some(dir.join("dht.json")),
            }),
        }),
        persistence: Some(SessionPersistenceConfig::Json { folder: Some(dir.to_path_buf()) }),
        fastresume: true,
        // Outgoing connections only: no listening port, no UPnP, no LAN broadcast.
        listen: None,
        disable_local_service_discovery: true,
        ratelimits: LimitsConfig { download_bps: limit_bps(down), upload_bps: limit_bps(up) },
        client_name_and_version: Some(concat!("VantaDeck/", env!("CARGO_PKG_VERSION")).into()),
        ..SessionOptions::default()
    }
}

fn handles(session: &Arc<Session>) -> Vec<Arc<ManagedTorrent>> {
    session.with_torrents(|all| all.map(|(_, handle)| handle.clone()).collect())
}

fn name_of(handle: &ManagedTorrent) -> String {
    handle.name().unwrap_or_else(|| handle.info_hash().as_string())
}

/// Lets a download run. One that stopped with an error starts over the same
/// way — librqbit cannot pause it, only start it — by checking the files it
/// has first, so it goes on from what is really on the disk.
async fn start(session: &Arc<Session>, handle: &Arc<ManagedTorrent>) -> AppResult<()> {
    // The engine expects the metadata of a failed torrent and panics without it.
    if handle.metadata.load().is_none() {
        return Err(AppError::Remote("İndirmenin bilgileri henüz okunmadı".into()));
    }
    match session.unpause(handle).await {
        // The engine refuses one that runs already, e.g. since a session that has just started: nothing failed.
        Err(_) if matches!(handle.stats().state, TorrentStatsState::Live) => Ok(()),
        result => result.map_err(fixed_error("İndirme sürdürülemedi")),
    }
}

/// A download of the list.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Entry {
    /// A finished one, by its record.
    Record(i64),
    /// One in the engine, or saved for it.
    Torrent(usize),
}

struct ListedFolder {
    entry: Entry,
    info_hash: String,
    folder: PathBuf,
    /// Its files were deleted already: whatever is there now is not its own.
    wiped: bool,
}

/// The folders in which another download than `own` (`info_hash`) may have
/// files. A record of the same torrent beside the one in the engine is what a
/// crash between the two left behind, not another download.
fn folders_beside(listed: Vec<ListedFolder>, own: Entry, info_hash: &str) -> Vec<PathBuf> {
    let same = |other: &ListedFolder| {
        other.entry == own || matches!((own, other.entry), (Entry::Torrent(_), Entry::Record(_))) && other.info_hash.eq_ignore_ascii_case(info_hash)
    };
    listed.into_iter().filter(|other| !other.wiped && !same(other)).map(|other| other.folder).collect()
}

/// Whether the `files` of a download in `folder` may be deleted, and what the
/// folder holds: its drive is there, the library (`games`) plays nothing from
/// them, none of the `others` (folders of other downloads) has them too, no
/// other module (`holders`) uses one of them, and no installer there is open.
/// Blocking.
fn ensure_deletable(folder: &Path, files: &[CompletedFile], games: &[LibraryGame], others: &[PathBuf], holders: &HeldFolders) -> AppResult<()> {
    if !folder.is_dir() && !folder_move::drive_is_there(folder) {
        return Err(installer::drive_missing());
    }
    LibraryGames::of(games).ensure_none_in(folder, files, payload::detect(folder, files).kind)?;
    played::ensure_unshared(folder, files, others)?;
    // One beside a film is offered to nobody, but it may be open all the same.
    installer::ensure_closed(&installer::find_setups(folder))?;
    // Last: who uses them now can change any moment.
    played::ensure_unused(folder, files, &holders.current()?)
}

/// Deletes what `record` downloaded, if it may go ([`ensure_deletable`]).
/// Blocking.
fn delete_download(record: &CompletedRecord, games: &[LibraryGame], others: &[PathBuf], holders: &HeldFolders) -> AppResult<u64> {
    // They went once: what is in that folder now came from somewhere else.
    if record.setup_wiped {
        return Ok(0);
    }
    let folder = Path::new(&record.output_folder);
    ensure_deletable(folder, &record.files, games, others, holders)?;
    installer::delete_listed(folder, &record.files)
}

/// Takes torrent `id` out of the engine for good, then deletes `files` from
/// its `folder` (`None` = they stay). We delete them, not the engine: it goes
/// through links into other folders. The inner result is the deletion's.
async fn take_out(session: &Arc<Session>, id: usize, folder: PathBuf, files: Option<Vec<CompletedFile>>) -> AppResult<AppResult<u64>> {
    session.delete(TorrentIdOrHash::Id(id), false).await.map_err(fixed_error("İndirme kaldırılamadı"))?;
    Ok(match files {
        Some(files) => blocking(move || installer::delete_listed(&folder, &files)).await,
        None => Ok(0),
    })
}

/// Whether anything but the unfinished install lives in `target` now: a
/// download (`held`), or a game of the library (`games`: folders and programs).
fn occupied(target: &Path, held: Vec<Held>, games: Vec<String>) -> bool {
    let games = games.iter().map(|place| library_place(place));
    held.into_iter()
        // A finished download may not go with it either, not even one that is the folder itself.
        .map(|held| if held.hold == Hold::Own { Held { hold: Hold::Shared, ..held } } else { held })
        .chain(games)
        .any(|held| held.blocks(target))
}

/// `games` without the entries that pointed into `target` while it was still
/// empty: only what the unfinished install wrote is there for them. Once
/// anything else came in, the entry may have its game again and stays.
fn newer_places(target: &Path, mut games: Vec<String>, kept: &KeptEntries) -> Vec<String> {
    let known = games.iter().any(|place| kept.places.contains(place));
    if known && kept.ended_at.is_some_and(|ended| !installer::changed_since(target, ended)) {
        games.retain(|place| !kept.places.contains(place));
    }
    games
}

/// A folder or program of a library game, as [`occupied`] sees it.
fn library_place(place: &str) -> Held {
    Held { folder: PathBuf::from(place), hold: Hold::Shared }
}

/// Takes a finished download out of the engine; its files stay. The engine
/// made a file for everything in the torrent, also for what the user left
/// out: those go.
async fn leave_engine(session: &Arc<Session>, handle: &Arc<ManagedTorrent>) -> AppResult<()> {
    // Two names that differ only in case are one file on Windows.
    let chosen: HashSet<String> = torrent_files(handle, true)?.into_iter().map(|file| file.path.to_lowercase()).collect();
    let mut left_out = torrent_files(handle, false)?;
    left_out.retain(|file| !chosen.contains(&file.path.to_lowercase()));
    let folder = handle.output_folder().to_path_buf();
    session.delete(TorrentIdOrHash::Id(handle.id()), false).await.map_err(fixed_error("İndirme motoru dosyaları bırakamadı"))?;
    if !left_out.is_empty()
        && let Err(err) = blocking(move || installer::delete_listed(&folder, &left_out)).await
    {
        tracing::warn!(error = %err, "could not delete the empty files of a download that were not chosen");
    }
    Ok(())
}

/// Gives a saved download to the running engine under the id it always had.
async fn load(session: &Arc<Session>, dir: &Path, saved: &Saved) -> AppResult<()> {
    let checked = saved.clone();
    if blocking(move || Ok(checked.failure())).await? == DownloadFailure::DriveMissing {
        return Err(AppError::Conflict("İndirmenin diski takılı değil".into()));
    }
    let torrent = tokio::fs::read(saved::torrent_file(dir, &saved.info_hash)).await.map_err(fixed_error("İndirme yüklenemedi"))?;
    let options = AddTorrentOptions {
        output_folder: Some(saved.folder.to_string_lossy().into_owned()),
        // Its own folder, with what it downloaded so far.
        overwrite: true,
        only_files: saved.only_files.clone(),
        preferred_id: Some(saved.id),
        ..AddTorrentOptions::default()
    };
    match session.add_torrent(AddTorrent::from_bytes(torrent), Some(options)).await {
        Ok(AddTorrentResponse::Added(..)) => Ok(()),
        Ok(_) => Err(AppError::Conflict(ALREADY_ADDED.into())),
        Err(err) => Err(fixed_error("İndirme yüklenemedi")(err)),
    }
}

/// What "resume all" starts: what is paused and unfinished, and what failed.
fn resumes_with_all(state: &TorrentStatsState, paused: bool, finished: bool) -> bool {
    matches!(state, TorrentStatsState::Error) || (paused && !finished)
}

/// Whether "Pause all" has anything to do with it: librqbit answers a paused
/// download, and one that stopped with an error, with an error of its own.
fn pauses_with_all(state: &TorrentStatsState, paused: bool) -> bool {
    !paused && !matches!(state, TorrentStatsState::Paused | TorrentStatsState::Error)
}

/// What a bulk action answers after it has tried every download: `what` is
/// said of the `failed` ones.
fn all_done(failed: usize, code: &str, what: &str) -> AppResult<()> {
    if failed == 0 {
        return Ok(());
    }
    tracing::warn!(failed, code, "some downloads did not follow");
    Err(AppError::InvalidCoded { message: format!("{failed} {what}"), code: ErrorCode::with(code, "count", failed as u64) })
}

/// A picked `.torrent`: an absolute path to a file with that extension.
fn torrent_file_path(raw: &str) -> AppResult<PathBuf> {
    let path = PathBuf::from(raw.trim());
    let is_torrent = path.extension().is_some_and(|ext| ext.eq_ignore_ascii_case("torrent"));
    if !path.is_absolute() || !is_torrent {
        return Err(AppError::InvalidInput("Bir .torrent dosyası seçin".into()));
    }
    Ok(path)
}

async fn read_torrent_file(path: PathBuf) -> AppResult<Vec<u8>> {
    let meta = tokio::fs::metadata(&path).await.map_err(|_| AppError::NotFound(".torrent dosyası".into()))?;
    if !meta.is_file() {
        return Err(AppError::InvalidInput("Bir .torrent dosyası seçin".into()));
    }
    if meta.len() > MAX_TORRENT_BYTES as u64 {
        return Err(AppError::InvalidInput(".torrent dosyası 10 MB sınırını aşıyor".into()));
    }
    Ok(tokio::fs::read(&path).await?)
}

/// Checks every file path of a listed torrent and builds its preview.
/// `None`/`0` = unlimited; a limit above [`MAX_LIMIT_KBPS`] is refused.
fn checked_limit(kbps: Option<u32>) -> AppResult<Option<u32>> {
    match kbps {
        None | Some(0) => Ok(None),
        Some(k) if k > MAX_LIMIT_KBPS => {
            Err(AppError::InvalidInput(format!("Hız sınırı en fazla {} MB/sn olabilir", MAX_LIMIT_KBPS / 1024)))
        }
        Some(k) => Ok(Some(k)),
    }
}

/// A folder of the settings, checked when it is another one than `stored`: a
/// drive that is away stops no other setting from being saved. Blocking.
fn folder_setting(raw: Option<String>, stored: Option<&str>, forbidden: &Forbidden) -> AppResult<Option<String>> {
    match raw {
        Some(raw) if stored != Some(raw.as_str()) => Ok(Some(paths::check_destination(&raw, forbidden)?.to_string_lossy().into_owned())),
        kept => Ok(kept),
    }
}

/// KiB/s → the engine's bytes per second.
fn limit_bps(kbps: Option<u32>) -> Option<NonZeroU32> {
    kbps.and_then(|k| NonZeroU32::new(k.saturating_mul(1024)))
}

fn ready_from(listed: &ListOnlyResponse, destination: impl FnOnce(Option<Content>) -> AppResult<PathBuf>, kind: &'static str) -> AppResult<Ready> {
    let mut files = Vec::new();
    let mut file_indices = Vec::new();
    let mut padding_indices = Vec::new();
    for (index, details) in listed.info.iter_file_details().enumerate() {
        let attrs = details.attrs();
        if attrs.symlink {
            return Err(AppError::InvalidInput("Torrent sembolik bağlantı içeriyor, eklenmedi".into()));
        }
        if attrs.padding {
            padding_indices.push(index);
        } else {
            files.push((details.filename.to_vec(), details.len));
            file_indices.push(index);
        }
    }
    let parts: Vec<&Vec<String>> = files.iter().map(|(parts, _)| parts).collect();
    paths::check_file_paths(&parts)?;
    let info_hash = listed.info_hash.as_string();
    let name = listed.info.name().map(|n| n.into_owned()).unwrap_or_else(|| info_hash.clone());
    // By every file, not only by those the preview lists.
    let paths: Vec<(String, u64)> = files.iter().map(|(parts, len)| (parts.join("/"), *len)).collect();
    let content = content_of(paths.iter().map(|(path, len)| (path.as_str(), *len)));
    let preview = Preview {
        name,
        total_bytes: files.iter().map(|(_, len)| len).sum(),
        file_count: files.len(),
        files: paths.into_iter().take(PREVIEW_FILES).map(|(path, bytes)| PreviewFile { path, bytes }).collect(),
        content,
        destination: destination(content)?.to_string_lossy().into_owned(),
    };
    Ok(Ready { preview, torrent: listed.torrent_bytes.to_vec(), info_hash, file_indices, padding_indices, kind })
}

/// The piece map of an unfinished torrent, folded into `pieces::BINS` bins,
/// and the count of pieces it stands for (those of the chosen files).
fn piece_map(api: &Api, handle: &ManagedTorrent) -> (Vec<u8>, u32) {
    match api.api_dump_haves(TorrentIdOrHash::Id(handle.id())) {
        Ok((have, total)) => {
            let total = usize::try_from(total).unwrap_or(0);
            let here = |piece: usize| have.get(piece).is_some_and(|bit| *bit);
            let (map, count) = match chosen_pieces(handle, total) {
                Some(chosen) => (pieces::bins(chosen.len(), |i| chosen.get(i).is_some_and(|&piece| here(piece))), chosen.len()),
                None => (pieces::bins(total, here), total),
            };
            (map, u32::try_from(count).unwrap_or(u32::MAX))
        }
        // Still resolving or failed: no map yet.
        Err(_) => (Vec::new(), 0),
    }
}

/// The pieces of the files the user chose; `None` = the whole torrent.
fn chosen_pieces(handle: &ManagedTorrent, total: usize) -> Option<Vec<usize>> {
    let only = handle.only_files()?;
    handle
        .with_metadata(|meta| {
            let files = meta.file_infos.iter().enumerate();
            // Padding is in every selection, but it is no file of the user's.
            let ranges = files.filter(|(i, file)| only.contains(i) && !file.attrs.padding).map(|(_, file)| file.piece_range_usize());
            pieces::chosen(ranges, total)
        })
        .ok()
}

/// What a finished torrent downloaded: its files (padding and files left
/// out by the user's selection excluded), relative to its folder.
fn completed_record(handle: &ManagedTorrent, now: i64) -> AppResult<CompletedRecord> {
    let files = torrent_files(handle, true)?;
    Ok(CompletedRecord {
        info_hash: handle.info_hash().as_string(),
        name: name_of(handle),
        total_bytes: files.iter().map(|f| f.bytes).sum(),
        output_folder: handle.output_folder().to_string_lossy().into_owned(),
        files,
        completed_at: now,
        installed: None,
        engine_failed: None,
        setup_wiped: false,
    })
}

/// The files the user chose, and which of them are whole: all their pieces
/// were checked. While it is being checked itself nobody can tell.
fn playable_of(session: Arc<Session>, handle: &ManagedTorrent) -> AppResult<Playable> {
    let files = playable::files(handle.output_folder(), listed_of(session, handle, true)?)?;
    Ok(Playable { info_hash: handle.info_hash().as_string(), name: name_of(handle), shares_folder: false, files })
}

/// The films the user left out and the engine made files for all the same: a
/// piece they share with a chosen one was written into them. `None`: there are none.
fn left_behind(session: Arc<Session>, handle: &ManagedTorrent) -> Option<Playable> {
    let rest: Vec<Listed> = listed_of(session, handle, false).ok()?.into_iter().filter(|listed| listed.whole != Some(true)).collect();
    let files = playable::files(handle.output_folder(), rest).ok()?;
    Some(Playable { info_hash: handle.info_hash().as_string(), name: name_of(handle), shares_folder: false, files })
}

fn listed_of(session: Arc<Session>, handle: &ManagedTorrent, chosen: bool) -> AppResult<Vec<Listed>> {
    let have = Api::new(session, None).api_dump_haves(TorrentIdOrHash::Id(handle.id())).ok().map(|(have, _)| have);
    let only = handle.only_files();
    handle
        .with_metadata(|meta| {
            let files = meta.file_infos.iter().enumerate();
            let files = files.filter(|(index, file)| !file.attrs.padding && only.as_ref().is_none_or(|only| only.contains(index)) == chosen);
            files
                .map(|(_, file)| Listed {
                    file: CompletedFile { path: relative_path(&file.relative_filename), bytes: file.len },
                    whole: have.as_ref().map(|have| file.len > 0 && file.piece_range_usize().all(|piece| have.get(piece).is_some_and(|bit| *bit))),
                })
                .collect()
        })
        .map_err(|_| AppError::Remote("İndirmenin dosya listesi okunamadı".into()))
}

/// The files the user chose (`chosen`), or the ones left out; never padding.
fn torrent_files(handle: &ManagedTorrent, chosen: bool) -> AppResult<Vec<CompletedFile>> {
    let only = handle.only_files();
    handle
        .with_metadata(|meta| {
            meta.file_infos
                .iter()
                .enumerate()
                .filter(|(index, file)| !file.attrs.padding && only.as_ref().is_none_or(|o| o.contains(index)) == chosen)
                .map(|(_, file)| CompletedFile { path: relative_path(&file.relative_filename), bytes: file.len })
                .collect()
        })
        .map_err(|_| AppError::Remote("İndirmenin dosya listesi okunamadı".into()))
}

/// `a\b\c.bin` → `a/b/c.bin` (only plain parts are kept).
pub(super) fn relative_path(path: &Path) -> String {
    path.components()
        .filter_map(|c| match c {
            std::path::Component::Normal(part) => Some(part.to_string_lossy().into_owned()),
            _ => None,
        })
        .collect::<Vec<_>>()
        .join("/")
}

/// The `setup.exe` of a repack: the only kind the Vanta engine reads.
fn repack_setup(folder: &Path, files: &[CompletedFile]) -> AppResult<installer::SetupLocation> {
    let found = payload::detect(folder, files);
    if found.kind != PayloadKind::Repack {
        return Err(AppError::NotFound("Kurulum dosyası (setup.exe)".into()));
    }
    found.setup(folder, None)
}

/// The folder of a ready game that may be given a new place: a real one of its
/// own, holding neither a folder of all downloads (`shared`) nor another download.
fn ready_folder(record: &CompletedRecord, shared: &[PathBuf], others: &[PathBuf]) -> AppResult<PathBuf> {
    let stored = Path::new(&record.output_folder);
    let meta = std::fs::symlink_metadata(stored).map_err(|_| MoveError::SourceMissing)?;
    if is_link(&meta) {
        return Err(MoveError::SourceLink.into());
    }
    if payload::detect(stored, &record.files).kind != PayloadKind::Ready {
        return Err(AppError::InvalidInput("Bu indirme oynanmaya hazır bir oyun klasörü değil".into()));
    }
    let source = folder_move::resolved(stored)?;
    let holds_shared = shared.iter().map(|shared| Held { folder: shared.clone(), hold: Hold::Shared }).any(|shared| shared.blocks(&source));
    if source.file_name().is_none() || holds_shared || others.iter().any(|other| installer::overlaps(other, &source)) {
        return Err(MoveError::SourceShared.into());
    }
    Ok(source)
}

/// What becomes of a finished download when the library removed the game in `folder`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum GameGone {
    /// Nothing of it is left: its files went after the install, or the game was
    /// the download itself (put there by Vanta, or found there by a scan).
    Forget,
    /// Its files are still there: it can be installed again.
    Unmark,
}

/// [`game_gone`] as the disks tell it now. While the drive of the game's
/// `folder` is away, nothing says that the game is gone. Blocking.
fn after_removal(record: &CompletedRecord, folder: &str) -> Option<GameGone> {
    if !folder_move::drive_is_there(Path::new(folder)) {
        return None;
    }
    game_gone(record, folder, files_there(Path::new(&record.output_folder)))
}

/// `None`: the game in `folder` was neither installed from `record` nor the
/// download itself. `files_there`: the download's folder still holds something.
/// Blocking.
fn game_gone(record: &CompletedRecord, folder: &str, files_there: bool) -> Option<GameGone> {
    if !record.installed.as_ref().is_some_and(|game| same_folder(&game.folder, folder)) {
        // Never installed, but its folder went with the game's.
        let download = Held { folder: PathBuf::from(&record.output_folder), hold: Hold::Shared };
        return (record.installed.is_none() && !files_there && download.blocks(Path::new(folder))).then_some(GameGone::Forget);
    }
    Some(if in_place(record) || record.setup_wiped || !files_there { GameGone::Forget } else { GameGone::Unmark })
}

/// Whether a finished download's files may still be there, as far as anyone
/// can tell: on an unplugged drive they may be. A folder that Windows kept
/// after everything in it was deleted is no file.
fn files_there(output: &Path) -> bool {
    if output.is_dir() { holds_something(output) } else { !folder_move::drive_is_there(output) }
}

/// Whether the game installed from `record` is still to be added to the
/// library: its folder is there (or on a drive that is away), and no library
/// game is in it. One further down counts only when the folder is the game's
/// own by its name, or the library's game is called like it; else it may be
/// another game in a shared folder. The same rule as `gameIn` in
/// `library-game.ts`, whose text says what will happen. Blocking.
fn awaits_library(record: &CompletedRecord, games: &[LibraryGame]) -> bool {
    let Some(game) = &record.installed else { return false };
    let folder = Path::new(&game.folder);
    let title = installer::suggested_name(&record.name);
    let own = folder.file_name().is_some_and(|name| named_alike(&name.to_string_lossy(), &title));
    let alike: Vec<LibraryGame> = games.iter().filter(|game| own || named_alike(&game.title, &title)).cloned().collect();
    let there = folder.is_dir() || !folder_move::drive_is_there(folder);
    there && !LibraryGames::of(games).installed_in(folder, false) && !LibraryGames::of(&alike).installed_in(folder, true)
}

/// What `Torrents::wipe_setup` did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Wiped {
    /// The bytes freed.
    Gone(u64),
    /// Skipped: the game lives there, or beside it.
    Kept,
    /// The files are not the ones the game was installed from.
    Replaced,
}

/// The work of `Torrents::check_installed`. A folder that is gone (its drive
/// was taken out) or empty is an error: nothing was looked at, and the setup
/// files must stay. Blocking.
fn look_at_installed(target: &Path, progress: impl FnMut(&VerifyProgress)) -> AppResult<(u32, bool)> {
    if std::fs::read_dir(target)?.next().transpose()?.is_none() {
        return Err(AppError::NotFound("Kurulu oyun".into()));
    }
    let manifests = installer::installed_manifests(target);
    if manifests.is_empty() {
        return Ok((0, false));
    }
    let report = installer::verify(target, &manifests, &[], progress)?;
    let problems = report.corrupt.saturating_add(report.missing).saturating_add(report.rejected);
    // A list with nothing readable in it vouches for nothing.
    Ok((problems, problems > 0 || report.ok > 0))
}

/// Why the downloaded files of an install stay after its check: `problems`
/// files are not whole, or nothing could check some (`unchecked`). `None` =
/// they may go: the same rule as a chain's (`Autopilot::library_done`).
fn wipe_verdict(problems: u32, unchecked: bool) -> Option<SetupFate> {
    if problems > 0 { Some(SetupFate::Damaged) } else { unchecked.then_some(SetupFate::Unchecked) }
}

/// Whether nothing of `record` is left to do: the files it downloaded were
/// deleted after the install, and the game is there and in the library. Blocking.
fn settled(record: &CompletedRecord, games: &[LibraryGame]) -> bool {
    record.setup_wiped && record.installed.as_ref().is_some_and(|game| Path::new(&game.folder).is_dir()) && !awaits_library(record, games)
}

/// Whether the game the library named for an install is in it still: the user
/// may have taken it out since.
fn still_there(id: &str, games: &[LibraryGame]) -> bool {
    games.iter().any(|game| game.id == id && !game.aside)
}

/// The finished downloads whose files lie in `folder`.
fn records_in(listed: &[ListedFolder], folder: &Path) -> Vec<i64> {
    let place = played::parts(folder);
    let inside = listed.iter().filter(|listed| played::parts(&listed.folder).starts_with(&place));
    inside.filter_map(|listed| if let Entry::Record(id) = listed.entry { Some(id) } else { None }).collect()
}

/// The finished downloads in `folder` whose record names it another way
/// (through a junction): that name, and the place below `folder`. Read before
/// the move, afterwards it leads nowhere. Blocking.
fn other_spellings(listed: &[ListedFolder], folder: &Path) -> Vec<(PathBuf, PathBuf)> {
    let records = listed.iter().filter(|listed| matches!(listed.entry, Entry::Record(_)));
    let below = records.filter_map(|listed| Some((listed.folder.clone(), folder_move::resolved_or_gone(&listed.folder).strip_prefix(folder).ok()?.to_path_buf())));
    below.filter(|(stored, _)| paths::relocated(&stored.to_string_lossy(), folder, folder).is_none()).collect()
}

/// Whether both lie on one drive or network share, as written.
fn same_drive(a: &Path, b: &Path) -> bool {
    let drive = |path: &Path| path.components().next().map(|c| c.as_os_str().to_string_lossy().to_lowercase());
    drive(a) == drive(b)
}

/// Its library answer comes once it is asked.
fn placed_game(folder: &Path, leftover: Option<&Path>) -> PlacedGame {
    PlacedGame {
        folder: folder.to_string_lossy().into_owned(),
        leftover: leftover.map(|dir| dir.to_string_lossy().into_owned()),
        library: InstallLibraryOutcome::Pick,
        game_id: None,
    }
}

/// The download's folder is the game's own (`repo::set_in_place`).
fn in_place(record: &CompletedRecord) -> bool {
    record.installed.as_ref().is_some_and(|game| same_folder(&game.folder, &record.output_folder))
}

/// The engine's torrents (id, info hash, folder) that are `record`'s own
/// download: its info hash *and* its folder. The same torrent added again
/// later always gets a new folder of its own (`paths::unique_folder`), so a
/// download that runs now is never taken for an old record's.
fn record_downloads(record: &CompletedRecord, torrents: &[(usize, String, PathBuf)]) -> Vec<usize> {
    torrents
        .iter()
        .filter(|(_, hash, folder)| {
            hash.eq_ignore_ascii_case(&record.info_hash) && same_folder(&folder.to_string_lossy(), &record.output_folder)
        })
        .map(|(id, ..)| *id)
        .collect()
}

/// A record as the list shows it, with whether its folder is there and what
/// was found in it (its chain and `holds_game` are the caller's to fill in).
fn describe(id: i64, record: &CompletedRecord, present: bool, found: &payload::Payload) -> CompletedDownload {
    let folder = PathBuf::from(&record.output_folder);
    CompletedDownload {
        id,
        name: record.name.clone(),
        total_bytes: record.total_bytes,
        folder: record.output_folder.clone(),
        file_count: record.files.len(),
        completed_at: record.completed_at,
        present,
        kind: found.kind,
        packed: payload::came_packed(&record.files),
        setups: found
            .setups
            .iter()
            .map(|setup| SetupInfo {
                relative_path: setup.relative_to(&folder),
                has_md5: !setup.manifests.is_empty(),
                inno: setup.inno,
                bytes: setup.bytes,
            })
            .collect(),
        // A film's name is no release name of a game: nothing is cut off it.
        suggested_name: match found.kind {
            PayloadKind::Video | PayloadKind::Disc => record.name.clone(),
            _ => installer::suggested_name(&record.name),
        },
        in_place: in_place(record),
        holds_game: false,
        // Uninstalled (or its drive is gone): it can be installed again.
        installed: record.installed.clone().filter(|game| Path::new(&game.folder).is_dir()),
        engine_failed: record.engine_failed.as_deref() == Some(sidecar::PINNED_SHA256),
        auto_install: None,
        setup_wiped: record.setup_wiped,
    }
}

/// Every install snapshot: to the windows and to the taskbar button. A
/// running one reaches the windows shown; every window gets a new phase, and
/// one running snapshot per [`SHOWN_FOR`] at most. The first snapshot of a
/// run that is over ([`first_end`]) is also written into the download's record
/// ([`record_end`]), and only then the service goes on with it
/// (`Torrents::run_ended`): a later one of the same run (its left files
/// removed, the library's answer) starts nothing again.
fn install_emitter(app: AppHandle, db: Db, taskbar: Arc<Feed>, viewers: Arc<Viewers>) -> impl Fn(&InstallProgress) + Send + Sync + 'static {
    // The last snapshot every window got: its run, phase and when.
    let to_all: Mutex<Option<(u64, InstallPhase, Instant)>> = Mutex::new(None);
    let ended: Mutex<Option<u64>> = Mutex::new(None);
    move |progress| {
        let everyone = {
            let (mut last, now) = (lock(&to_all), Instant::now());
            let due = to_every_window(last.as_ref(), progress, now);
            if due {
                *last = Some((progress.run_id, progress.phase, now));
            }
            due
        };
        // Not known yet which windows are shown: every window.
        let shown = if everyone { None } else { viewers.known(&app) };
        let sent = match shown {
            Some(shown) => shown.iter().try_for_each(|label| app.emit_to(label.as_str(), install_run::INSTALL_EVENT, progress)),
            None => app.emit(install_run::INSTALL_EVENT, progress),
        };
        if let Err(err) = sent {
            tracing::warn!(error = %err, "could not emit install-progress");
        }
        taskbar.install(progress);
        if !first_end(&mut lock(&ended), progress) {
            return;
        }
        // Called with the run's lock held: the rest goes on elsewhere, in this order.
        let (app, db, progress) = (app.clone(), db.clone(), progress.clone());
        tauri::async_runtime::spawn(async move {
            let ended = progress.clone();
            let recorded = db.run(move |c| record_end(c, &ended, unix_now())).await.unwrap_or_else(|err| {
                tracing::warn!(error = %err, "could not record how an install ended");
                false
            });
            let torrents = app.try_state::<Torrents>().map(|state| state.inner().clone());
            let Some(torrents) = torrents else { return };
            if recorded {
                torrents.publish_completed().await;
            }
            torrents.run_ended(progress).await;
        });
    }
}

/// Whether this is the first snapshot of a run that is over; `last` = the last
/// run it was so for.
fn first_end(last: &mut Option<u64>, progress: &InstallProgress) -> bool {
    if progress.phase == InstallPhase::Running || *last == Some(progress.run_id) {
        return false;
    }
    *last = Some(progress.run_id);
    true
}

/// Writes how a run ended into its download's record: a finished one, or an
/// archive the engine cannot unpack. `false` = there is nothing to write.
fn record_end(c: &rusqlite::Connection, progress: &InstallProgress, at: i64) -> AppResult<bool> {
    let id = progress.completed_id;
    match progress.phase {
        InstallPhase::Completed => {
            if progress.engine == InstallEngine::Arc {
                repo::set_engine_failed(c, id, None)?;
            }
            repo::set_installed(c, id, &progress.target, at)?;
        }
        InstallPhase::Failed if progress.report.as_ref().is_some_and(|r| r.unpack_failure.is_some()) => {
            repo::set_engine_failed(c, id, Some(sidecar::PINNED_SHA256))?;
        }
        _ => return Ok(false),
    }
    Ok(true)
}

/// Whether an install snapshot goes to every window, also those nobody sees:
/// a new run or phase, anything but a running one, and a running one once
/// [`SHOWN_FOR`] passed since the last that did.
fn to_every_window(last: Option<&(u64, InstallPhase, Instant)>, progress: &InstallProgress, now: Instant) -> bool {
    last.is_none_or(|(run, phase, at)| {
        *run != progress.run_id || *phase != progress.phase || progress.phase != InstallPhase::Running || now.saturating_duration_since(*at) >= SHOWN_FOR
    })
}

/// Sends a verification's progress as [`VERIFY_EVENT`], at most every
/// 250 ms (and always the last step).
fn verify_emitter(app: AppHandle, id: i64) -> impl FnMut(&VerifyProgress) + Send + 'static {
    let mut last: Option<std::time::Instant> = None;
    move |progress| {
        let done = progress.files_done == progress.files_total;
        if done || last.is_none_or(|at| at.elapsed() >= Duration::from_millis(250)) {
            last = Some(std::time::Instant::now());
            let update = VerifyUpdate { completed_id: id, progress: progress.clone() };
            if let Err(err) = app.emit(VERIFY_EVENT, update) {
                tracing::debug!(error = %err, "could not emit install-verify");
            }
        }
    }
}

/// Its row (`waiting`, `content` and the plan are the caller's to fill in) and, while it downloads, what comes in.
fn row_of(api: &Api, handle: &ManagedTorrent) -> (TorrentRow, Option<Flow>) {
    let stats = handle.stats();
    let speed = |mib: f64| (mib * BYTES_PER_MIB).max(0.0).round() as u64;
    let (download_speed, upload_speed) =
        stats.live.as_ref().map_or((0, 0), |l| (speed(l.download_speed.mbps), speed(l.upload_speed.mbps)));
    let status = status_of(&stats.state, stats.finished);
    let (fetched, checked) = stats.live.as_ref().map_or((0, 0), |l| (l.snapshot.fetched_bytes, l.snapshot.downloaded_and_checked_bytes));
    let (pieces, piece_count) = if stats.finished { (Vec::new(), 0) } else { piece_map(api, handle) };
    let flow = stats.live.as_ref().filter(|_| status == TorrentStatus::Downloading).map(|live| Flow {
        id: handle.id(),
        fetched,
        connected: live.snapshot.peer_stats.live,
        complete: live.snapshot.peer_stats.live_seeders,
    });
    let row = TorrentRow {
        id: handle.id(),
        name: name_of(handle),
        folder: handle.output_folder().to_string_lossy().into_owned(),
        status,
        progress_bytes: shown_progress(stats.progress_bytes, stats.total_bytes, fetched, checked),
        total_bytes: stats.total_bytes,
        progress_known: true,
        download_speed,
        upload_speed,
        uploaded_bytes: stats.uploaded_bytes,
        eta_secs: eta(status, stats.total_bytes.saturating_sub(stats.progress_bytes), download_speed),
        waiting: None,
        pieces,
        piece_count,
        error: stats.error.as_deref().map(failure_of),
        content: None,
        install_plan: None,
    };
    (row, flow)
}

/// Reads only whether the drive was full from the engine's error text: the
/// Windows codes `ERROR_DISK_FULL` and `ERROR_HANDLE_DISK_FULL`.
fn failure_of(text: &str) -> DownloadFailure {
    if ["(os error 112)", "(os error 39)"].iter().any(|code| text.contains(code)) {
        DownloadFailure::DiskFull
    } else {
        DownloadFailure::Other
    }
}

/// Bytes shown as downloaded. librqbit's `progress_bytes` counts only pieces
/// that are complete and passed their hash check, so on a big torrent with big
/// pieces it sits at `0 B` for many seconds while the speed graph already
/// shows megabytes per second. What was received (`fetched`) beyond what was
/// verified (`checked`, both since this torrent went live) is data in flight;
/// it is added, but never up to the total before the torrent is finished.
fn shown_progress(verified: u64, total: u64, fetched: u64, checked: u64) -> u64 {
    let in_flight = fetched.saturating_sub(checked);
    let ceiling = total.saturating_sub(1).max(verified);
    verified.saturating_add(in_flight).min(ceiling)
}

fn status_of(state: &TorrentStatsState, finished: bool) -> TorrentStatus {
    match (state, finished) {
        (TorrentStatsState::Initializing { .. }, _) => TorrentStatus::Checking,
        (TorrentStatsState::Live, false) => TorrentStatus::Downloading,
        (TorrentStatsState::Live, true) => TorrentStatus::Seeding,
        (TorrentStatsState::Paused, false) => TorrentStatus::Paused,
        (TorrentStatsState::Paused, true) => TorrentStatus::Completed,
        (TorrentStatsState::Error, _) => TorrentStatus::Error,
    }
}

/// Whether the sleep asked for "when all are done" waits for this download.
/// One the user paused, one that failed (or never entered the engine) and one
/// stuck for long (`stall`, not `running`) comes no further by itself; one
/// automation paused goes on after the game.
fn still_coming(status: TorrentStatus, paused_by_automation: bool, running: bool) -> bool {
    match status {
        TorrentStatus::Downloading => running,
        TorrentStatus::Paused => paused_by_automation,
        TorrentStatus::Error => false,
        // Checking its files, or complete and about to leave the engine for its install.
        TorrentStatus::Checking | TorrentStatus::Seeding | TorrentStatus::Completed => true,
    }
}

fn phase_of(status: TorrentStatus) -> Phase {
    match status {
        TorrentStatus::Downloading => Phase::Downloading,
        TorrentStatus::Checking => Phase::Checking,
        TorrentStatus::Paused => Phase::Paused,
        TorrentStatus::Seeding | TorrentStatus::Completed => Phase::Done,
        TorrentStatus::Error => Phase::Failed,
    }
}

fn eta(status: TorrentStatus, left: u64, bytes_per_sec: u64) -> Option<u64> {
    (status == TorrentStatus::Downloading && bytes_per_sec > 0 && left > 0).then(|| left.div_ceil(bytes_per_sec))
}

#[cfg(test)]
mod tests {
    use super::super::model::Installed;
    use super::*;

    /// A session that talks to nobody.
    fn offline() -> SessionOptions {
        SessionOptions {
            dht: None,
            persistence: None,
            listen: None,
            disable_trackers: true,
            disable_local_service_discovery: true,
            ..SessionOptions::default()
        }
    }

    /// No module uses any folder.
    fn nobody() -> HeldFolders {
        HeldFolders::default()
    }

    /// A finished download in `folder` with `files` on the disk.
    fn downloaded(folder: &Path, files: &[&str]) -> AppResult<CompletedRecord> {
        for file in files {
            std::fs::write(folder.join(file), b"data")?;
        }
        Ok(CompletedRecord {
            info_hash: "aa".into(),
            name: "Game".into(),
            total_bytes: 0,
            output_folder: folder.to_string_lossy().into_owned(),
            files: files.iter().map(|file| CompletedFile { path: (*file).into(), bytes: 4 }).collect(),
            completed_at: 1,
            installed: None,
            engine_failed: None,
            setup_wiped: false,
        })
    }

    #[test]
    fn a_download_named_through_a_link_is_found_in_the_moved_folder() -> AppResult<()> {
        let base = folder_move::resolved(&crate::core::test_support::scratch("film-spelling")?)?;
        let (real, link) = (base.join("real"), base.join("link"));
        std::fs::create_dir_all(real.join("Show").join("S01"))?;
        crate::core::test_support::junction(&link, &real)?;
        let record = |id, folder: PathBuf| ListedFolder { entry: Entry::Record(id), info_hash: "aa".into(), folder, wiped: false };
        let listed = [record(1, real.join("Show")), record(2, link.join("Show")), record(3, link.join("Show").join("S01")), record(4, base.join("Other"))];
        let source = real.join("Show");
        assert_eq!(records_in(&listed, &source), [1, 2, 3]);
        assert_eq!(other_spellings(&listed, &source), [(link.join("Show"), PathBuf::new()), (link.join("Show").join("S01"), PathBuf::from("S01"))]);
        std::fs::remove_dir(&link)?;
        std::fs::remove_dir_all(&base)?;
        Ok(())
    }

    #[test]
    fn one_drive_or_share_is_told_by_its_name() {
        assert!(same_drive(Path::new(r"D:\A"), Path::new(r"d:\B\C")));
        assert!(same_drive(Path::new(r"\\nas\media\A"), Path::new(r"\\NAS\media\B")));
        assert!(!same_drive(Path::new(r"D:\A"), Path::new(r"\\nas\media\A")));
        assert!(!same_drive(Path::new(r"\\nas\other\A"), Path::new(r"\\nas\media\A")));
    }

    #[test]
    fn a_folder_that_is_away_is_kept_but_not_chosen() {
        let (away, nothing) = (r"Q:\vanta-no-such-drive\Filmler", Forbidden { trees: vec![], exactly: vec![] });
        assert!(matches!(folder_setting(Some(away.into()), Some(away), &nothing), Ok(Some(kept)) if kept == away));
        assert!(folder_setting(Some(away.into()), None, &nothing).is_err());
        assert!(folder_setting(Some(away.into()), Some(r"D:\Filmler"), &nothing).is_err());
        assert!(matches!(folder_setting(None, Some(away), &nothing), Ok(None)), "back to the default");
    }

    #[test]
    fn a_finished_download_is_asked_for_again_by_its_hash() -> AppResult<()> {
        let hash = "0123456789abcdef0123456789abcdef01234567";
        assert!(same_torrent(hash)?.contains(hash));
        assert!(same_torrent("not a hash").is_err());
        Ok(())
    }

    #[test]
    fn nothing_is_deleted_under_an_installer_that_is_still_open() -> AppResult<()> {
        use std::process::{Command, Stdio};
        let dir = crate::core::test_support::scratch("delete-open-setup")?;
        let record = downloaded(&dir, &["fg-01.bin", "setup.exe", "fg-02.bin"])?;
        // A program that waits for its input stands in for the installer.
        let system = std::env::var_os("SystemRoot").map(PathBuf::from).ok_or_else(|| AppError::NotFound("SystemRoot".into()))?;
        std::fs::copy(system.join("System32").join("cmd.exe"), dir.join("setup.exe"))?;
        let mut open = Command::new(dir.join("setup.exe")).arg("/D").stdin(Stdio::piped()).stdout(Stdio::null()).stderr(Stdio::null()).spawn()?;
        let answer = delete_download(&record, &[], &[], &nobody());
        let left = ["fg-01.bin", "setup.exe", "fg-02.bin"].map(|name| dir.join(name).exists());
        // It ends with its input.
        drop(open.stdin.take());
        open.wait()?;
        assert_eq!(answer.err().and_then(|err| err.code()).map(|code| code.code).as_deref(), Some("torrent.setupOpen"));
        assert_eq!(left, [true; 3]);

        assert!(delete_download(&record, &[], &[], &nobody())? > 0, "closed: they go");
        assert!(!dir.exists());
        Ok(())
    }

    #[test]
    fn deleting_a_download_never_takes_a_game_the_library_plays_from_it() -> AppResult<()> {
        let dir = crate::core::test_support::scratch("delete-played")?;
        let in_library = |folder: &Path| {
            let text = |path: &Path| path.to_string_lossy().into_owned();
            [LibraryGame { id: "h".into(), title: "Hades".into(), folder: text(folder), program: text(&folder.join("Hades.exe")), aside: false }]
        };
        let ready = dir.join("ready");
        std::fs::create_dir(&ready)?;
        let record = downloaded(&ready, &["Hades.exe", "a.pak"])?;
        let refused = delete_download(&record, &in_library(&ready), &[], &nobody()).err().and_then(|err| err.code()).map(|code| code.code);
        assert_eq!(refused.as_deref(), Some("torrent.holdsGame"));
        assert!(ready.join("Hades.exe").exists() && ready.join("a.pak").exists(), "untouched");
        assert_eq!(delete_download(&record, &[], &[], &nobody())?, 8, "taken out of the library: it may go");

        // A repack whose game was installed below its setup files: only those go.
        let (repack, game) = (dir.join("repack"), dir.join("repack").join("Game"));
        std::fs::create_dir_all(game.join("Saves"))?;
        std::fs::write(game.join("Hades.exe"), b"the game")?;
        let record = downloaded(&repack, &["setup.exe", "fg-01.bin"])?;
        assert_eq!(delete_download(&record, &in_library(&game), &[], &nobody())?, 8);
        assert!(!repack.join("setup.exe").exists() && game.join("Hades.exe").exists());
        assert!(game.join("Saves").is_dir(), "an empty folder of the game stays");
        std::fs::remove_dir_all(dir)?;
        Ok(())
    }

    #[test]
    fn nothing_is_deleted_while_another_module_uses_a_file_of_it() -> AppResult<()> {
        let dir = crate::core::test_support::scratch("delete-in-use")?;
        let record = downloaded(&dir, &["E01.mkv", "E02.mkv"])?;
        let there = || ["E01.mkv", "E02.mkv"].map(|name| dir.join(name).exists());
        let code = |answer: AppResult<u64>| answer.err().and_then(|err| err.code()).map(|code| code.code);

        let (holders, in_use) = (nobody(), Arc::new(AtomicBool::new(true)));
        let (used, still) = (dir.join("E02.mkv"), in_use.clone());
        holders.watch(move || Ok(still.load(Ordering::SeqCst).then(|| Held { folder: used.clone(), hold: Hold::InUse(Holder::Saves) }).into_iter().collect()));
        assert_eq!(code(delete_download(&record, &[], &[], &holders)).as_deref(), Some("torrent.inUseSaves"));
        assert_eq!(there(), [true; 2], "not even the file nobody uses");

        let unknown = nobody();
        unknown.watch(|| Err(AppError::NotFound("x".into())));
        assert!(delete_download(&record, &[], &[], &unknown).is_err(), "a module that cannot tell: nothing goes");
        assert_eq!(there(), [true; 2]);

        in_use.store(false, Ordering::SeqCst);
        assert_eq!(delete_download(&record, &[], &[], &holders)?, 8);
        assert!(!dir.exists());
        Ok(())
    }

    /// Two entries of the list with one folder: an older version gave a folder
    /// out again after it was deleted by hand.
    #[test]
    fn a_folder_another_download_uses_too_is_not_deleted() -> AppResult<()> {
        let dir = crate::core::test_support::scratch("delete-shared")?;
        let record = downloaded(&dir, &["setup.exe"])?;
        let listed = |entry: Entry, hash: &str, wiped: bool| ListedFolder { entry, info_hash: hash.into(), folder: dir.clone(), wiped };
        let beside = |other: ListedFolder| folders_beside(vec![listed(Entry::Record(1), "aa", false), other], Entry::Record(1), "aa");
        for other in [listed(Entry::Record(2), "bb", false), listed(Entry::Torrent(0), "bb", false), listed(Entry::Torrent(0), "AA", false)] {
            let refused = delete_download(&record, &[], &beside(other), &nobody()).err().and_then(|err| err.code()).map(|code| code.code);
            assert_eq!(refused.as_deref(), Some("torrent.sharedFolder"));
        }
        assert!(dir.join("setup.exe").exists());
        assert!(beside(listed(Entry::Record(2), "bb", true)).is_empty(), "its files went after the install");
        let left_by_a_crash = vec![listed(Entry::Torrent(0), "aa", false), listed(Entry::Record(1), "AA", false)];
        assert!(folders_beside(left_by_a_crash, Entry::Torrent(0), "aa").is_empty(), "the record of the torrent itself");
        // The first one's files are gone for good: these are the other's.
        assert_eq!(delete_download(&CompletedRecord { setup_wiped: true, ..record.clone() }, &[], &[], &nobody())?, 0);
        assert!(dir.join("setup.exe").exists());
        assert_eq!(delete_download(&record, &[], &beside(listed(Entry::Record(2), "bb", true)), &nobody())?, 4);
        assert!(!dir.exists());
        Ok(())
    }

    #[test]
    fn setup_files_on_a_drive_that_is_away_are_not_called_deleted() -> AppResult<()> {
        let dir = crate::core::test_support::scratch("delete-away")?;
        let record = downloaded(&dir, &["setup.exe"])?;
        if let Some(drive) = crate::core::test_support::drive_away() {
            let away = CompletedRecord { output_folder: drive.join("Downloads").join("Hades").to_string_lossy().into_owned(), ..record };
            let refused = delete_download(&away, &[], &[], &nobody()).err().and_then(|err| err.code()).map(|code| code.code);
            assert_eq!(refused.as_deref(), Some("torrent.driveMissing"));
        }
        std::fs::remove_dir_all(dir)?;
        Ok(())
    }

    #[test]
    fn only_a_fresh_install_folder_becomes_the_user_s_to_change() -> AppResult<()> {
        use crate::core::test_support::{OldStyleDrive, rights_of};
        let drive = OldStyleDrive::new("install-rights")?;
        let make = |target: &Path| make_target(target, installer::is_fresh_target(target));
        let used = drive.path().join("Used");
        std::fs::create_dir_all(used.join("saves"))?;
        let before = rights_of(&used)?;
        make(&used)?;
        assert_eq!(rights_of(&used)?, before, "a folder that holds something keeps its rights");

        // Not there yet (its parent neither), and there but empty.
        let new = drive.path().join("Games").join("Hades");
        let empty = drive.path().join("Empty");
        std::fs::create_dir(&empty)?;
        for target in [&new, &empty] {
            make(target)?;
            let rights = rights_of(target)?;
            assert_eq!(rights.len(), before.len() + 1, "one more entry, nothing taken away: {rights:?}");
            std::fs::write(target.join("hades.exe"), b"game")?;
            std::fs::remove_file(target.join("hades.exe"))?;
        }
        assert_eq!(rights_of(&drive.path().join("Games"))?, before, "the folder around it keeps its rights");
        Ok(())
    }

    #[test]
    fn an_unfinished_install_is_not_cleaned_where_something_else_lives_now() {
        let target = Path::new(r"Q:\Games\Hades");
        let held = |folder: &str, hold: Hold| vec![Held { folder: PathBuf::from(folder), hold }];
        assert!(occupied(target, held(r"q:\games\hades", Hold::Own), Vec::new()), "a finished download took the folder");
        assert!(occupied(target, held(r"Q:\Games\Hades\repack", Hold::Own), Vec::new()));
        assert!(occupied(target, held(r"Q:\Games\Hades\new", Hold::InUse(Holder::Download)), Vec::new()), "a download runs in it");
        assert!(occupied(target, held(r"Q:\Games\Hades", Hold::Shared), Vec::new()), "downloads go there now");
        assert!(occupied(target, held(r"Q:\Games\Hades\saves", Hold::InUse(Holder::Saves)), Vec::new()), "saves in it are being backed up");
        assert!(occupied(target, Vec::new(), vec![r"Q:\Games\HADES\bin\hades.exe".into()]), "a game of the library");
        assert!(!occupied(target, held(r"Q:\Games", Hold::Shared), vec![r"Q:\Games\Hades II".into(), String::new()]));
        assert!(!occupied(target, held(r"Q:\Downloads\Hades", Hold::Own), Vec::new()), "the download it came from");
    }

    #[test]
    fn an_entry_kept_of_a_removed_game_does_not_stop_the_clean_up_of_its_reinstall() -> AppResult<()> {
        let dir = crate::core::test_support::scratch("clean-kept-entry")?;
        let target = dir.join("Hades");
        let text = |path: &Path| path.to_string_lossy().into_owned();
        let places = |of: &Path| vec![text(of), text(&of.join("x64").join("hades.exe"))];
        std::fs::create_dir_all(target.join("x64"))?;
        std::fs::write(target.join("x64").join("hades.exe"), b"half")?;
        std::thread::sleep(Duration::from_millis(50));
        let kept = KeptEntries { places: places(&target), ended_at: Some(SystemTime::now()) };
        let in_the_way = |games: Vec<String>, kept: &KeptEntries| occupied(&target, Vec::new(), newer_places(&target, games, kept));

        assert!(!in_the_way(places(&target), &kept), "only what the run wrote is there");
        assert!(in_the_way(places(&target), &KeptEntries::default()), "nobody saw how the run started");
        assert!(in_the_way(places(&target), &KeptEntries { ended_at: None, ..kept.clone() }), "or how it ended");
        let mut more = places(&target);
        more.push(text(&target.join("mods").join("tool.exe")));
        assert!(in_the_way(more, &kept), "an entry added since");
        // The game was put there another way: now the entry has its game.
        std::thread::sleep(Duration::from_millis(50));
        std::fs::write(target.join("x64").join("game.pak"), b"whole")?;
        assert!(in_the_way(places(&target), &kept));
        std::fs::remove_dir_all(dir)?;
        Ok(())
    }

    #[test]
    fn a_planned_install_says_why_it_does_not_start() -> AppResult<()> {
        let dir = crate::core::test_support::scratch("plan-halts")?;
        let forbidden = Forbidden { trees: vec![], exactly: vec![] };
        // Only what is refused before the engine is asked.
        let halt = |download: &Path, target: &Path| {
            let output_folder = download.to_string_lossy().into_owned();
            let record = CompletedRecord {
                info_hash: "aa".into(),
                name: "Game".into(),
                total_bytes: 1,
                output_folder,
                files: Vec::new(),
                completed_at: 1,
                installed: None,
                engine_failed: None,
                setup_wiped: false,
            };
            prepare_auto(&record, &target.to_string_lossy(), &forbidden).err()
        };
        let free = dir.join("Games").join("Game");
        for (name, file, expected) in [
            ("rar", "game.rar", Halt::Drop(PlanDrop::Archive)),
            ("ready", "game.exe", Halt::Drop(PlanDrop::Ready)),
            ("video", "film.mkv", Halt::Drop(PlanDrop::Video)),
            ("gog", "setup_game_1.0.exe", Halt::Stop(AutoInstallStop::OwnSetup)),
        ] {
            let download = dir.join(name);
            std::fs::create_dir_all(&download)?;
            std::fs::write(download.join(file), "MZ")?;
            assert_eq!(halt(&download, &free), Some(expected), "{name}");
        }
        assert_eq!(kind_of(&dir.join("nowhere"), &[]), None);
        assert_eq!(halt(&dir.join("nowhere"), &free), Some(Halt::Stop(AutoInstallStop::InstallFailed)));

        let repack = dir.join("repack");
        std::fs::create_dir_all(&repack)?;
        std::fs::write(repack.join("setup.exe"), "MZ")?;
        assert_eq!(halt(&repack, &repack.join("Game")), Some(Halt::Stop(AutoInstallStop::NoTarget)), "inside the download");
        let taken = dir.join("Games").join("Taken");
        std::fs::create_dir_all(&taken)?;
        std::fs::write(taken.join("save.dat"), "x")?;
        assert_eq!(halt(&repack, &taken), Some(Halt::Stop(AutoInstallStop::NotEmpty)));
        assert!(taken.join("save.dat").is_file());
        std::fs::remove_dir_all(dir)?;
        Ok(())
    }

    #[test]
    fn a_game_that_cannot_be_looked_at_vouches_for_nothing() -> AppResult<()> {
        let game = crate::core::test_support::scratch("look-at-installed")?;
        let look = |folder: &Path| look_at_installed(folder, |_| {});
        assert!(look(&game.join("gone")).is_err(), "its drive was taken out");
        assert!(look(&game).is_err(), "an empty folder");
        std::fs::write(game.join("game.exe"), b"x")?;
        assert_eq!(look(&game)?, (0, false), "no list");
        std::fs::create_dir(game.join("_Redist"))?;
        std::fs::write(game.join("_Redist").join("files.md5"), b"; nothing\r\n")?;
        assert_eq!(look(&game)?, (0, false), "a list without a file");
        std::fs::write(game.join("_Redist").join("files.md5"), b"9dd4e461268c8034f5c8564e155c67a6 *..\\game.exe\r\n")?;
        assert_eq!(look(&game)?, (0, true));
        std::fs::write(game.join("game.exe"), b"y")?;
        assert_eq!(look(&game)?, (1, true));
        std::fs::remove_dir_all(game)?;
        Ok(())
    }

    #[test]
    fn setup_files_go_only_after_a_check_of_every_file() {
        assert_eq!(wipe_verdict(0, false), None);
        assert_eq!(wipe_verdict(0, true), Some(SetupFate::Unchecked));
        assert_eq!(wipe_verdict(2, false), Some(SetupFate::Damaged));
        assert_eq!(wipe_verdict(2, true), Some(SetupFate::Damaged));
    }

    #[test]
    fn a_planned_install_asks_for_the_room_the_engine_will_ask_for() {
        const GB: u64 = 1024 * 1024 * 1024;
        assert_eq!(room_for(Some(80 * GB), Some(50 * GB)), Err(Halt::NoRoom(81 * GB)));
        assert_eq!(room_for(Some(80 * GB), Some(81 * GB)), Err(Halt::NoRoom(81 * GB)), "the engine keeps 1 GB free");
        assert_eq!(room_for(Some(80 * GB), Some(82 * GB)), Ok(()));
        assert_eq!(room_for(None, Some(1)), Ok(()), "the size is not known");
        assert_eq!(room_for(Some(80 * GB), None), Ok(()), "Windows does not say");
    }

    #[test]
    fn the_session_never_insists_on_the_port_of_the_last_run() {
        let options = session_options(Path::new(r"C:\state"), Some(2048), None);
        assert_eq!(options.dht.and_then(|dht| dht.port), Some(0), "0: Windows picks a free one");
        assert!(options.listen.is_none() && options.disable_local_service_discovery);
        assert_eq!(options.ratelimits.download_bps.map(NonZeroU32::get), Some(2_097_152));
    }

    #[test]
    fn shown_progress_counts_data_in_flight_but_never_reaches_the_total_early() {
        const MIB: u64 = 1_048_576;
        // Nothing verified yet, 6 MiB received: shown, not `0 B`.
        assert_eq!(shown_progress(0, 9_000 * MIB, 6 * MIB, 0), 6 * MIB);
        // A 4 MiB piece got verified: the shown value does not move (received - checked shrinks).
        assert_eq!(shown_progress(4 * MIB, 9_000 * MIB, 6 * MIB, 4 * MIB), 6 * MIB);
        // Resumed torrent: the verified base is kept and in-flight data is added on top.
        assert_eq!(shown_progress(100 * MIB, 200 * MIB, 3 * MIB, 0), 103 * MIB);
        // Wasted/duplicate data cannot show 100 % before completion.
        assert_eq!(shown_progress(190 * MIB, 200 * MIB, 50 * MIB, 0), 200 * MIB - 1);
        // Finished: exactly what is verified; checked above fetched never underflows.
        assert_eq!(shown_progress(200 * MIB, 200 * MIB, 10, 20), 200 * MIB);
        assert_eq!(shown_progress(0, 0, 0, 0), 0);
    }

    #[test]
    fn hidden_windows_get_a_running_install_once_a_second_and_every_new_phase() {
        let start = Instant::now();
        let at = |ms: u64| start + Duration::from_millis(ms);
        let snapshot = |run: u64, phase: InstallPhase| InstallProgress {
            run_id: run,
            phase,
            ..install_run::new_progress(1, "Game".into(), r"D:\Games\Game".into(), InstallEngine::Arc, None, true, 0)
        };
        let running = snapshot(1, InstallPhase::Running);
        assert!(to_every_window(None, &running, at(0)), "the first one");
        let last = (1, InstallPhase::Running, at(0));
        assert!(!to_every_window(Some(&last), &running, at(250)));
        assert!(!to_every_window(Some(&last), &running, at(999)));
        assert!(to_every_window(Some(&last), &running, at(1_000)), "a second later");
        assert!(to_every_window(Some(&last), &snapshot(1, InstallPhase::Completed), at(10)), "the end");
        assert!(to_every_window(Some(&last), &snapshot(2, InstallPhase::Running), at(10)), "another run");
        let ended = (1, InstallPhase::Cancelled, at(0));
        assert!(to_every_window(Some(&ended), &snapshot(1, InstallPhase::Cancelled), at(10)), "a change after the end");
    }

    #[test]
    fn an_install_is_recorded_and_followed_once_whatever_is_sent_after_its_end() -> AppResult<()> {
        let db = Db::open_in_memory()?;
        let record = CompletedRecord { info_hash: "aa".into(), files: Vec::new(), ..downloaded(Path::new(r"Q:\Downloads\Game"), &[])? };
        let id = db.run_blocking(|c| repo::insert_completed(c, &record))?;
        let ends = Arc::new(Mutex::new(Vec::new()));
        let (last, seen) = (Mutex::new(None), ends.clone());
        let installs = Installs::with_emitter(move |progress| {
            if first_end(&mut lock(&last), progress) {
                lock(&seen).push((progress.run_id, progress.library));
            }
        });
        let run = |phase: InstallPhase| {
            let mut progress = install_run::new_progress(id, "Game".into(), r"Q:\Games\Game".into(), InstallEngine::Arc, None, true, 5);
            progress.phase = phase;
            progress
        };
        let root = crate::core::test_support::scratch("record-once")?;
        installs.restore(run(InstallPhase::Completed), RunDir::create(&root, 5)?, true);
        assert!(installs.answered(1, InstallLibraryOutcome::Added, Some("g".into())));
        assert_eq!(*lock(&ends), [(1, None)], "the answer is sent, and starts nothing");
        assert!(!installs.answered(1, InstallLibraryOutcome::Pick, None), "answered once");
        assert_eq!(installs.status().map(|p| (p.phase, p.library, p.game_id)), Some((InstallPhase::Completed, Some(InstallLibraryOutcome::Added), Some("g".into()))));

        let shown = |last: &mut Option<u64>, run_id: u64, phase: InstallPhase| first_end(last, &InstallProgress { run_id, ..run(phase) });
        let mut last = Some(1);
        assert!(!shown(&mut last, 2, InstallPhase::Running));
        assert!(shown(&mut last, 2, InstallPhase::Cancelled) && !shown(&mut last, 2, InstallPhase::Cancelled), "its left files were removed");

        assert!(db.run_blocking(|c| record_end(c, &run(InstallPhase::Completed), 7))?);
        let installed = db.run_blocking(|c| repo::get_completed(c, id))?.installed;
        assert_eq!(installed, Some(Installed { at: 7, folder: r"Q:\Games\Game".into() }));
        for phase in [InstallPhase::Failed, InstallPhase::Uncertain, InstallPhase::Cancelled] {
            assert!(!db.run_blocking(|c| record_end(c, &run(phase), 9))?, "{phase:?}");
        }
        std::fs::remove_dir_all(root)?;
        Ok(())
    }

    #[test]
    fn archives_go_when_the_game_was_unpacked_among_them() -> AppResult<()> {
        let dir = crate::core::test_support::scratch("unpacked-beside")?;
        let text = |path: &Path| path.to_string_lossy().into_owned();
        for (case, game) in [("in-a-folder", "Hades"), ("right-there", "")] {
            let folder = dir.join(case);
            std::fs::create_dir_all(folder.join(game))?;
            let record = downloaded(&folder, &["hades.rar", "hades.r00"])?;
            let home = folder.join(game);
            // As big as the archives: the folder looks like a ready game now.
            std::fs::write(home.join("Hades.exe"), b"the game itself")?;
            let games = [LibraryGame { id: "h".into(), title: "Hades".into(), folder: text(&home), program: text(&home.join("Hades.exe")), aside: false }];
            assert_eq!(payload::detect(&folder, &[]).kind, PayloadKind::Ready, "{case}");
            assert_eq!(delete_download(&record, &games, &[], &nobody())?, 8, "{case}");
            assert!(home.join("Hades.exe").exists() && !folder.join("hades.rar").exists(), "{case}");

            let ready = downloaded(&home, &["Hades.exe", "data.zip"])?;
            assert!(delete_download(&ready, &games, &[], &nobody()).is_err() && home.join("data.zip").exists(), "{case}: a ready game with an archive of its own");
        }
        std::fs::remove_dir_all(dir)?;
        Ok(())
    }

    #[test]
    fn a_download_stays_in_the_list_until_its_game_is_in_the_library() -> AppResult<()> {
        let dir = crate::core::test_support::scratch("clean-kept")?;
        let (games, setup) = (dir.join("Games"), dir.join("setup"));
        let hades = games.join("Hades");
        for folder in [&setup, &hades, &games.join("Celeste")] {
            std::fs::create_dir_all(folder)?;
        }
        std::fs::write(hades.join("Hades.exe"), b"the game")?;
        let text = |path: &Path| path.to_string_lossy().into_owned();
        let installed = |at: &Path| Some(Installed { at: 2, folder: text(at) });
        let mut record = CompletedRecord { name: "Hades [FitGirl Repack]".into(), ..downloaded(&setup, &["setup.exe", "fg-01.bin"])? };
        let called = |title: &str, folder: &Path| [LibraryGame { id: "g".into(), title: title.into(), folder: text(folder), program: text(&folder.join("x.exe")), aside: false }];
        let known = |folder: &Path| called("Celeste", folder);

        assert!(!awaits_library(&record, &[]), "never installed: nothing to keep it for");
        record.installed = installed(&hades);
        assert!(awaits_library(&record, &[]));
        assert!(!awaits_library(&record, &known(&hades)));
        assert!(!awaits_library(&record, &known(&hades.join("Hades v1"))), "the installer made a folder of its own");
        record.installed = installed(&games);
        assert!(awaits_library(&record, &known(&games.join("Celeste"))), "another game in a shared folder");
        assert!(!awaits_library(&record, &called("Hades", &games.join("Celeste"))), "the library calls it by the download's name, as the result window sees it too");
        record.installed = installed(&dir.join("gone"));
        assert!(!awaits_library(&record, &[]), "the game is gone");
        if let Some(drive) = crate::core::test_support::drive_away() {
            record.installed = installed(&drive.join("Games").join("Hades"));
            assert!(awaits_library(&record, &[]), "its drive is away: the record is the only trace of it");
        }

        let [there] = called("Hades", &hades);
        assert!(still_there("g", std::slice::from_ref(&there)), "the game the library answered with");
        assert!(!still_there("g", &[LibraryGame { aside: true, ..there }]) && !still_there("g", &[]), "taken out since: the record stays");

        record.installed = installed(&hades);
        assert_eq!(delete_download(&record, &[], &[], &nobody())?, 8);
        assert!(hades.join("Hades.exe").exists() && !setup.exists(), "only what was downloaded");

        assert!(!settled(&record, &known(&hades)), "its files were not deleted by the app");
        record.setup_wiped = true;
        assert!(!settled(&record, &[]), "not in the library yet");
        assert!(settled(&record, &known(&hades)), "added since: the download leaves the list");
        record.installed = installed(&dir.join("gone"));
        assert!(!settled(&record, &known(&hades)), "the game is gone");
        std::fs::remove_dir_all(dir)?;
        Ok(())
    }

    #[test]
    fn a_finished_torrent_is_complete_or_seeding_and_errors_win() {
        assert_eq!(status_of(&TorrentStatsState::Live, false), TorrentStatus::Downloading);
        assert_eq!(status_of(&TorrentStatsState::Live, true), TorrentStatus::Seeding);
        assert_eq!(status_of(&TorrentStatsState::Paused, false), TorrentStatus::Paused);
        assert_eq!(status_of(&TorrentStatsState::Paused, true), TorrentStatus::Completed);
        assert_eq!(status_of(&TorrentStatsState::Initializing { paused: false }, true), TorrentStatus::Checking);
        assert_eq!(status_of(&TorrentStatsState::Error, true), TorrentStatus::Error);
    }

    #[test]
    fn the_sleep_waits_only_for_downloads_that_still_come() {
        use TorrentStatus::{Checking, Completed, Downloading, Error, Paused, Seeding};
        assert!(still_coming(Downloading, false, true));
        assert!(!still_coming(Downloading, false, false), "stuck for long");
        assert!(!still_coming(Paused, false, true), "the user paused it");
        assert!(still_coming(Paused, true, true), "automation did, for a game: it goes on after it");
        assert!(!still_coming(Error, false, true));
        for status in [Checking, Seeding, Completed] {
            assert!(still_coming(status, false, true), "{status:?}");
        }
        let saved = Saved { id: 7, info_hash: "ab".into(), folder: PathBuf::from(r"Q:\Torrents\Celeste"), only_files: None };
        let never_loaded = NotLoaded { saved, why: DownloadFailure::DriveMissing }.row();
        assert!(!still_coming(never_loaded.status, false, true), "its drive may never come back");
    }

    #[test]
    fn resume_all_takes_the_failed_ones_along() {
        let live = TorrentStatsState::Live;
        assert!(resumes_with_all(&TorrentStatsState::Paused, true, false));
        assert!(resumes_with_all(&TorrentStatsState::Error, false, false), "a failed one is not `paused` in the engine");
        assert!(resumes_with_all(&TorrentStatsState::Initializing { paused: true }, true, false), "paused while its files were checked");
        assert!(!resumes_with_all(&TorrentStatsState::Paused, true, true), "complete");
        assert!(!resumes_with_all(&live, false, false), "running already");
    }

    #[test]
    fn pause_all_leaves_alone_what_does_not_run() {
        assert!(pauses_with_all(&TorrentStatsState::Live, false));
        assert!(pauses_with_all(&TorrentStatsState::Initializing { paused: false }, false), "its files are being checked");
        assert!(!pauses_with_all(&TorrentStatsState::Initializing { paused: true }, true));
        assert!(!pauses_with_all(&TorrentStatsState::Paused, true));
        assert!(!pauses_with_all(&TorrentStatsState::Error, false), "it has stopped by itself, and the engine would refuse");
    }

    #[test]
    fn a_bulk_action_says_how_many_downloads_did_not_follow() -> Result<(), serde_json::Error> {
        assert!(all_done(0, "torrent.notPaused", "indirme duraklatılamadı").is_ok());
        let json = serde_json::to_value(all_done(2, "torrent.notPaused", "indirme duraklatılamadı").err())?;
        assert_eq!((&json["code"], &json["params"]["count"]), (&"torrent.notPaused".into(), &2.into()));
        assert_eq!(json["message"], "2 indirme duraklatılamadı");
        Ok(())
    }

    #[test]
    fn a_full_drive_is_told_from_other_failures_without_passing_the_text_on() {
        let full = "fatal error: error writing\n\nCaused by:\n    There is not enough space on the disk. (os error 112)";
        assert_eq!(failure_of(full), DownloadFailure::DiskFull);
        assert_eq!(failure_of("https://tracker.test/announce?passkey=abc (os error 5)"), DownloadFailure::Other);
        assert_eq!(failure_of("1120 bytes (os error 1126)"), DownloadFailure::Other);
    }

    /// What `stall` is told, with the real engine: sessions on this computer
    /// (127.0.0.1, no DHT, no tracker), one with half of the file and one with
    /// all of it.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_download_nobody_connected_has_all_of_gets_stuck_and_is_told_from_one_that_runs() -> AppResult<()> {
        use librqbit::{CreateTorrentOptions, ListenerMode, ListenerOptions, create_torrent, spawn_utils::BlockingSpawner};

        const PIECE: u32 = 64 * 1024;
        const HALF: usize = PIECE as usize * 8;
        let base = crate::core::test_support::scratch("torrent-stall")?;
        let mut bytes: Vec<u8> = (0..PIECE * 16).map(|i| (i.wrapping_mul(2_654_435_761) >> 13) as u8).collect();
        let failed = fixed_error::<anyhow::Error>("test");
        let folder = |name: &str, content: Option<&[u8]>| -> AppResult<PathBuf> {
            let dir = base.join(name);
            std::fs::create_dir_all(&dir)?;
            if let Some(content) = content {
                std::fs::write(dir.join("game.bin"), content)?;
            }
            Ok(dir)
        };
        let whole = folder("whole", Some(&bytes))?;
        bytes[HALF..].fill(0);
        let part = folder("part", Some(&bytes))?;
        let options = CreateTorrentOptions { piece_length: Some(PIECE), ..CreateTorrentOptions::default() };
        let torrent = create_torrent(&whole, options, &BlockingSpawner::new(2)).await.and_then(|t| t.as_bytes()).map_err(&failed)?;
        let add = |dir: &Path| AddTorrentOptions { output_folder: Some(dir.to_string_lossy().into_owned()), overwrite: true, ..AddTorrentOptions::default() };

        for (from, complete) in [(part, 0), (whole, 1)] {
            let listen = ListenerOptions { mode: ListenerMode::TcpOnly, listen_addr: ([127, 0, 0, 1], 0).into(), ..ListenerOptions::default() };
            let sharer = Session::new_with_opts(from.clone(), SessionOptions { listen: Some(listen), ..offline() }).await.map_err(&failed)?;
            sharer.add_torrent(AddTorrent::from_bytes(torrent.clone()), Some(add(&from))).await.map_err(&failed)?;
            let port = sharer.listen_addr().map(|a| a.port()).ok_or_else(|| AppError::NotFound("port".into()))?;
            let to = folder(if complete == 0 { "stuck" } else { "runs" }, None)?;
            let getter = Session::new_with_opts(to.clone(), offline()).await.map_err(&failed)?;
            if complete > 0 {
                // Slow enough to be seen running.
                getter.ratelimits.set_download_bps(NonZeroU32::new(PIECE));
            }
            let options = AddTorrentOptions { initial_peers: Some(vec![([127, 0, 0, 1], port).into()]), ..add(&to) };
            let added = getter.add_torrent(AddTorrent::from_bytes(torrent.clone()), Some(options)).await.map_err(&failed)?;
            let AddTorrentResponse::Added(id, handle) = added else { return Err(AppError::Conflict("added".into())) };

            let api = Api::new(getter.clone(), None);
            let deadline = std::time::Instant::now() + Duration::from_secs(60);
            let enough = if complete == 0 { HALF as u64 } else { 1 };
            let flow = loop {
                let (row, flow) = row_of(&api, &handle);
                if let Some(flow) = flow.filter(|flow| flow.fetched >= enough && flow.connected > 0) {
                    break flow;
                }
                assert!(std::time::Instant::now() < deadline, "never got that far: {row:?}");
                tokio::time::sleep(Duration::from_millis(10)).await;
            };
            assert_eq!((flow.id, flow.connected, flow.complete), (id, 1, complete));
            if complete == 0 {
                tokio::time::sleep(Duration::from_millis(500)).await;
                let (row, later) = row_of(&api, &handle);
                assert_eq!((row.status, later), (TorrentStatus::Downloading, Some(flow)), "it stands still and is still \"downloading\"");
            }
            getter.stop().await;
            sharer.stop().await;
        }
        std::fs::remove_dir_all(&base)?;
        Ok(())
    }

    /// The whole way back from a failed download, with the real engine: a
    /// second session on this computer (127.0.0.1, no DHT, no tracker)
    /// uploads a file, the drive of the first one is "full" after a while.
    /// librqbit refuses to pause the download then — the only button it used
    /// to have — and starts it again, from what is on the disk.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_download_that_failed_on_a_full_drive_goes_on_after_a_retry() -> AppResult<()> {
        use super::super::flaky_storage::FullDrive;
        use librqbit::storage::StorageFactoryExt;
        use librqbit::{CreateTorrentOptions, ListenerMode, ListenerOptions, create_torrent, spawn_utils::BlockingSpawner};

        const PIECE: u32 = 64 * 1024;
        let base = crate::core::test_support::scratch("torrent-retry")?;
        let (seed_dir, get_dir) = (base.join("seed"), base.join("get"));
        std::fs::create_dir_all(&seed_dir)?;
        std::fs::create_dir_all(&get_dir)?;
        let bytes: Vec<u8> = (0..PIECE * 40).map(|i| (i.wrapping_mul(2_654_435_761) >> 13) as u8).collect();
        std::fs::write(seed_dir.join("game.bin"), &bytes)?;
        let failed = fixed_error::<anyhow::Error>("test");
        let options = CreateTorrentOptions { piece_length: Some(PIECE), ..CreateTorrentOptions::default() };
        let torrent = create_torrent(&seed_dir, options, &BlockingSpawner::new(2)).await.and_then(|t| t.as_bytes()).map_err(&failed)?;

        let listen = ListenerOptions { mode: ListenerMode::TcpOnly, listen_addr: ([127, 0, 0, 1], 0).into(), ..ListenerOptions::default() };
        let seeder = Session::new_with_opts(seed_dir.clone(), SessionOptions { listen: Some(listen), ..offline() }).await.map_err(&failed)?;
        let getter = Session::new_with_opts(get_dir.clone(), offline()).await.map_err(&failed)?;
        let add = |dir: &Path| AddTorrentOptions { output_folder: Some(dir.to_string_lossy().into_owned()), overwrite: true, ..AddTorrentOptions::default() };
        seeder.add_torrent(AddTorrent::from_bytes(torrent.clone()), Some(add(&seed_dir))).await.map_err(&failed)?;
        let port = seeder.listen_addr().map(|a| a.port()).ok_or_else(|| AppError::NotFound("port".into()))?;

        // Room for a quarter of the file.
        let drive = FullDrive::with_room(u64::from(PIECE) * 10);
        let options = AddTorrentOptions {
            initial_peers: Some(vec![([127, 0, 0, 1], port).into()]),
            storage_factory: Some(drive.clone().boxed()),
            ..add(&get_dir)
        };
        let added = getter.add_torrent(AddTorrent::from_bytes(torrent), Some(options)).await.map_err(&failed)?;
        let AddTorrentResponse::Added(_, handle) = added else { return Err(AppError::Conflict("added".into())) };

        let api = Api::new(getter.clone(), None);
        let mut meter = Meter::default();
        let mut look = || {
            let mut rows = [row_of(&api, &handle).0];
            meter.fill(&mut rows);
            let [row] = rows;
            row
        };
        let deadline = std::time::Instant::now() + Duration::from_secs(60);
        let stopped = loop {
            let row = look();
            if row.status == TorrentStatus::Error {
                break row;
            }
            assert!(std::time::Instant::now() < deadline, "never failed: {row:?}");
            tokio::time::sleep(Duration::from_millis(5)).await;
        };
        assert_eq!(stopped.error, Some(DownloadFailure::DiskFull));
        assert_eq!(handle.stats().progress_bytes, 0, "the engine itself forgot how far it was");
        if stopped.progress_known {
            assert_eq!(stopped.total_bytes, bytes.len() as u64);
        }
        assert!(getter.pause(&handle).await.is_err(), "pausing, as the old text said, is refused");

        // The user makes room and presses "retry".
        drive.make_room();
        start(&getter, &handle).await?;
        loop {
            let row = look();
            assert_ne!(row.status, TorrentStatus::Error, "{row:?}");
            if handle.stats().finished {
                break;
            }
            assert!(std::time::Instant::now() < deadline, "never finished: {row:?}");
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        assert!(getter.unpause(&handle).await.is_err(), "the engine refuses one that runs");
        start(&getter, &handle).await?;
        getter.stop().await;
        seeder.stop().await;
        assert!(std::fs::read(get_dir.join("game.bin"))? == bytes, "every byte is there");
        drop((api, handle, getter, seeder));
        drop(std::fs::remove_dir_all(&base));
        Ok(())
    }

    /// The real engine makes every file of a torrent, also the ones the user
    /// left out: one that shares a piece with a chosen file even gets its
    /// full length.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_finished_download_leaves_nothing_of_the_files_left_out() -> AppResult<()> {
        use librqbit::{CreateTorrentOptions, create_torrent, spawn_utils::BlockingSpawner};

        const PIECE: u32 = 64 * 1024;
        let base = crate::core::test_support::scratch("torrent-left-out")?;
        let (made, got) = (base.join("made"), base.join("got"));
        std::fs::create_dir_all(made.join("extra"))?;
        std::fs::create_dir_all(&got)?;
        // They share one piece, where the first of them ends and the other begins.
        std::fs::write(made.join("extra").join("a.mkv"), vec![1_u8; 100_000])?;
        std::fs::write(made.join("b.bin"), vec![2_u8; 100_000])?;
        let failed = fixed_error::<anyhow::Error>("test");
        let options = CreateTorrentOptions { piece_length: Some(PIECE), ..CreateTorrentOptions::default() };
        let torrent = create_torrent(&made, options, &BlockingSpawner::new(2)).await.and_then(|t| t.as_bytes()).map_err(&failed)?;
        let session = Session::new_with_opts(got.clone(), offline()).await.map_err(&failed)?;
        let listed = session
            .add_torrent(AddTorrent::from_bytes(torrent.clone()), Some(AddTorrentOptions { list_only: true, ..AddTorrentOptions::default() }))
            .await
            .map_err(&failed)?;
        let AddTorrentResponse::ListOnly(listed) = listed else { return Err(AppError::Conflict("listed".into())) };
        let names: Vec<String> = listed.info.iter_file_details().map(|d| d.filename.to_vec().join("/")).collect();
        let chosen = names.iter().position(|name| name == "b.bin").ok_or_else(|| AppError::NotFound("b.bin".into()))?;
        // The chosen file is there already, so the check finds it complete.
        std::fs::copy(made.join("b.bin"), got.join("b.bin"))?;
        std::fs::create_dir_all(got.join("extra"))?;
        // Only what it shares with the other one is right, and it is as long as it should be.
        std::fs::write(got.join("extra").join("a.mkv"), [vec![1_u8; 40_000], vec![0_u8; 20_000], vec![1_u8; 40_000]].concat())?;
        let options = AddTorrentOptions {
            output_folder: Some(got.to_string_lossy().into_owned()),
            overwrite: true,
            only_files: Some(vec![chosen]),
            ..AddTorrentOptions::default()
        };
        let added = session.add_torrent(AddTorrent::from_bytes(torrent), Some(options)).await.map_err(&failed)?;
        let AddTorrentResponse::Added(_, handle) = added else { return Err(AppError::Conflict("added".into())) };
        let deadline = Instant::now() + Duration::from_secs(60);
        while !handle.stats().finished {
            assert!(Instant::now() < deadline, "never finished: {:?}", handle.stats().state);
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        let record = completed_record(&handle, 0)?;
        assert_eq!(record.files, [CompletedFile { path: "b.bin".into(), bytes: 100_000 }]);
        assert!(got.join("extra").join("a.mkv").exists());
        let listed = listed_of(session.clone(), &handle, false)?;
        assert_eq!(listed.iter().map(|listed| listed.file.path.as_str()).collect::<Vec<_>>(), ["extra/a.mkv"]);
        let rest = left_behind(session.clone(), &handle).map(|rest| rest.files.into_iter().map(|file| (file.listed, file.state)).collect::<Vec<_>>());
        assert_eq!(rest, Some(vec![("extra/a.mkv".to_owned(), PlayFileState::Arriving)]), "nobody would know it is no film");
        leave_engine(&session, &handle).await?;
        assert!(!got.join("extra").exists(), "the file left out and its folder are gone");
        assert_eq!(std::fs::read(got.join("b.bin"))?, vec![2_u8; 100_000]);
        session.stop().await;
        drop((handle, session));
        drop(std::fs::remove_dir_all(&base));
        Ok(())
    }

    /// The engine's own deletion goes through a link into the user's other folders.
    #[tokio::test(flavor = "multi_thread")]
    async fn deleting_a_running_download_leaves_what_lies_behind_a_link() -> AppResult<()> {
        use librqbit::{CreateTorrentOptions, create_torrent, spawn_utils::BlockingSpawner};

        let base = crate::core::test_support::scratch("torrent-linked")?;
        let (got, elsewhere) = (base.join("got"), base.join("elsewhere"));
        std::fs::create_dir_all(got.join("Game"))?;
        std::fs::write(got.join("Game").join("a.pak"), vec![1_u8; 50_000])?;
        std::fs::write(got.join("b.bin"), vec![2_u8; 50_000])?;
        let failed = fixed_error::<anyhow::Error>("test");
        let torrent = create_torrent(&got, CreateTorrentOptions::default(), &BlockingSpawner::new(2)).await.and_then(|t| t.as_bytes()).map_err(&failed)?;
        // Moved elsewhere by the user, with a link in its place.
        std::fs::rename(got.join("Game"), &elsewhere)?;
        crate::core::test_support::junction(&got.join("Game"), &elsewhere)?;
        let session = Session::new_with_opts(base.clone(), offline()).await.map_err(&failed)?;
        let options = AddTorrentOptions { output_folder: Some(got.to_string_lossy().into_owned()), overwrite: true, ..AddTorrentOptions::default() };
        let added = session.add_torrent(AddTorrent::from_bytes(torrent), Some(options)).await.map_err(&failed)?;
        let AddTorrentResponse::Added(id, handle) = added else { return Err(AppError::Conflict("added".into())) };
        let deadline = Instant::now() + Duration::from_secs(60);
        while !handle.stats().finished {
            assert!(Instant::now() < deadline, "never finished: {:?}", handle.stats().state);
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        let files = torrent_files(&handle, true)?;
        assert_eq!(files.len(), 2);
        drop(handle);
        let freed = take_out(&session, id, got.clone(), Some(files)).await??;
        assert_eq!(freed, 50_000);
        assert!(session.get(TorrentIdOrHash::Id(id)).is_none() && !got.join("b.bin").exists());
        assert_eq!(std::fs::read(elsewhere.join("a.pak"))?, vec![1_u8; 50_000], "the user's other folder");
        session.stop().await;
        drop(session);
        drop(std::fs::remove_dir(got.join("Game")));
        drop(std::fs::remove_dir_all(&base));
        Ok(())
    }

    /// librqbit does not start at all with a list it cannot read; what
    /// [`saved::open`] leaves behind it does, with the downloads in it.
    #[tokio::test(flavor = "multi_thread")]
    async fn the_engine_starts_again_after_its_list_was_damaged() -> AppResult<()> {
        use librqbit::{CreateTorrentOptions, create_torrent, spawn_utils::BlockingSpawner};

        let base = crate::core::test_support::scratch("torrent-damaged-list")?;
        let (state, folder) = (base.join("state"), base.join("game"));
        std::fs::create_dir_all(&state)?;
        std::fs::create_dir_all(&folder)?;
        std::fs::write(folder.join("game.bin"), vec![7_u8; 50_000])?;
        let failed = fixed_error::<anyhow::Error>("test");
        let torrent = create_torrent(&folder, CreateTorrentOptions::default(), &BlockingSpawner::new(2)).await.and_then(|t| t.as_bytes()).map_err(&failed)?;
        let start = || {
            let persistence = Some(SessionPersistenceConfig::Json { folder: Some(state.clone()) });
            Session::new_with_opts(state.clone(), SessionOptions { persistence, fastresume: true, ..offline() })
        };
        let session = start().await.map_err(&failed)?;
        let options = AddTorrentOptions { output_folder: Some(folder.to_string_lossy().into_owned()), overwrite: true, ..AddTorrentOptions::default() };
        session.add_torrent(AddTorrent::from_bytes(torrent), Some(options)).await.map_err(&failed)?;
        saved::written(&state).await;
        assert!(saved::keep_copy(&state, None).is_some());
        session.stop().await;
        drop(session);

        std::fs::write(state.join("session.json"), b"")?;
        let (found, mended) = saved::open(&state)?;
        assert_eq!((found.len(), mended), (1, Some(Mended::Restored(1))));
        let session = start().await.map_err(&failed)?;
        let all = handles(&session);
        assert_eq!(all.len(), 1);
        assert!(all.iter().all(|h| h.is_paused() && h.output_folder() == folder));
        session.stop().await;
        drop((all, session));
        drop(std::fs::remove_dir_all(&base));
        Ok(())
    }

    /// The engine says nothing about a saved download it could not take over;
    /// once its folder can be used again it is given back, id and files.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_saved_download_the_engine_skipped_is_found_and_loaded_again() -> AppResult<()> {
        use librqbit::{CreateTorrentOptions, create_torrent, spawn_utils::BlockingSpawner};

        let base = crate::core::test_support::scratch("torrent-skipped")?;
        let (state, drive) = (base.join("state"), base.join("drive"));
        let folder = drive.join("Game");
        std::fs::create_dir_all(&state)?;
        std::fs::create_dir_all(&folder)?;
        std::fs::write(folder.join("game.bin"), vec![7_u8; 50_000])?;
        let failed = fixed_error::<anyhow::Error>("test");
        let torrent = create_torrent(&folder, CreateTorrentOptions::default(), &BlockingSpawner::new(2)).await.and_then(|t| t.as_bytes()).map_err(&failed)?;
        let start = || {
            let persistence = Some(SessionPersistenceConfig::Json { folder: Some(state.clone()) });
            Session::new_with_opts(state.clone(), SessionOptions { persistence, fastresume: true, ..offline() })
        };
        let session = start().await.map_err(&failed)?;
        let options = AddTorrentOptions {
            output_folder: Some(folder.to_string_lossy().into_owned()),
            overwrite: true,
            preferred_id: Some(4),
            ..AddTorrentOptions::default()
        };
        session.add_torrent(AddTorrent::from_bytes(torrent), Some(options)).await.map_err(&failed)?;
        saved::written(&state).await;
        session.stop().await;
        drop(session);

        // As good as a drive that is away: no folder can be made there.
        std::fs::rename(&drive, base.join("away"))?;
        std::fs::write(&drive, b"")?;
        let (found, _) = saved::open(&state)?;
        let session = start().await.map_err(&failed)?;
        let loaded: HashSet<usize> = handles(&session).iter().map(|h| h.id()).collect();
        let waiting = saved::not_loaded(found, &loaded);
        assert_eq!(waiting.iter().map(|w| (w.saved.id, w.why)).collect::<Vec<_>>(), [(4, DownloadFailure::NotLoaded)]);
        let Some(NotLoaded { saved, .. }) = waiting.into_iter().next() else { return Err(AppError::NotFound("saved".into())) };
        assert!(load(&session, &state, &saved).await.is_err(), "still away");

        std::fs::remove_file(&drive)?;
        std::fs::rename(base.join("away"), &drive)?;
        load(&session, &state, &saved).await?;
        let handle = session.get(TorrentIdOrHash::Id(4)).ok_or_else(|| AppError::NotFound("4".into()))?;
        let deadline = Instant::now() + Duration::from_secs(60);
        while !handle.stats().finished {
            assert!(Instant::now() < deadline, "never finished: {:?}", handle.stats().state);
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        assert_eq!(handle.output_folder(), folder);
        saved::written(&state).await;
        assert_eq!(saved::open(&state)?.0, [saved], "the list has it once");
        session.stop().await;
        drop((handle, session));
        drop(std::fs::remove_dir_all(&base));
        Ok(())
    }

    #[test]
    fn time_left_is_only_given_while_downloading() {
        assert_eq!(eta(TorrentStatus::Downloading, 10, 3), Some(4));
        assert_eq!(eta(TorrentStatus::Downloading, 10, 0), None);
        assert_eq!(eta(TorrentStatus::Paused, 10, 3), None);
        assert_eq!(eta(TorrentStatus::Downloading, 0, 3), None);
    }

    #[test]
    fn torrent_file_paths_are_stored_with_forward_slashes() {
        assert_eq!(relative_path(Path::new(r"Game\MD5\fitgirl-bins.md5")), "Game/MD5/fitgirl-bins.md5");
        assert_eq!(relative_path(Path::new("setup.exe")), "setup.exe");
    }

    #[test]
    fn a_record_without_its_folder_offers_no_installer() {
        let record = CompletedRecord {
            info_hash: "aa".into(),
            name: "Hades II v0.9 [FitGirl Repack]".into(),
            total_bytes: 3,
            output_folder: r"Z:\definitely\missing\folder".into(),
            files: vec![CompletedFile { path: "setup.exe".into(), bytes: 3 }],
            completed_at: 9,
            installed: Some(Installed { at: 10, folder: r"Z:\definitely\missing\game".into() }),
            engine_failed: None,
            setup_wiped: false,
        };
        let found = payload::detect(Path::new(&record.output_folder), &record.files);
        let shown = describe(4, &record, false, &found);
        assert_eq!(shown.installed, None, "the game's folder is gone: it can be installed again");
        assert_eq!((shown.id, shown.present, shown.file_count, shown.kind), (4, false, 1, PayloadKind::Unknown));
        let installed = Some(Installed { at: 10, folder: std::env::temp_dir().to_string_lossy().into_owned() });
        assert_eq!(describe(4, &CompletedRecord { installed: installed.clone(), ..record }, false, &found).installed, installed, "known after a restart");
    }

    #[test]
    fn a_finished_film_offers_nothing_to_install_and_keeps_its_name() {
        let record = CompletedRecord {
            info_hash: "aa".into(),
            name: "Show.S01E02.2160p.MULTi.mkv".into(),
            total_bytes: 90,
            output_folder: r"Z:\definitely\missing\folder".into(),
            files: [("Show.S01E02.mkv", 80), ("setup.exe", 10)].map(|(path, bytes)| CompletedFile { path: path.into(), bytes }).into(),
            completed_at: 9,
            installed: None,
            engine_failed: None,
            setup_wiped: false,
        };
        let shown = describe(4, &record, false, &payload::detect(Path::new(&record.output_folder), &record.files));
        assert_eq!((shown.kind, shown.setups.len(), shown.packed), (PayloadKind::Video, 0, false));
        assert_eq!(shown.suggested_name, record.name, "nothing is cut off as if it were a repack's name");
    }

    #[test]
    fn releasing_a_record_takes_only_its_own_download_out_of_the_engine() {
        let record = CompletedRecord {
            info_hash: "ab12".into(),
            name: "Game".into(),
            total_bytes: 3,
            output_folder: r"D:\Downloads\Vanta Deck\Game".into(),
            files: Vec::new(),
            completed_at: 9,
            installed: None,
            engine_failed: None,
            setup_wiped: false,
        };
        let engine = [
            // The record's own copy, left by a crash between the record and the removal.
            (3, "AB12".to_owned(), PathBuf::from(r"d:\downloads\vanta deck\Game\")),
            // The same torrent downloaded again since: a new folder, running now.
            (7, "ab12".to_owned(), PathBuf::from(r"D:\Downloads\Vanta Deck\Game (2)")),
            // Another torrent in the same folder.
            (9, "cd34".to_owned(), PathBuf::from(r"D:\Downloads\Vanta Deck\Game")),
        ];
        assert_eq!(record_downloads(&record, &engine), vec![3]);
        assert!(record_downloads(&record, &engine[1..]).is_empty(), "a new download of the same torrent runs on");
    }

    #[test]
    fn an_idle_session_is_stopped_only_after_it_held_nothing_for_a_while() {
        let start = Instant::now();
        let at = |secs: u64| start + Duration::from_secs(secs);
        let idle = IDLE_STOP.as_secs();
        let session = Arc::new(1u8);
        let mut slot = SessionSlot { running: Some(session.clone()), needed_at: start };
        assert!(slot.idle_check(&session, true, at(idle * 2)).is_none(), "a download is in it");
        assert!(slot.idle_check(&session, false, at(idle * 3 - 1)).is_none(), "empty, but not for long enough");
        assert!(slot.in_use(at(idle * 3 - 1)).is_some(), "a preview or a download asks for it");
        assert!(slot.idle_check(&session, false, at(idle * 4 - 2)).is_none(), "asked for a moment ago");
        let other = Arc::new(1u8);
        assert!(slot.idle_check(&other, false, at(idle * 9)).is_none(), "only the running session is stopped");
        assert!(slot.idle_check(&session, false, at(idle * 9)).is_some_and(|stopped| Arc::ptr_eq(&stopped, &session)));
        assert!(slot.running.is_none() && slot.in_use(at(idle * 9)).is_none(), "the next use starts a new one");
        assert!(slot.idle_check(&session, false, at(idle * 10)).is_none(), "stopped once");
    }

    #[test]
    fn a_removed_game_forgets_a_download_with_nothing_left_and_unmarks_one_with_its_files() {
        let record = CompletedRecord {
            info_hash: "ac".into(),
            name: "The Strange City [FitGirl Repack]".into(),
            total_bytes: 3,
            output_folder: r"C:\Downloads\The Strange City".into(),
            files: vec![CompletedFile { path: "setup.exe".into(), bytes: 3 }],
            completed_at: 9,
            installed: Some(Installed { at: 10, folder: r"D:\Games\The Strange City".into() }),
            engine_failed: None,
            setup_wiped: false,
        };
        let game = r"d:\games\the strange city\";
        assert_eq!(game_gone(&record, r"D:\Games\Other", true), None, "another game");
        assert_eq!(game_gone(&CompletedRecord { installed: None, ..record.clone() }, game, true), None, "never installed");
        assert_eq!(game_gone(&record, game, true), Some(GameGone::Unmark), "files still there, same folder in another spelling");
        assert_eq!(game_gone(&record, game, false), Some(GameGone::Forget), "download folder gone");
        assert_eq!(game_gone(&CompletedRecord { setup_wiped: true, ..record.clone() }, game, true), Some(GameGone::Forget), "files deleted after the install");
        let in_place = CompletedRecord { output_folder: r"D:\Games\The Strange City".into(), ..record };
        assert_eq!(game_gone(&in_place, game, true), Some(GameGone::Forget), "the game was the download itself");
        let scanned = CompletedRecord { installed: None, ..in_place };
        assert_eq!(game_gone(&scanned, game, false), Some(GameGone::Forget), "found by a scan where it was downloaded");
        assert_eq!(game_gone(&scanned, r"D:\Games", false), Some(GameGone::Forget), "the removed folder held it");
        assert_eq!(game_gone(&scanned, game, true), None, "its files are there, or its drive is not");
        assert_eq!(game_gone(&scanned, r"D:\Games\The Strange City\Game", false), None, "only a part of it went");
        assert_eq!(game_gone(&scanned, r"D:\Games\The Strange", false), None, "a neighbour");
    }

    #[test]
    fn a_download_is_forgotten_only_when_the_drive_of_its_game_says_so() -> AppResult<()> {
        let dir = crate::core::test_support::scratch("game-away")?;
        let text = |path: &Path| path.to_string_lossy().into_owned();
        let gone = |record: &CompletedRecord, at: &Path| after_removal(&CompletedRecord { installed: Some(Installed { at: 2, folder: text(at) }), ..record.clone() }, &text(at));
        let wiped = CompletedRecord { setup_wiped: true, ..downloaded(&dir, &["setup.exe"])? };
        let in_place = |at: &Path| CompletedRecord { output_folder: text(at), setup_wiped: false, ..wiped.clone() };
        let here = dir.join("Hades");
        assert_eq!((gone(&wiped, &here), gone(&in_place(&here), &here)), (Some(GameGone::Forget), Some(GameGone::Forget)));
        if let Some(drive) = crate::core::test_support::drive_away() {
            let away = drive.join("Games").join("Hades");
            assert_eq!((gone(&wiped, &away), gone(&in_place(&away), &away)), (None, None));
        }

        // A ready game a scan had found: a program still worked in its folder,
        // so Windows kept that, empty.
        std::fs::create_dir_all(here.join("x64"))?;
        let scanned = in_place(&here);
        assert_eq!(after_removal(&scanned, &text(&here)), Some(GameGone::Forget));
        std::fs::write(here.join("x64").join("save.dat"), b"x")?;
        assert_eq!(after_removal(&scanned, &text(&here)), None, "a file is still there");
        std::fs::remove_dir_all(dir)?;
        Ok(())
    }

    #[test]
    fn files_on_an_unplugged_drive_are_not_taken_for_deleted() -> AppResult<()> {
        let dir = crate::core::test_support::scratch("files-there")?;
        std::fs::create_dir_all(dir.join("empty").join("too"))?;
        assert!(!files_there(&dir) && !files_there(&dir.join("gone")), "only empty folders, or not even one");
        std::fs::write(dir.join("empty").join("too").join("a.bin"), b"x")?;
        assert!(files_there(&dir));
        if let Some(free) = crate::core::test_support::drive_away() {
            assert!(files_there(&free.join("Downloads").join("Hades")), "{} is not there: nobody can tell", free.display());
        }
        std::fs::remove_dir_all(dir)?;
        Ok(())
    }

    #[test]
    fn speed_limits_are_unlimited_when_empty_or_zero_and_bounded_above() -> AppResult<()> {
        assert_eq!(checked_limit(None)?, None);
        assert_eq!(checked_limit(Some(0))?, None, "0 means unlimited");
        assert_eq!(checked_limit(Some(2048))?, Some(2048));
        assert_eq!(checked_limit(Some(MAX_LIMIT_KBPS))?, Some(MAX_LIMIT_KBPS));
        assert!(matches!(checked_limit(Some(MAX_LIMIT_KBPS + 1)), Err(AppError::InvalidInput(_))));
        assert!(checked_limit(Some(u32::MAX)).is_err());
        assert_eq!(limit_bps(None), None);
        assert_eq!(limit_bps(Some(2048)).map(NonZeroU32::get), Some(2_097_152), "KiB/s → bytes/s");
        assert_eq!(limit_bps(checked_limit(Some(MAX_LIMIT_KBPS))?).map(NonZeroU32::get), Some(1_024_000_000), "the largest limit fits 32 bits");
        Ok(())
    }

    #[test]
    fn only_an_absolute_torrent_file_can_be_picked() {
        assert!(torrent_file_path(r"C:\Users\me\Downloads\game.TORRENT").is_ok());
        assert!(torrent_file_path(r"game.torrent").is_err());
        assert!(torrent_file_path(r"C:\Users\me\setup.exe").is_err());
        assert!(torrent_file_path(r"C:\Users\me\torrent").is_err());
    }

    /// The whole engine path against the real sidecar, elevated: progress
    /// read from its events file while it writes, at most 4 snapshots a
    /// second, a cancel mid-install, then the partial files removed.
    /// `VANTA_TEST_REPACK=<repack> VANTA_TEST_TARGET_ROOT=<empty scratch
    /// folder> cargo test -- --ignored engine_install_end_to_end --nocapture`
    #[test]
    #[ignore = "installs a real repack through UAC"]
    fn engine_install_end_to_end_cancel_and_clean() -> AppResult<()> {
        use super::super::model::{EngineStage, InstallPhase, PriorityMode};
        use std::time::Instant;
        let (Some(repack), Some(root)) = (std::env::var_os("VANTA_TEST_REPACK"), std::env::var_os("VANTA_TEST_TARGET_ROOT")) else {
            return Ok(());
        };
        let (repack, root) = (PathBuf::from(repack), PathBuf::from(root));
        let target = root.join("Game");
        let runs = root.join("runs");
        assert!(installer::is_fresh_target(&target));
        let sent: Arc<Mutex<Vec<(Instant, InstallProgress)>>> = Arc::default();
        let log = sent.clone();
        let installs = Installs::with_emitter(move |p| lock(&log).push((Instant::now(), p.clone())));
        let slot = installs.claim()?;
        let started_at = unix_now();
        let options = InstallOptionsInput { engine: InstallEngine::Arc, components: None, memory_limit_gb: None, priority_mode: PriorityMode::default(), setup: None, wipe_setup: false, shortcut: false };
        let start = EngineStart { id: 1, name: "Game".into(), repack: &repack, target: &target, started_at, runs_root: &runs, games: Vec::new() };
        let run = start_engine(&start, &options, None)?;
        let pid = run.process.pid();
        let first = install_run::new_progress(1, "Game".into(), target.to_string_lossy().into_owned(), InstallEngine::Arc, pid, true, started_at);
        installs.begin(slot, first, Started::Engine(run), started_at);

        let begun = Instant::now();
        let status = || installs.status().ok_or_else(|| AppError::NotFound("run".into()));
        // Until it writes game files for a few seconds.
        loop {
            std::thread::sleep(std::time::Duration::from_millis(500));
            let now = status()?;
            println!("{:>5.1} s {:?} {:?} {:?} {:?} B/s eta {:?}", begun.elapsed().as_secs_f64(), now.stage, now.percent, now.step.as_ref().map(|s| (s.index, s.total, s.file.clone())), now.bytes_per_sec, now.eta_secs);
            assert_eq!(now.phase, InstallPhase::Running, "{now:?}");
            if now.stage == Some(EngineStage::Installing) && now.written_bytes > 200 * 1024 * 1024 {
                break;
            }
            assert!(begun.elapsed().as_secs() < 240, "never reached the install stage");
        }
        installs.cancel(1)?;
        let cancelled_at = Instant::now();
        let end = loop {
            std::thread::sleep(std::time::Duration::from_millis(250));
            let now = status()?;
            if now.phase != InstallPhase::Running {
                break now;
            }
            assert!(cancelled_at.elapsed().as_secs() < 45, "the cancel was not honoured");
        };
        println!("stopped {:.1} s after the cancel: {:?} exit {:?} report {:?}", cancelled_at.elapsed().as_secs_f64(), end.phase, end.exit_code, end.report);
        assert_eq!(end.phase, InstallPhase::Cancelled);
        assert!(end.cancel_requested && end.partial_cleanable);

        // At most 4 snapshots a second while it ran.
        let running: Vec<Instant> = lock(&sent).iter().filter(|(_, p)| p.phase == InstallPhase::Running).map(|(at, _)| *at).collect();
        let span = running.last().zip(running.first()).map_or(0.0, |(l, f)| l.duration_since(*f).as_secs_f64());
        println!("{} running snapshots over {span:.1} s", running.len());
        assert!((running.len() as f64) <= span * 4.0 + 3.0);

        let (run, cleaned, fresh) = installs.partial_target(1)?;
        let removal = installer::remove_partial(&cleaned, fresh)?;
        println!("removed {} files, {} bytes, {} left", removal.files, removal.freed_bytes, removal.left);
        assert!(!target.exists(), "the fresh folder is gone again");
        assert!(installs.partial_removed(run).is_some_and(|p| !p.partial_cleanable));
        Ok(())
    }
}
