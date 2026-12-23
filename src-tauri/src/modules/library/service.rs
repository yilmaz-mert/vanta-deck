//! The library's behaviour behind the IPC commands: every command is a
//! one-line call into [`Library`]. Owns the event emission and keeps all
//! blocking work (SQLite, filesystem, Credential Manager, process table) off
//! the async workers.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use tauri::{AppHandle, Emitter, Manager};
use tokio::sync::{Notify, Semaphore};

use super::artwork::{
    ArtworkOption, ArtworkStore, KEY_PAGE, MAX_CANDIDATES, SgdbGame, SteamGridDb, StoredImage, TONE_VERSION, is_key_refused, is_over_size_limit,
};
use super::installed;
use super::launcher::{self, Started, Target};
use super::mover::{self, Fence, MoveError, Mover};
use super::name_check;
use super::news::{self, NewsSubject, PatchNotes, SteamWeb};
use super::origin;
use super::model::{
    ArtworkBatchReport, ArtworkKind, ArtworkProgress, Game, GameDetails, GameMoveReport, GameName, GamePatch, GameStatus, IgnoredPath,
    ImportReport, LibrarySettings, MAX_NOTES_CHARS, NewGame, PlayState, PresenceChange, ScanRoot, SessionSource, SteamAccount, SteamAccounts,
    missing_artwork,
};
use super::pcgw::{self, PcgwInfo, PcgwSubject, PcgwWeb, ReferenceTarget};
use super::presence::{self, Finding, Found, Listing};
use super::repo::{self, Hours, NewStoreGame, SlotOutcome, SlotWrite, ToneSource};
use super::scan_evidence::Verdict;
use super::scanner::{self, ScanReport};
use super::screenshots::{self, PreviewStore, Roots, Screenshot, Shot};
use super::shortcut::{self, Wanted};
use super::steam;
use super::steam_hours;
use super::store_art::{ShopWeb, StoreArt};
use super::stores::records::ThisPc;
use super::stores::{self, LaunchTarget, Shelf, Store, StoreFind, StoreKey};
use super::uninstall::{self, Method, Removals, Surroundings, UninstallError, UninstallPlan, UninstallReport, Wait};
use super::tracker::{self, Appeared, FinishedSession, Launch, ProcessInfo, Start, Tracker};
use super::tray_play;
use super::watcher::{self, Sighting, Watcher};
use crate::core::appearance::{AppearanceStore, Locale, system_locale};
use crate::core::busy::{BusyItem, BusyKind};
use crate::core::clock::unix_now;
use crate::core::db::{self, Db};
use crate::core::error::{AppError, AppResult, ErrorCode};
use crate::core::event_bus::{DomainEvent, EventBus, InstallLibraryOutcome};
use tokio::sync::broadcast::error::RecvError;
use crate::core::held_folders::HeldFolders;
use crate::core::inno;
use crate::core::secrets::{self, SecretKey};
use crate::core::store_roots;
use crate::core::title::{match_score, normalize_title};
use crate::core::tray_menu::{self, LastGame};
use crate::core::{shell, toast, tray};

/// Pushed to every window when a game starts or stops. Payload: [`GameStatus`].
pub const GAME_STATUS_EVENT: &str = "vanta://game-status";
/// Pushed to every window after any library mutation. Payload: none.
pub const LIBRARY_CHANGED_EVENT: &str = "vanta://library-changed";
/// Pushed to every window when only a game's favourite or play state changed
/// (instead of [`LIBRARY_CHANGED_EVENT`]). Payload: the updated [`Game`].
pub const LIBRARY_GAME_CHANGED_EVENT: &str = "vanta://library-game-changed";
/// Progress of a "fetch missing artwork" run. Payload: [`ArtworkProgress`].
pub const ARTWORK_PROGRESS_EVENT: &str = "vanta://artwork-progress";
/// A game's folder being moved. Payload: [`mover::MoveProgress`].
pub const GAME_MOVE_EVENT: &str = "vanta://game-move-progress";
/// Games left the library by themselves, or are back. Payload: [`PresenceChange`].
pub const PRESENCE_EVENT: &str = "vanta://library-presence";
/// Between the two looks that have to agree that a game is gone (or back):
/// Steam replaces files and manifests while it updates.
const LOOK_AGAIN: Duration = Duration::from_secs(2);
/// After Steam or Windows was asked to remove a game: how often the library
/// looks by itself, and for how long.
const FOLLOW_EVERY: Duration = Duration::from_secs(5);
const FOLLOW_LOOKS: u32 = 120;
/// How long a closing app waits for a cancelled move to clean up.
const MOVE_STOP_WAIT: Duration = Duration::from_secs(5);
/// Pause between games and images so a batch stays well under SteamGridDB's limits.
const ARTWORK_PACE: Duration = Duration::from_millis(300);
/// A run stops after this many games in a row no store answered for (no
/// network), and stops asking SteamGridDB after as many failures of its own
/// (bad key, its limit).
const ARTWORK_GIVE_UP_AFTER: u32 = 3;
/// After the start, before the tones of an earlier tone finder are worked out again.
const RETONE_AFTER: Duration = Duration::from_secs(5);
/// After that, before large pictures from earlier versions are shrunk.
const SHRINK_AFTER: Duration = Duration::from_secs(25);
/// The windows reload the library 150 ms after a change; then nothing shows the old file.
const OLD_PICTURE_KEPT: Duration = Duration::from_secs(2);
/// Changes come in bursts (an import, many pictures): the tray menu follows once.
const LAST_GAME_SETTLES: Duration = Duration::from_millis(150);
/// Polls between heartbeat writes for running sessions (15 × 2 s = 30 s).
const HEARTBEAT_EVERY_POLLS: u32 = 15;
/// After a Steam game ended, before Steam's own date is looked at: Steam writes
/// it a few seconds later.
const STEAM_DATE_AFTER: Duration = Duration::from_secs(10);
/// After that, before its playtime is read. How soon Steam writes it is not
/// documented; what this look misses, the next one finds.
const STEAM_HOURS_AFTER: Duration = Duration::from_secs(50);
/// How often the process table is searched for games started outside
/// Vanta Deck. With sessions running (2 s polls) this is every other poll.
const WATCH_INTERVAL: Duration = Duration::from_secs(4);

/// Card pictures decoded at once (a 4K one needs ~30 MB while it is). The
/// viewer's picture has its own turn: it never waits behind the cards.
const THUMBS_AT_ONCE: usize = 2;

/// Passive capture of games started outside Vanta Deck (Steam, shortcuts).
#[derive(Default)]
struct Capture {
    enabled: AtomicBool,
    /// When watching (re)started, unix seconds: a found game counts from
    /// here at the earliest.
    since: AtomicI64,
    /// Bumped by every library change; the watcher is rebuilt when it moved.
    generation: AtomicU64,
    watcher: Mutex<Option<(u64, Arc<Watcher>)>>,
}

impl Capture {
    fn cached(&self) -> MutexGuard<'_, Option<(u64, Arc<Watcher>)>> {
        // Plain data replaced in one statement: a poisoned lock is consistent.
        self.watcher.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// What looking for removed games remembers.
#[derive(Default)]
struct Presence {
    /// One look at a time.
    looking: tokio::sync::Mutex<()>,
    /// Games Steam or Windows was asked to remove since the app started.
    handed_over: Mutex<HashSet<String>>,
    /// Games a follow loop (`follow_hand_over`) is looking after now.
    following: Mutex<HashSet<String>>,
}

impl Presence {
    fn handed_over(&self) -> MutexGuard<'_, HashSet<String>> {
        self.handed_over.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn following(&self) -> MutexGuard<'_, HashSet<String>> {
        // Plain data changed in one statement: a poisoned lock is consistent.
        self.following.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// A follow loop's game; given back when the loop ends, whichever way.
struct Following {
    presence: Arc<Presence>,
    game_id: String,
}

impl Drop for Following {
    fn drop(&mut self) {
        self.presence.following().remove(&self.game_id);
    }
}

/// A game kept from being started (or captured); given back when dropped.
struct Reservation {
    tracker: Arc<Tracker>,
    game_id: String,
}

/// What one run of automatic lookups may ask.
struct ArtSources {
    /// `None`: no key, or SteamGridDB kept failing in this run.
    sgdb_key: Option<String>,
    sgdb_failures: u32,
    /// There is (or may be) a key, but SteamGridDB is not asked any more.
    sgdb_left_out: bool,
    /// …because it does not know the key.
    key_refused: bool,
}

/// How the lookup of one game went.
#[derive(Default)]
struct ArtLookup {
    /// A slot was filled.
    changed: bool,
    /// Something could not be asked or stored.
    failure: Option<AppError>,
    /// …and it was a store: without a key and with one, the last to ask.
    stores_failed: bool,
}

impl ArtLookup {
    /// Nothing came of it because of a failure.
    fn failed(&self) -> bool {
        !self.changed && self.failure.is_some()
    }
}

impl ArtSources {
    /// SteamGridDB answered, or did not. A refused key is not asked with again.
    fn note(&mut self, answer: &AppResult<()>) {
        self.sgdb_failures = if answer.is_ok() { 0 } else { self.sgdb_failures + 1 };
        self.key_refused = answer.as_ref().is_err_and(is_key_refused);
        if self.key_refused || self.sgdb_failures >= ARTWORK_GIVE_UP_AFTER {
            tracing::warn!(key_refused = self.key_refused, "SteamGridDB is left out: the rest of this run goes to the stores");
            self.sgdb_key = None;
            self.sgdb_left_out = true;
        }
    }
}

impl Drop for Reservation {
    fn drop(&mut self) {
        self.tracker.release(&self.game_id);
    }
}

/// Cheap `Clone` handle; all clones share state.
#[derive(Clone)]
pub struct Library {
    db: Db,
    bus: EventBus,
    app: AppHandle,
    tracker: Arc<Tracker>,
    mover: Mover,
    removals: Removals,
    holders: HeldFolders,
    wake: Arc<Notify>,
    /// The game played last may be another one now, or have another name.
    last_game: Arc<Notify>,
    capture: Arc<Capture>,
    presence: Arc<Presence>,
    sgdb: SteamGridDb,
    shops: ShopWeb,
    store: ArtworkStore,
    steam: SteamWeb,
    manifest_index: Arc<PathBuf>,
    /// One game's automatic lookup at a time.
    artwork_queue: Arc<tokio::sync::Mutex<()>>,
    batch_running: Arc<AtomicBool>,
    /// One look in the Steam manifests and the stores' records at a time.
    discovery_turn: Arc<tokio::sync::Mutex<()>>,
    /// Held from asking whose playtime counts until what Steam's files say is
    /// stored: a reading that began before an account was taken out must not
    /// bring its hours back.
    steam_turn: Arc<tokio::sync::Mutex<()>>,
    /// The last reading had to leave out a picked account's file.
    steam_unreadable: Arc<AtomicBool>,
    pcgw: PcgwWeb,
    /// One PCGamingWiki lookup at a time (their limit is 60 requests/minute).
    pcgw_turn: Arc<tokio::sync::Mutex<()>>,
    previews: PreviewStore,
    /// The last scan of each game: the only source of screenshot ids.
    shots: Arc<Mutex<HashMap<String, Vec<Shot>>>>,
    thumb_turns: Arc<Semaphore>,
    viewer_turn: Arc<Semaphore>,
    /// One desktop shortcut is made or taken away at a time.
    shortcut_turn: Arc<tokio::sync::Mutex<()>>,
    /// Folders whose install asked for a shortcut, and whose game the user is
    /// still to pick.
    shortcuts_owed: Arc<Mutex<Vec<String>>>,
}

/// Runs blocking work on the blocking pool.
/// The game's Steam id from its record or Steam's own files next to its folder.
async fn steam_app_id_of(game: &Game) -> AppResult<Option<u32>> {
    if game.steam_app_id.is_some() {
        return Ok(game.steam_app_id);
    }
    let dir = PathBuf::from(&game.install_dir);
    blocking(move || Ok(steam::app_id_for(&dir))).await
}

/// Why a game was not removed, for the log: the code says it all where there is one.
fn log_refusal(game_id: &str, err: &AppError) {
    let code = err.code().map(|coded| coded.code);
    tracing::info!(%game_id, code = code.as_deref().unwrap_or("none"), error = %err, "a game was not removed");
}

async fn blocking<T: Send + 'static>(f: impl FnOnce() -> AppResult<T> + Send + 'static) -> AppResult<T> {
    tauri::async_runtime::spawn_blocking(f).await?
}

/// The Steam accounts used on this PC; none without Steam. Reads the disk.
fn steam_here() -> Vec<steam_hours::Account> {
    store_roots::steam_root().map(|root| steam_hours::accounts(&root)).unwrap_or_default()
}

/// Opens `url` with its registered handler, off the runtime.
async fn open_link(url: String) -> AppResult<()> {
    blocking(move || {
        tauri_plugin_opener::open_url(url, None::<&str>).map_err(|e| AppError::Remote(format!("Bağlantı açılamadı: {e}")))
    })
    .await
}

/// Asks Windows to start a packaged (Xbox) game: `explorer.exe shell:AppsFolder\<PFN>!<AppId>`,
/// the name built only from a checked id (`stores::xbox`).
async fn open_apps_folder(target: String) -> AppResult<()> {
    blocking(move || {
        // Explorer exits with 1 even on success, so the status is not awaited.
        std::process::Command::new("explorer.exe").arg(target).spawn()?;
        Ok(())
    })
    .await
}

/// An absolute path to an existing `.exe`.
fn existing_exe(path: &str) -> AppResult<PathBuf> {
    let exe = PathBuf::from(path.trim());
    let is_exe = exe.extension().is_some_and(|e| e.eq_ignore_ascii_case("exe"));
    if !exe.is_absolute() || !is_exe {
        return Err(AppError::InvalidInput("Bir .exe dosyası seçin".into()));
    }
    if !exe.is_file() {
        return Err(AppError::NotFound("Çalıştırılabilir dosya".into()));
    }
    Ok(exe)
}

/// Whether an edited game keeps its folder: the exe still lies in it. A record
/// that names only an `x64` or `bin` is looked at anew, also when it was linked
/// to a store later.
fn keeps_folder(game: &Game, exe: &Path) -> bool {
    let kept = Path::new(&game.install_dir);
    exe.starts_with(kept) && !scanner::is_engine_dir(&scanner::name_of(kept))
}

/// The folder of an edited game after a new look `found` one: never a smaller
/// one than it has, as long as the exe lies in that.
fn folder_after(game: &Game, exe: &Path, found: String) -> String {
    let kept = Path::new(&game.install_dir);
    if exe.starts_with(kept) && !kept.starts_with(&found) { game.install_dir.clone() } else { found }
}

fn parent_dir(exe: &Path) -> String {
    exe.parent().unwrap_or(exe).to_string_lossy().into_owned()
}

/// Launch arguments as they are stored: what the user typed, once it parses.
fn checked_launch_args(raw: &str) -> AppResult<String> {
    let raw = raw.trim();
    launcher::parse_launch_args(raw)?;
    Ok(raw.to_owned())
}

/// `path` as it is stored in the list of hidden folders. Refused when hiding
/// it would hide more than one wrong result: a whole drive, or a folder that
/// holds another game of the library. `but` = the game being hidden itself.
fn hideable(path: &str, games: &[Game], but: Option<&str>) -> AppResult<String> {
    let refused = |message: &str, code: &str| AppError::InvalidCoded { message: message.into(), code: ErrorCode::new(code) };
    let trimmed = path.trim().trim_end_matches(['\\', '/']);
    let folder = Path::new(trimmed);
    if trimmed.chars().any(char::is_control) || !folder.is_absolute() || folder.file_name().is_none() {
        return Err(refused("Yoksayılacak klasör tam bir klasör yolu olmalı", "library.ignoreInvalid"));
    }
    let key = scanner::path_key(trimmed);
    let inside = |game: &Game| {
        let dir = scanner::path_key(&game.install_dir);
        dir == key || dir.strip_prefix(&key).is_some_and(|rest| rest.starts_with('\\'))
    };
    if games.iter().any(|g| Some(g.id.as_str()) != but && inside(g)) {
        return Err(refused("Bu klasörde kütüphanedeki başka bir oyun var; yoksayılamaz", "library.ignoreHoldsGames"));
    }
    Ok(trimmed.to_owned())
}

/// The install among `folders` that `exe` lies in, taken off the list.
fn take_owed(folders: &mut Vec<String>, exe: &str) -> bool {
    let exe = scanner::path_key(exe);
    let place = folders.iter().position(|folder| exe.strip_prefix(&scanner::path_key(folder)).is_some_and(|rest| rest.starts_with('\\')));
    place.map(|at| folders.remove(at)).is_some()
}

fn clean_title(title: &str, exe: &Path) -> String {
    let title = title.trim();
    if title.is_empty() {
        exe.file_stem().map(|s| scanner::title_from_folder(&s.to_string_lossy())).unwrap_or_default()
    } else {
        title.chars().take(200).collect()
    }
}

impl Library {
    pub fn new(
        app: AppHandle,
        db: Db,
        bus: EventBus,
        holders: HeldFolders,
        covers_dir: PathBuf,
        previews_dir: PathBuf,
        manifest_index: PathBuf,
    ) -> AppResult<Self> {
        Ok(Self {
            db,
            bus,
            app,
            tracker: Arc::new(Tracker::default()),
            mover: Mover::default(),
            removals: Removals::default(),
            holders,
            wake: Arc::new(Notify::new()),
            last_game: Arc::new(Notify::new()),
            capture: Arc::new(Capture::default()),
            presence: Arc::new(Presence::default()),
            sgdb: SteamGridDb::new()?,
            shops: ShopWeb::new()?,
            store: ArtworkStore::new(covers_dir),
            steam: SteamWeb::new()?,
            manifest_index: Arc::new(manifest_index),
            artwork_queue: Arc::new(tokio::sync::Mutex::new(())),
            batch_running: Arc::new(AtomicBool::new(false)),
            discovery_turn: Arc::new(tokio::sync::Mutex::new(())),
            steam_turn: Arc::new(tokio::sync::Mutex::new(())),
            steam_unreadable: Arc::new(AtomicBool::new(false)),
            pcgw: PcgwWeb::new()?,
            pcgw_turn: Arc::new(tokio::sync::Mutex::new(())),
            previews: PreviewStore::new(previews_dir),
            shots: Arc::new(Mutex::new(HashMap::new())),
            thumb_turns: Arc::new(Semaphore::new(THUMBS_AT_ONCE)),
            viewer_turn: Arc::new(Semaphore::new(1)),
            shortcut_turn: Arc::new(tokio::sync::Mutex::new(())),
            shortcuts_owed: Arc::new(Mutex::new(Vec::new())),
        })
    }

    fn emit<S: serde::Serialize + Clone>(&self, event: &str, payload: S) {
        if let Err(err) = self.app.emit(event, payload) {
            tracing::warn!(error = %err, event, "could not emit event");
        }
    }

    fn changed(&self) {
        self.capture.generation.fetch_add(1, Ordering::SeqCst);
        self.last_game.notify_one();
        self.emit(LIBRARY_CHANGED_EVENT, ());
    }

    async fn game(&self, id: &str) -> AppResult<Game> {
        let id = id.to_owned();
        self.db.run(move |c| repo::get_game(c, &id)).await
    }

    // ── Library records ──────────────────────────────────────────────────

    pub async fn list(&self) -> AppResult<Vec<Game>> {
        self.db.run(|c| repo::list_games(c)).await
    }

    /// Scans `path` and remembers it as a scan root. Writes no games.
    pub async fn scan(&self, path: String) -> AppResult<ScanReport> {
        let root = PathBuf::from(path.trim());
        let (mut report, _) = self.look_into(root.clone()).await?;
        let named = self.settle_by_name(&mut report).await;
        let count = |verdict: Verdict| report.candidates.iter().filter(|c| c.verdict == verdict).count();
        // Counts only: no folder of the user's in the log.
        tracing::info!(
            sure = count(Verdict::Sure),
            named,
            unsure = count(Verdict::Unsure),
            no = count(Verdict::No),
            folders = report.folders_checked,
            loose = report.loose_exes.len(),
            limit = report.limit_reached,
            "a folder was scanned for games"
        );
        let root_text = root.to_string_lossy().into_owned();
        self.db.run(move |c| repo::add_scan_root(c, &root_text, unix_now())).await?;
        Ok(report)
    }

    /// Asks the stores for the names of the folders nothing else tells about; a
    /// known game's makes the folder a game. How many it did.
    async fn settle_by_name(&self, report: &mut ScanReport) -> usize {
        let mut open: Vec<_> = report.candidates.iter_mut().filter(|c| c.ask_name).collect();
        let names: Vec<String> = open.iter().map(|c| c.title.clone()).collect();
        let known = name_check::known_games(&self.shops, &self.manifest_index, &names).await;
        let mut named = 0;
        for (candidate, _) in open.iter_mut().zip(known).filter(|(_, known)| *known) {
            candidate.verdict = Verdict::Sure;
            named += 1;
        }
        named
    }

    /// The games in `root`, by the library's exes, the folders the user hid and
    /// the user's own folders of this PC, which are never a game themselves;
    /// and those exes, in lower case.
    async fn look_into(&self, root: PathBuf) -> AppResult<(ScanReport, HashSet<String>)> {
        let (known, hidden) = self
            .db
            .run(|c| {
                let hidden: HashSet<String> = repo::list_ignored_paths(c)?.iter().map(|p| scanner::path_key(&p.path)).collect();
                Ok((repo::known_exe_paths(c)?.into_iter().collect::<HashSet<_>>(), hidden))
            })
            .await?;
        blocking(move || {
            if !root.is_absolute() || !root.is_dir() {
                return Err(AppError::NotFound("Klasör".into()));
            }
            let personal: HashSet<String> = Fence::of_this_pc().personal.iter().map(|p| scanner::path_key(&p.to_string_lossy())).collect();
            Ok((scanner::scan(&root, &known, &hidden, &personal), known))
        })
        .await
    }

    /// Adds the confirmed scan results; exes already in the library are skipped.
    pub async fn import(&self, games: Vec<NewGame>) -> AppResult<ImportReport> {
        Ok(self.import_games(games).await?.0)
    }

    /// [`Self::import`], with the ids of the games it added.
    async fn import_games(&self, games: Vec<NewGame>) -> AppResult<(ImportReport, Vec<String>)> {
        let requested = games.len();
        let valid = blocking(move || {
            let mut valid = Vec::with_capacity(games.len());
            for game in games {
                let Ok(exe) = existing_exe(&game.exe_path) else { continue };
                let install_dir = if Path::new(&game.install_dir).is_dir() { game.install_dir } else { parent_dir(&exe) };
                valid.push(NewGame {
                    title: clean_title(&game.title, &exe),
                    exe_path: exe.to_string_lossy().into_owned(),
                    install_dir,
                });
            }
            Ok(valid)
        })
        .await?;
        let (mut report, ids) = self.db.run(move |c| repo::insert_games(c, &valid, unix_now())).await?;
        // Entries dropped by validation (exe gone, not an .exe) count as skipped too.
        report.skipped = requested.saturating_sub(report.added);
        self.changed();
        self.discover_in_background(ids.clone());
        self.fetch_artwork_in_background(ids.clone());
        self.shortcut_for_picked(ids.clone());
        Ok((report, ids))
    }

    /// A game was installed into (or put in) `folder` (`DomainEvent::
    /// GameInstalled`): the one the library has already, one clear game that is
    /// added as `title`, or the user's to pick from the scan preview
    /// (`installed::judge`). Answers with `DomainEvent::InstalledGameAdded`.
    /// Adds no scan root. `wants_shortcut`: the game gets one on the desktop,
    /// also when the user picks it later.
    async fn installed_game(&self, completed_id: i64, folder: String, title: String, wants_shortcut: bool) {
        let (outcome, game_id) = self.add_installed(folder.clone(), title).await.unwrap_or_else(|err| {
            tracing::warn!(error = %err, completed_id, "could not look at an installed game");
            (InstallLibraryOutcome::Pick, None)
        });
        tracing::info!(completed_id, ?outcome, "an installed game was looked at");
        self.bus.publish(DomainEvent::InstalledGameAdded { completed_id, outcome, game_id: game_id.clone() });
        match game_id {
            _ if !wants_shortcut => {}
            Some(id) => self.shortcut_after_install(id).await,
            None => self.shortcuts_owed().push(folder),
        }
    }

    async fn add_installed(&self, folder: String, title: String) -> AppResult<(InstallLibraryOutcome, Option<String>)> {
        let games = self.list().await?;
        let root = PathBuf::from(&folder);
        let (report, known) = self.look_into(root.clone()).await?;
        let loose = blocking(move || Ok(installed::loose_exe(&root, &known))).await?;
        let games: Vec<installed::Known<'_>> =
            games.iter().map(|g| installed::Known { id: &g.id, title: &g.title, install_dir: &g.install_dir, exe_path: &g.exe_path }).collect();
        let game = match installed::judge(&folder, &title, &games, &report, loose) {
            installed::Verdict::Already(id) => return Ok((InstallLibraryOutcome::Already, Some(id))),
            installed::Verdict::Pick => return Ok((InstallLibraryOutcome::Pick, None)),
            installed::Verdict::Add(game) => game,
        };
        let (_, ids) = self.import_games(vec![game]).await?;
        Ok(match ids.into_iter().next() {
            Some(id) => (InstallLibraryOutcome::Added, Some(id)),
            None => (InstallLibraryOutcome::Pick, None),
        })
    }

    pub async fn add_manual(&self, title: String, exe_path: String) -> AppResult<Game> {
        let exe = blocking(move || existing_exe(&exe_path)).await?;
        let install_dir = self.folder_of_game(&exe, None).await?;
        let game = NewGame { title: clean_title(&title, &exe), exe_path: exe.to_string_lossy().into_owned(), install_dir };
        let (_, ids) = self.db.run(move |c| repo::insert_games(c, &[game], unix_now())).await?;
        let Some(id) = ids.into_iter().next() else {
            return Err(AppError::Conflict("Bu oyun zaten kütüphanede".into()));
        };
        self.changed();
        self.discover_in_background(vec![id.clone()]);
        self.fetch_artwork_in_background(vec![id.clone()]);
        self.shortcut_for_picked(vec![id.clone()]);
        self.game(&id).await
    }

    /// The whole game's folder for an `.exe` the user picked (`scanner::
    /// game_root`). `id`: the game's own record, when it has one.
    async fn folder_of_game(&self, exe: &Path, id: Option<&str>) -> AppResult<String> {
        let others = self.paths_of_others(id.unwrap_or_default()).await?;
        let scan_roots: Vec<String> = self.scan_roots().await?.into_iter().map(|root| root.path).collect();
        let exe = exe.to_path_buf();
        blocking(move || {
            let fence = Fence::of_this_pc();
            let root = scanner::game_root(&exe, &|dir| mover::may_be_own(dir, &fence, &scan_roots, &others));
            Ok(root.to_string_lossy().into_owned())
        })
        .await
    }

    pub async fn update(&self, id: String, patch: GamePatch) -> AppResult<Game> {
        self.untouched(&id)?;
        let current = self.game(&id).await?;
        let requested_exe = patch.exe_path.clone();
        let exe = blocking(move || existing_exe(&requested_exe)).await?;
        let title = clean_title(&patch.title, &exe);
        let launch_args = checked_launch_args(&patch.launch_args)?;
        let install_dir = if keeps_folder(&current, &exe) {
            current.install_dir.clone()
        } else {
            let found = self.folder_of_game(&exe, Some(&current.id)).await?;
            folder_after(&current, &exe, found)
        };
        let other_game = title != current.title || install_dir != current.install_dir;
        let renamed = title != current.title;
        let other_exe = exe != Path::new(&current.exe_path);
        let details = GameDetails {
            title,
            exe_path: exe.to_string_lossy().into_owned(),
            install_dir,
            launch_args,
            launch_via_steam: patch.launch_via_steam,
        };
        let game = self
            .db
            .run(move |c| {
                let tx = c.transaction()?;
                if other_game {
                    repo::forget_pcgw(&tx, &id)?;
                }
                let game = repo::update_details(&tx, &id, &details, unix_now())?;
                tx.commit()?;
                Ok(game)
            })
            .await?;
        self.changed();
        self.discover_in_background(Vec::new());
        if renamed {
            // The new name may be the one its pictures are found under.
            self.fetch_artwork_in_background(vec![game.id.clone()]);
        }
        if other_exe {
            self.shortcut_follows(game.id.clone());
        }
        self.game(&game.id).await
    }

    /// The launch arguments and notes (`None`: as they are); a refused value
    /// changes neither.
    pub async fn update_extras(&self, id: String, launch_args: Option<String>, notes: Option<String>) -> AppResult<Game> {
        let launch_args = launch_args.as_deref().map(checked_launch_args).transpose()?;
        if notes.as_ref().is_some_and(|notes| notes.chars().count() > MAX_NOTES_CHARS) {
            return Err(AppError::InvalidCoded {
                message: format!("Not en fazla {MAX_NOTES_CHARS} karakter olabilir"),
                code: ErrorCode::with("notes.tooLong", "max", MAX_NOTES_CHARS as u64),
            });
        }
        let game = self.db.run(move |c| repo::set_extras(c, &id, launch_args.as_deref(), notes.as_deref(), unix_now())).await?;
        self.changed();
        Ok(game)
    }

    /// [`Self::discover_steam_ids`] without making the caller wait for the
    /// manifests and the stores' records; what it links is announced
    /// (`changed`). `added`: games just added, announced with
    /// `DomainEvent::GamesAdded` once their ids are filled in.
    fn discover_in_background(&self, added: Vec<String>) {
        let library = self.clone();
        tauri::async_runtime::spawn(async move {
            library.discover_steam_ids().await;
            if !added.is_empty() {
                library.bus.publish(DomainEvent::GamesAdded { game_ids: added });
            }
        });
    }

    /// Fills the missing app ids of Steam games from the local manifests, and
    /// takes the newer last-played dates in them; then looks who packed the
    /// games of no store and reads Steam's playtime. Best effort: a failure
    /// only means the game starts from its `.exe` and keeps the date it has.
    pub async fn discover_steam_ids(&self) {
        let _turn = self.discovery_turn.lock().await;
        if let Err(err) = self.try_discover_steam_ids().await {
            tracing::warn!(error = %err, "could not read Steam app ids");
        }
        if let Err(err) = self.link_store_games().await {
            tracing::warn!(error = %err, "could not read the other stores' records");
        }
        match self.list().await {
            Ok(games) => {
                if let Err(err) = self.find_origins(&games).await {
                    tracing::warn!(error = %err, "could not look who packed the games");
                }
                self.take_steam_dates(games).await;
            }
            Err(err) => tracing::warn!(error = %err, "could not list the games"),
        }
        self.take_steam_hours().await;
    }

    async fn try_discover_steam_ids(&self) -> AppResult<()> {
        let missing: Vec<Game> = self.list().await?.into_iter().filter(|g| g.steam_app_id.is_none()).collect();
        let found = blocking(move || {
            Ok(missing
                .into_iter()
                .filter_map(|g| steam::app_id_for(Path::new(&g.install_dir)).map(|app_id| (g.id, app_id)))
                .collect::<Vec<_>>())
        })
        .await?;
        if found.is_empty() {
            return Ok(());
        }
        self.db
            .run(move |c| found.iter().try_for_each(|(id, app_id)| repo::set_steam_app_id(c, id, *app_id)))
            .await?;
        self.changed();
        Ok(())
    }

    /// Who packed the ones of `games` that no store has and where it is not
    /// known yet (`origin`).
    async fn find_origins(&self, games: &[Game]) -> AppResult<()> {
        let unknown: Vec<(String, String)> =
            games.iter().filter(|g| g.store.is_none() && g.origin.is_none()).map(|g| (g.id.clone(), g.install_dir.clone())).collect();
        if unknown.is_empty() {
            return Ok(());
        }
        let (installed, folders) = self.db.run(|c| Ok((repo::installed_downloads(c)?, repo::game_folders(c)?))).await?;
        let found = blocking(move || {
            let of = |dir: &str| origin::of_download(dir, &installed, &folders).or_else(|| origin::in_folder(dir));
            Ok(unknown.into_iter().filter_map(|(id, dir)| of(&dir).map(|origin| (id, dir, origin))).collect::<Vec<_>>())
        })
        .await?;
        if found.is_empty() {
            return Ok(());
        }
        let stored = self
            .db
            .run(move |c| found.iter().try_fold(0u32, |stored, (id, dir, origin)| Ok(stored + u32::from(repo::set_origin(c, id, dir, *origin)?))))
            .await?;
        if stored > 0 {
            tracing::info!(stored, "found who packed some games");
            self.changed();
        }
        Ok(())
    }

    /// Steam's own last-played date for the ones of `games` it has installed,
    /// where it is newer than ours (played without Vanta Deck). Only the date:
    /// the playtime is [`Self::take_steam_hours`].
    async fn take_steam_dates(&self, games: Vec<Game>) {
        let taken = async {
            let dates = blocking(move || Ok(steam::last_played(games.iter().map(|g| (g.id.as_str(), g.install_dir.as_str()))))).await?;
            let now = unix_now();
            self.db
                .run(move |c| dates.iter().try_fold(0u32, |taken, (id, at)| Ok(taken + u32::from(repo::raise_last_played(c, id, *at, now)?))))
                .await
        };
        match taken.await {
            Ok(0) => {}
            Ok(taken) => {
                tracing::info!(taken, "newer last-played dates taken from Steam");
                self.changed();
            }
            Err(err) => tracing::warn!(error = %err, "could not take Steam's last-played dates"),
        }
    }

    // ── Steam's own playtime ─────────────────────────────────────────────

    /// The Steam accounts used on this PC and which of them count.
    pub async fn steam_accounts(&self) -> AppResult<SteamAccounts> {
        let counted = self.db.run(|c| repo::steam_accounts(c)).await?;
        let here = blocking(|| Ok(steam_here())).await?;
        let accounts = here.into_iter().map(|a| SteamAccount { counted: counted.contains(&a.id), id: a.id, name: a.name }).collect();
        Ok(SteamAccounts { accounts, unreadable: self.steam_unreadable.load(Ordering::SeqCst) })
    }

    /// Counts the time of the accounts in `ids` from now on, and only of ones
    /// that are on this PC; reads it at once.
    pub async fn set_steam_accounts(&self, ids: Vec<u32>) -> AppResult<SteamAccounts> {
        let turn = self.steam_turn.lock().await;
        let here = blocking(|| Ok(steam_here())).await?;
        let picked: Vec<u32> = here.iter().map(|a| a.id).filter(|id| ids.contains(id)).collect();
        let count = picked.len();
        let other = self
            .db
            .run(move |c| {
                let tx = c.transaction()?;
                let other = repo::set_steam_accounts(&tx, &picked)?;
                tx.commit()?;
                Ok(other)
            })
            .await?;
        let rose = self.read_steam_hours().await.unwrap_or_else(|err| {
            // The choice is stored; the next look reads the hours.
            tracing::warn!(error = %err, "could not take Steam's playtime");
            false
        });
        drop(turn);
        if other {
            tracing::info!(count, "another choice of Steam accounts whose playtime counts");
        }
        if other || rose {
            self.changed();
        }
        self.steam_accounts().await
    }

    /// What Steam's files say about the playtime of the picked accounts, if
    /// there are any. Best effort.
    async fn take_steam_hours(&self) {
        let _turn = self.steam_turn.lock().await;
        match self.read_steam_hours().await {
            Ok(true) => self.changed(),
            Ok(false) => {}
            Err(err) => tracing::warn!(error = %err, "could not take Steam's playtime"),
        }
    }

    /// Whether a game's number rose. The caller holds `steam_turn`.
    async fn read_steam_hours(&self) -> AppResult<bool> {
        let (accounts, wanted) = self.db.run(|c| Ok((repo::steam_accounts(c)?, repo::steam_apps(c)?))).await?;
        if accounts.is_empty() {
            self.steam_unreadable.store(false, Ordering::SeqCst);
            return Ok(false);
        }
        let read = blocking(move || {
            // No game of Steam's in the library: its files stay closed.
            let root = if wanted.is_empty() { None } else { store_roots::steam_root() };
            Ok(root.map(|root| steam_hours::read(&root, &accounts, &wanted)))
        })
        .await?;
        self.steam_unreadable.store(read.as_ref().is_some_and(|read| !read.whole), Ordering::SeqCst);
        let minutes = read.map(|read| read.minutes).unwrap_or_default();
        let rose = self
            .db
            .run(move |c| {
                let tx = c.transaction()?;
                let rose = repo::set_steam_minutes(&tx, &minutes)?;
                tx.commit()?;
                Ok(rose)
            })
            .await?;
        if rose {
            tracing::info!("newer playtime taken from Steam");
        }
        Ok(rose)
    }

    // ── Other stores (Step 16 F1) ────────────────────────────────────────

    /// "Mağazalardan bul": what every store lists that the library has not.
    /// Reads the stores' records and the games' folders (for the `.exe`);
    /// writes nothing and starts no store.
    pub async fn find_store_games(&self) -> AppResult<StoreFind> {
        let library = self.list().await?;
        let find = blocking(move || Ok(stores::preview(stores::read_all(&ThisPc), &library, &stores::exe_for))).await?;
        let lines: Vec<String> = find.stores.iter().map(|s| format!("{}:{:?}:{}", s.store.as_str(), s.state, s.found)).collect();
        tracing::info!(stores = ?lines, new = find.games.len(), "store records read");
        Ok(find)
    }

    /// Adds the picked store games. The webview sends only `(store, id)`: the
    /// records are read again here and the folder and `.exe` come from them.
    pub async fn import_store_games(&self, keys: Vec<StoreKey>) -> AppResult<ImportReport> {
        let requested = keys.len();
        let picked: HashSet<StoreKey> = keys.into_iter().filter(|k| k.store.is_id(&k.store_id)).collect();
        let games = blocking(move || {
            let wanted: HashSet<Store> = picked.iter().map(|k| k.store).collect();
            let mut games = Vec::with_capacity(picked.len());
            for store in Store::ALL.into_iter().filter(|s| wanted.contains(s)) {
                let Shelf::Read(records) = stores::read(store, &ThisPc) else { continue };
                for record in records {
                    if !picked.contains(&StoreKey { store, store_id: record.store_id.clone() }) {
                        continue;
                    }
                    let Some(exe) = stores::exe_for(&record) else { continue };
                    let exe_ok = exe.is_absolute() && exe.extension().is_some_and(|e| e.eq_ignore_ascii_case("exe"));
                    // An Xbox package may not let us look in; every other `.exe` must be there.
                    if !exe_ok || (store != Store::Xbox && !exe.is_file()) {
                        continue;
                    }
                    games.push(NewStoreGame {
                        game: NewGame {
                            title: record.title.chars().take(200).collect(),
                            exe_path: exe.to_string_lossy().into_owned(),
                            install_dir: record.install_dir.to_string_lossy().into_owned(),
                        },
                        store,
                        store_id: record.store_id,
                        via_store: store.starts_through_store(),
                    });
                }
            }
            Ok(games)
        })
        .await?;
        let (mut report, ids) = self.db.run(move |c| repo::insert_store_games(c, &games, unix_now())).await?;
        report.skipped = requested.saturating_sub(report.added);
        tracing::info!(added = report.added, skipped = report.skipped, "store games added");
        self.changed();
        self.discover_in_background(ids.clone());
        // Its store may have put a game that is back into another folder.
        ids.iter().for_each(|id| self.shortcut_follows(id.clone()));
        self.fetch_artwork_in_background(ids);
        Ok(report)
    }

    /// "<Mağaza> üzerinden başlat" on the game's page: Steam, Epic and
    /// Ubisoft Connect only (GOG starts from its `.exe`, Xbox only through Windows).
    pub async fn set_launch_via_store(&self, id: String, enabled: bool) -> AppResult<Game> {
        self.untouched(&id)?;
        let game = self.game(&id).await?;
        let store = game.store.filter(|s| s.has_switch()).ok_or_else(|| AppError::InvalidInput("Bu oyun bir mağaza üzerinden başlatılamaz".into()))?;
        let game = self.db.run(move |c| repo::set_launch_via_store(c, &id, store == Store::Steam, enabled, unix_now())).await?;
        self.changed();
        Ok(game)
    }

    /// Library games a folder scan added that a store lists take that store
    /// (its id, never its launch): Steam's are found by `discover_steam_ids`.
    async fn link_store_games(&self) -> AppResult<()> {
        let unlinked: Vec<Game> = self.list().await?.into_iter().filter(|g| g.store.is_none()).collect();
        if unlinked.is_empty() {
            return Ok(());
        }
        let links = blocking(move || {
            let mut links = Vec::new();
            for store in Store::ALL.into_iter().filter(|s| *s != Store::Steam) {
                let Shelf::Read(records) = stores::read(store, &ThisPc) else { continue };
                for record in records {
                    if let Some(game) = unlinked.iter().find(|g| stores::is_same_game(&record, g)) {
                        links.push((game.id.clone(), store, record.store_id));
                    }
                }
            }
            Ok(links)
        })
        .await?;
        if links.is_empty() {
            return Ok(());
        }
        let linked = self
            .db
            .run(move |c| {
                let mut linked = 0usize;
                for (id, store, store_id) in &links {
                    linked += usize::from(repo::link_store(c, id, *store, store_id)?);
                }
                Ok(linked)
            })
            .await?;
        if linked > 0 {
            tracing::info!(linked, "scanned games were found in a store's records");
            self.changed();
        }
        Ok(())
    }

    pub async fn set_favorite(&self, id: String, favorite: bool) -> AppResult<Game> {
        let game = self.db.run(move |c| repo::set_favorite(c, &id, favorite, unix_now())).await?;
        self.emit(LIBRARY_GAME_CHANGED_EVENT, &game);
        Ok(game)
    }

    /// "Oynuyorum / Bitirdim / Bıraktım" (Step 16.19): only ever the user's choice.
    pub async fn set_play_state(&self, id: String, state: Option<PlayState>) -> AppResult<Game> {
        let game = self.db.run(move |c| repo::set_play_state(c, &id, state, unix_now())).await?;
        self.emit(LIBRARY_GAME_CHANGED_EVENT, &game);
        Ok(game)
    }

    /// Are these the same game? Joined copies show one playtime (`copies`).
    pub async fn answer_copies(&self, id: String, others: Vec<String>, same: bool) -> AppResult<()> {
        self.db
            .run(move |c| {
                let tx = c.transaction()?;
                repo::answer_copies(&tx, &id, &others, same, unix_now())?;
                tx.commit()?;
                Ok(())
            })
            .await?;
        // Every joined copy shows another time now.
        self.changed();
        Ok(())
    }

    /// Forgets the game: its record and cached artwork; its hours are kept
    /// (`repo::Hours`), and so are its notes. The game's own files on disk are never touched.
    pub async fn remove(&self, id: String) -> AppResult<()> {
        let removed = {
            // Asked once the turn is there: the game may have started meanwhile.
            let _turn = self.shortcut_turn.lock().await;
            self.removable(&id)?;
            self.forget_in_turn(id).await?
        };
        self.forget_cached(removed).await
    }

    async fn forget_record(&self, id: String) -> AppResult<Game> {
        // A shortcut being written meanwhile would stay without its record.
        let _turn = self.shortcut_turn.lock().await;
        self.forget_in_turn(id).await
    }

    /// The caller holds `shortcut_turn`.
    async fn forget_in_turn(&self, id: String) -> AppResult<Game> {
        let (removed, link) = self
            .db
            .run(move |c| {
                let tx = c.transaction()?;
                let link = repo::shortcut_path(&tx, &id)?;
                let removed = repo::remove_game(&tx, &id, Hours::Keep, unix_now())?;
                tx.commit()?;
                Ok((removed, link))
            })
            .await?;
        self.drop_shortcut(link, removed.id.clone()).await;
        Ok(removed)
    }

    fn removable(&self, id: &str) -> AppResult<()> {
        self.untouched(id)?;
        // Its exit must still be recorded and announced (cloud save listens).
        if self.tracker.is_busy(id) {
            return Err(AppError::Conflict("Oyun çalışırken listeden çıkarılamaz".into()));
        }
        Ok(())
    }

    /// What is left of a game whose record is gone: its scan ids and cached pictures.
    async fn forget_cached(&self, removed: Game) -> AppResult<()> {
        self.scanned().remove(&removed.id);
        let (store, previews) = (self.store.clone(), self.previews.clone());
        blocking(move || {
            store.discard_game(&removed.id);
            previews.discard(&screenshots::scan(&Roots::of_this_pc(), &removed.title, removed.steam_app_id));
            Ok(())
        })
        .await?;
        self.changed();
        Ok(())
    }

    pub async fn open_folder(&self, id: String) -> AppResult<()> {
        let game = self.game(&id).await?;
        blocking(move || {
            let dir = PathBuf::from(&game.install_dir);
            let dir = if dir.is_dir() { dir } else { PathBuf::from(parent_dir(Path::new(&game.exe_path))) };
            launcher::open_folder(&dir)
        })
        .await
    }

    /// The game's folder selected in Explorer, in the folder around it: the
    /// way out when Vanta could not delete it (see `uninstall`).
    pub async fn reveal_folder(&self, id: String) -> AppResult<()> {
        let game = self.game(&id).await?;
        blocking(move || {
            tauri_plugin_opener::reveal_item_in_dir(&game.install_dir).map_err(|err| {
                tracing::warn!(error = %err, "could not show a game's folder in Explorer");
                AppError::NotFound("Oyun klasörü".into())
            })
        })
        .await
    }

    pub async fn scan_roots(&self) -> AppResult<Vec<ScanRoot>> {
        self.db.run(|c| repo::list_scan_roots(c)).await
    }

    /// Forgets a scanned folder; nothing on the disk is touched. Returns what is left.
    pub async fn remove_scan_root(&self, id: i64) -> AppResult<Vec<ScanRoot>> {
        self.db.run(move |c| repo::remove_scan_root(c, id)).await
    }

    // ── Folders that are not games ───────────────────────────────────────

    pub async fn ignored_paths(&self) -> AppResult<Vec<IgnoredPath>> {
        self.db.run(|c| repo::list_ignored_paths(c)).await
    }

    /// "Not a game" for a scan result: later scans leave the folder out.
    pub async fn ignore_path(&self, path: String) -> AppResult<Vec<IgnoredPath>> {
        self.db
            .run(move |c| {
                let path = hideable(&path, &repo::list_games(c)?, None)?;
                repo::add_ignored_path(c, &path, unix_now())?;
                repo::list_ignored_paths(c)
            })
            .await
    }

    /// "Not a game" for a library entry: its record goes with its hours, and
    /// its folder is hidden from scans, both or neither.
    pub async fn ignore_game(&self, id: String) -> AppResult<Vec<IgnoredPath>> {
        let _turn = self.shortcut_turn.lock().await;
        self.removable(&id)?;
        let (removed, left, link) = self
            .db
            .run(move |c| {
                let tx = c.transaction()?;
                let link = repo::shortcut_path(&tx, &id)?;
                let path = hideable(&repo::get_game(&tx, &id)?.install_dir, &repo::list_games(&tx)?, Some(&id))?;
                repo::add_ignored_path(&tx, &path, unix_now())?;
                let removed = repo::remove_game(&tx, &id, Hours::Forget, unix_now())?;
                let left = repo::list_ignored_paths(&tx)?;
                tx.commit()?;
                Ok((removed, left, link))
            })
            .await?;
        self.drop_shortcut(link, removed.id.clone()).await;
        self.forget_cached(removed).await?;
        Ok(left)
    }

    pub async fn unignore_path(&self, id: i64) -> AppResult<Vec<IgnoredPath>> {
        self.db.run(move |c| repo::remove_ignored_path(c, id)).await
    }

    // ── Desktop shortcut ─────────────────────────────────────────────────

    /// Whether the shortcut Vanta made for game `id` is still where it was put,
    /// and starts this copy of Vanta.
    pub async fn has_shortcut(&self, id: String) -> AppResult<bool> {
        let key = id.clone();
        let Some(path) = self.db.run(move |c| repo::shortcut_path(c, &key)).await? else { return Ok(false) };
        blocking(move || Ok(shortcut::starts_here(Path::new(&path), &std::env::current_exe()?, &id))).await
    }

    /// Puts a shortcut for game `id` on the desktop, or takes the one Vanta
    /// made away. Returns whether there is one now.
    pub async fn set_shortcut(&self, id: String, on: bool) -> AppResult<bool> {
        let _turn = self.shortcut_turn.lock().await;
        let game = self.game(&id).await?;
        let key = id.clone();
        if !on {
            // Not there: the user deleted, renamed or moved it, or it goes now.
            let Some(path) = self.db.run(move |c| repo::shortcut_path(c, &key)).await? else { return Ok(false) };
            let game_id = id.clone();
            blocking(move || Ok(shortcut::remove(Path::new(&path), &game_id)?)).await?;
            self.db.run(move |c| repo::set_shortcut_path(c, &id, None)).await?;
            tracing::info!(game_id = %game.id, "a desktop shortcut was taken away");
            return Ok(false);
        }
        if self.has_shortcut(id.clone()).await? {
            return Ok(true);
        }
        let desktop = self.app.path().desktop_dir()?;
        let link = {
            let key = key.clone();
            self.db.run(move |c| repo::shortcut_path(c, &key)).await?.map(PathBuf::from)
        };
        let path = blocking(move || {
            let wanted = Wanted { id: &game.id, title: &game.title, exe: Path::new(&game.exe_path) };
            let program = std::env::current_exe()?;
            match link {
                Some(link) if shortcut::take_over(&link, &program, wanted)? => Ok(link),
                _ => shortcut::create(&desktop, &program, wanted),
            }
        })
        .await?;
        let text = path.to_string_lossy().into_owned();
        self.db.run(move |c| repo::set_shortcut_path(c, &key, Some(&text))).await?;
        tracing::info!(game_id = %id, "a desktop shortcut was made");
        Ok(true)
    }

    /// The shortcut asked for with an install: no page waits for it, so a
    /// failure is told with a notification.
    async fn shortcut_after_install(&self, id: String) {
        let Err(err) = self.set_shortcut(id.clone(), true).await else {
            // The game's page may be open already, and showed none.
            return self.changed();
        };
        tracing::warn!(error = %err, game_id = %id, "could not make the shortcut asked for with an install");
        if let Ok(game) = self.game(&id).await {
            let (title, text) = tray_play::no_shortcut_text(self.locale(), &game.title);
            toast::show(&self.app, title, text, shell::open_library);
        }
    }

    fn shortcuts_owed(&self) -> MutexGuard<'_, Vec<String>> {
        self.shortcuts_owed.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Games just came into the library: one of them may be what the user was
    /// to pick after an install that asked for a shortcut.
    fn shortcut_for_picked(&self, ids: Vec<String>) {
        if ids.is_empty() || self.shortcuts_owed().is_empty() {
            return;
        }
        let library = self.clone();
        tauri::async_runtime::spawn(async move {
            for id in ids {
                let Ok(game) = library.game(&id).await else { continue };
                let owed = take_owed(&mut library.shortcuts_owed(), &game.exe_path);
                if owed {
                    library.shortcut_after_install(id).await;
                }
            }
        });
    }

    /// The game is not on this PC any more, its entry stays: its shortcut
    /// goes. Best effort.
    async fn shortcut_goes(&self, id: String) {
        if let Err(err) = self.set_shortcut(id, false).await {
            tracing::warn!(error = %err, "could not delete the desktop shortcut of a removed game");
        }
    }

    /// Another program starts game `id` now (it moved, or was edited): its
    /// shortcut shows that one's picture. Best effort.
    fn shortcut_follows(&self, id: String) {
        let library = self.clone();
        tauri::async_runtime::spawn(async move {
            if let Err(err) = library.renew_shortcut(id.clone()).await {
                tracing::warn!(error = %err, game_id = %id, "could not renew a desktop shortcut");
            }
        });
    }

    async fn renew_shortcut(&self, id: String) -> AppResult<()> {
        let _turn = self.shortcut_turn.lock().await;
        let key = id.clone();
        let Some(path) = self.db.run(move |c| repo::shortcut_path(c, &key)).await? else { return Ok(()) };
        let game = self.game(&id).await?;
        blocking(move || {
            let wanted = Wanted { id: &game.id, title: &game.title, exe: Path::new(&game.exe_path) };
            shortcut::rewrite(Path::new(&path), &std::env::current_exe()?, wanted)
        })
        .await?;
        Ok(())
    }

    /// The record of game `id` is gone: so is its shortcut (`link`).
    async fn drop_shortcut(&self, link: Option<String>, id: String) {
        let Some(path) = link else { return };
        let gone = blocking(move || Ok(shortcut::remove(Path::new(&path), &id)?)).await;
        if let Err(err) = gone {
            tracing::warn!(error = %err, "could not delete the desktop shortcut of a removed game");
        }
    }

    // ── Moving to another drive ──────────────────────────────────────────

    /// Refuses an action on a game whose folder is being moved or removed right now.
    fn untouched(&self, id: &str) -> AppResult<()> {
        if self.removals.is_removing(id) {
            return Err(UninstallError::InProgress.into());
        }
        if self.mover.is_moving(id) { Err(MoveError::InProgress.into()) } else { Ok(()) }
    }

    /// Moves the game's folder into `target_parent` (see `mover`). While it
    /// runs the game cannot be started, edited or removed: it holds the same
    /// reservation a launch takes, so it is not captured as running either.
    pub async fn move_game(&self, id: String, target_parent: String) -> AppResult<GameMoveReport> {
        let report = self.moved_game(id, target_parent).await?;
        self.shortcut_follows(report.game.id.clone());
        Ok(report)
    }

    async fn moved_game(&self, id: String, target_parent: String) -> AppResult<GameMoveReport> {
        let game = self.game(&id).await?;
        if mover::is_steam_managed(&game) {
            return Err(MoveError::Steam.into());
        }
        if game.store == Some(Store::Xbox) {
            return Err(MoveError::Xbox.into());
        }
        if self.removals.is_removing(&game.id) {
            return Err(UninstallError::InProgress.into());
        }
        let slot = self.mover.begin(&game.id, &game.title)?;
        if !self.tracker.try_reserve(&game.id) {
            return Err(MoveError::Running.into());
        }
        let reservation = Reservation { tracker: self.tracker.clone(), game_id: game.id.clone() };
        let others = self.paths_of_others(&game.id).await?;
        let library = self.clone();
        blocking(move || {
            // Both are given back when the work ends, whichever way.
            let (slot, _reservation) = (slot, reservation);
            let route = mover::plan(&game.install_dir, &target_parent, &Fence::of_this_pc(), &others)?;
            if mover::holds_others(&game, &route.source) {
                return Err(MoveError::SourceShared.into());
            }
            match sysinfo::System::new() {
                Ok(mut system) => {
                    if mover::runs_inside(&tracker::snapshot(&mut system), &game, &route.source) {
                        return Err(MoveError::Running.into());
                    }
                }
                Err(err) => tracing::warn!(error = %err, "process table unavailable before a move"),
            }
            mover::held_back(&route, &library.holders.current()?)?;
            tracing::info!(game_id = %game.id, "moving a game to another folder");
            // The store's own record keeps the old folder: from now on the exe starts it.
            let store_launch_off = game.launch_via_store && mover::store_record_left_behind(game.store);
            let mut stored = None;
            let emit = |progress: &mover::MoveProgress| library.emit(GAME_MOVE_EVENT, progress.clone());
            let moved = mover::transfer(&game.id, &route, slot.cancel_flag(), &mover::free_space, &emit, |dest| {
                let exe = [Path::new(&game.install_dir), route.source.as_path()]
                    .into_iter()
                    .find_map(|old| mover::relocated(&game.exe_path, old, dest))
                    // An exe outside the folder did not move.
                    .unwrap_or_else(|| PathBuf::from(&game.exe_path));
                let (dir, exe) = (dest.to_string_lossy(), exe.to_string_lossy());
                // On the disk before the original goes: a power cut must not
                // bring back a record that points at the deleted folder.
                stored = Some(library.db.run_blocking(|c| db::durably(c, |c| repo::relocate_game(c, &game, &dir, &exe, store_launch_off, unix_now())))?);
                library.changed();
                Ok(())
            })
            .inspect_err(|err| tracing::info!(game_id = %game.id, error = %err, "the game was not moved"))?;
            tracing::info!(game_id = %game.id, files = moved.files, bytes = moved.bytes, leftover = moved.leftover.is_some(), "game moved");
            let text = |path: &Path| path.to_string_lossy().into_owned();
            for from in mover::old_spellings(&game.install_dir, &route) {
                library.bus.publish(DomainEvent::GameFolderMoved { from, to: text(&route.dest) });
            }
            Ok(GameMoveReport {
                game: stored.ok_or(MoveError::RecordChanged)?,
                moved_bytes: moved.bytes,
                moved_files: moved.files,
                skipped_links: moved.skipped_links,
                source_cleanup_warning: moved.leftover.map(|dir| dir.to_string_lossy().into_owned()),
                store_launch_turned_off: store_launch_off,
            })
        })
        .await
    }

    pub fn cancel_move(&self, id: &str) -> AppResult<()> {
        if self.mover.cancel(id) { Ok(()) } else { Err(AppError::NotFound("Süren taşıma".into())) }
    }

    /// Folders and exes of every other game of the library.
    async fn paths_of_others(&self, id: &str) -> AppResult<Vec<String>> {
        Ok(self.list().await?.into_iter().filter(|g| g.id != id).flat_map(|g| [g.install_dir, g.exe_path]).collect())
    }

    // ── Removing from the disk ───────────────────────────────────────────

    /// How this game would be removed, what goes with it and what has to end
    /// first (see `uninstall`). `measured`: the folder is walked too; a dialog
    /// that only waits asks without.
    pub async fn uninstall_plan(&self, id: String, measured: bool) -> AppResult<UninstallPlan> {
        let game = self.game(&id).await?;
        let planned = match self.untouched(&id) {
            Ok(()) => self.uninstall_plan_of(game, measured).await,
            Err(err) => Err(err),
        };
        let plan = planned.inspect_err(|err| log_refusal(&id, err))?;
        if let Some(wait) = plan.waits_for.as_ref().filter(|_| measured) {
            // A name is logged under a key the diagnostics mask (`core::redact`).
            let file = if let Wait::Program { name } = wait { name.as_str() } else { "" };
            tracing::info!(game_id = %id, program = !file.is_empty(), %file, "a removal waits for something to end");
        }
        Ok(plan)
    }

    async fn uninstall_plan_of(&self, game: Game, measured: bool) -> AppResult<UninstallPlan> {
        let look = if measured { uninstall::plan } else { uninstall::peek };
        let route = self.uninstall_route(game.clone(), look).await?;
        if route.plan.waits_for.is_some() || !matches!(route.plan.method, Method::Own | Method::Folder) {
            return Ok(route.plan);
        }
        blocking(move || {
            // Unknown here is no obstacle yet: the removal itself looks again and refuses then.
            let running = sysinfo::System::new().ok().and_then(|mut system| uninstall::running_program(&tracker::snapshot(&mut system), &game, &route.folder));
            Ok(UninstallPlan { waits_for: running, ..route.plan })
        })
        .await
    }

    async fn uninstall_route(&self, game: Game, look: uninstall::LookAt) -> AppResult<uninstall::Route> {
        let others = self.paths_of_others(&game.id).await?;
        let scan_roots = self.scan_roots().await?.into_iter().map(|root| root.path).collect();
        let holders = self.holders.clone();
        blocking(move || {
            let around = Surroundings { fence: Fence::of_this_pc(), others, scan_roots, held: holders.current()? };
            look(&game, &around, &inno::is_listed)
        })
        .await
    }

    /// Removes the game, only ever from the user's confirmed dialog: `folder`
    /// and `method` are what it showed and must still be true. While it runs
    /// the game cannot be started, edited, moved or forgotten (the same
    /// reservation a launch takes). Its entry leaves the library once no file
    /// and no link is left in the folder; its hours and notes are kept.
    pub async fn uninstall(&self, id: String, folder: String, method: Method) -> AppResult<UninstallReport> {
        self.uninstall_checked(id.clone(), folder, method).await.inspect_err(|err| log_refusal(&id, err))
    }

    async fn uninstall_checked(&self, id: String, folder: String, method: Method) -> AppResult<UninstallReport> {
        let game = self.game(&id).await?;
        self.untouched(&id)?;
        let slot = self.removals.begin(&game, method)?;
        if !self.tracker.try_reserve(&game.id) {
            return Err(UninstallError::Running.into());
        }
        let reservation = Reservation { tracker: self.tracker.clone(), game_id: game.id.clone() };
        // Every gate again; the folder is not walked a second time.
        let route = self.uninstall_route(game.clone(), uninstall::check).await?;
        if route.plan.method != method || route.plan.folder != folder {
            return Err(UninstallError::Changed.into());
        }
        let game_id = game.id.clone();
        let mut report = match method {
            Method::Steam => {
                open_link(steam::uninstall_url(route.steam_app_id.ok_or(UninstallError::Steam)?)).await?;
                self.follow_hand_over(game.id);
                return Ok(UninstallReport::default());
            }
            Method::Windows => {
                open_link("ms-settings:appsfeatures".into()).await?;
                self.follow_hand_over(game.id);
                return Ok(UninstallReport::default());
            }
            Method::Record => UninstallReport { gone: true, ..UninstallReport::default() },
            Method::Own | Method::Folder => {
                let game = game.clone();
                // Both are given back when the work ends, also when the window that asked is gone.
                blocking(move || {
                    let _held = (slot, reservation);
                    let mut system = sysinfo::System::new().map_err(|err| {
                        tracing::warn!(error = %err, "process table unavailable before a removal");
                        UninstallError::Unchecked
                    })?;
                    uninstall::ensure_nothing_runs(&tracker::snapshot(&mut system), &game, &route.folder)?;
                    drop(system);
                    tracing::info!(game_id = %game.id, ?method, "removing a game from the disk");
                    if method == Method::Own { uninstall::run_own(&route) } else { uninstall::delete(&route) }
                })
                .await?
            }
        };
        // Not the whole report: it names files (`core::folder_remove` logs those, under a name the diagnostics mask).
        let UninstallReport { gone, files, left, held, links, .. } = report;
        tracing::info!(game_id = %id, gone, files, left, held, links, "game removal ended");
        if report.gone {
            self.bus.publish(DomainEvent::GameFolderRemoved { folder: folder.clone() });
        }
        if report.nothing_left() {
            let removed = self.forget_record(id).await?;
            self.forget_cached(removed).await?;
            report.record_removed = true;
        } else {
            // The entry stays, the game may not: its shortcut would start nothing.
            if report.gone {
                self.shortcut_goes(game_id).await;
            }
            self.changed();
        }
        Ok(report)
    }

    /// The app is closing: stops a move and waits for its clean-up; a folder
    /// being deleted gets the same moment to finish.
    pub async fn stop_move(&self) {
        self.mover.cancel_any();
        let deadline = tokio::time::Instant::now() + MOVE_STOP_WAIT;
        while !(self.mover.is_idle() && self.removals.is_idle()) && tokio::time::Instant::now() < deadline {
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    }

    // ── Removed (or back) without us ─────────────────────────────────────

    /// Looks whether games were removed in Steam, and whether ones set aside
    /// are back (see `presence`). Returns at once; what changed is announced.
    pub fn look_who_is_gone(&self) {
        let library = self.clone();
        tauri::async_runtime::spawn(async move { library.look_once().await });
    }

    /// Steam or Windows removes the game in its own window and does not say
    /// when it is done: the library looks by itself until it is, or for ten
    /// minutes. After that the next look at the window finds it.
    /// A second hand-over of the same game while one loop follows it adds no
    /// loop; one after that loop ended starts a new one.
    fn follow_hand_over(&self, id: String) {
        self.presence.handed_over().insert(id.clone());
        if !self.presence.following().insert(id.clone()) {
            return;
        }
        let following = Following { presence: self.presence.clone(), game_id: id.clone() };
        let library = self.clone();
        tauri::async_runtime::spawn(async move {
            let _following = following;
            for _ in 0..FOLLOW_LOOKS {
                tokio::time::sleep(FOLLOW_EVERY).await;
                library.look_once().await;
                // Set aside, or forgotten by the user meanwhile.
                if library.list().await.is_ok_and(|games| games.iter().all(|g| g.id != id)) {
                    return;
                }
            }
        });
    }

    async fn look_once(&self) {
        let Ok(_looking) = self.presence.looking.try_lock() else { return };
        self.look_in_turn().await;
    }

    /// The caller holds `presence.looking`.
    async fn look_in_turn(&self) {
        if let Err(err) = self.settle_presence().await {
            tracing::warn!(error = %err, "could not look for removed games");
        }
    }

    async fn settle_presence(&self) -> AppResult<()> {
        let first = self.presence_findings().await?;
        if first.is_empty() {
            return Ok(());
        }
        tokio::time::sleep(LOOK_AGAIN).await;
        let mut agreed = self.presence_findings().await?;
        // A game at work was one thing then and may be another now.
        agreed.retain(|found| first.contains(found));
        if agreed.is_empty() {
            return Ok(());
        }
        let moved: Vec<String> =
            agreed.iter().filter(|found| matches!(found.finding, Finding::Moved { .. })).map(|found| found.game.id.clone()).collect();
        let change = self.db.run(move |c| Ok(Self::record_presence(c, agreed, unix_now()))).await?;
        moved.into_iter().for_each(|id| self.shortcut_follows(id));
        for game in &change.gone {
            self.shortcut_goes(game.id.clone()).await;
        }
        self.changed();
        if change != PresenceChange::default() {
            tracing::info!(gone = change.gone.len(), back = change.back.len(), "games left the library by themselves, or are back");
            self.presence.handed_over().retain(|id| change.gone.iter().all(|game| game.id != *id));
            self.emit(PRESENCE_EVENT, change);
        }
        Ok(())
    }

    /// Nothing is said about a game that runs, moves or is being removed here.
    async fn presence_findings(&self) -> AppResult<Vec<Found>> {
        let (listed, aside) = self.db.run(|c| Ok((repo::list_games(c)?, repo::games_aside(c)?))).await?;
        let handed_over = self.presence.handed_over().clone();
        let mut found = blocking(move || {
            // A store is read only when one of its games could have gone (or come back).
            let read_store = |store: Store| -> Listing {
                match stores::read(store, &ThisPc) {
                    Shelf::Read(games) => Some(games),
                    Shelf::NotInstalled | Shelf::Unreadable => None,
                }
            };
            Ok(presence::look(&listed, &aside, &handed_over, store_roots::steam_root().as_deref(), &read_store))
        })
        .await?;
        found.retain(|f| self.untouched(&f.game.id).is_ok() && !self.tracker.is_busy(&f.game.id));
        Ok(found)
    }

    /// Each game on its own: one that cannot be written leaves the rest alone.
    fn record_presence(c: &mut rusqlite::Connection, found: Vec<Found>, now: i64) -> PresenceChange {
        let mut change = PresenceChange::default();
        for Found { game, finding } in found {
            let written = match &finding {
                Finding::Gone => repo::set_gone(c, &game.id, Some(now)),
                Finding::Back => repo::set_gone(c, &game.id, None),
                Finding::Moved { install_dir, exe_path } => {
                    // The store moved it: its record follows, starting through it stays.
                    repo::relocate_game(c, &game, &install_dir.to_string_lossy(), &exe_path.to_string_lossy(), false, now)
                        .and_then(|_| repo::set_gone(c, &game.id, None))
                }
            };
            match written {
                // A listed game that Steam moved never left: nothing to say.
                Ok(false) => {}
                Ok(true) => {
                    let list = if finding == Finding::Gone { &mut change.gone } else { &mut change.back };
                    list.push(GameName { id: game.id, title: game.title });
                }
                Err(err) => tracing::warn!(error = %err, game_id = %game.id, ?finding, "could not record where the game is now"),
            }
        }
        change
    }

    // ── Playing ──────────────────────────────────────────────────────────

    pub async fn launch(&self, id: String) -> AppResult<GameStatus> {
        let game = self.game(&id).await?;
        self.untouched(&id)?;
        if !self.tracker.try_reserve(&game.id) {
            return Err(AppError::Conflict("Oyun zaten çalışıyor".into()));
        }
        let result = self.start(&game).await;
        if result.is_err() {
            self.tracker.release(&game.id);
        }
        result
    }

    async fn start(&self, game: &Game) -> AppResult<GameStatus> {
        // The session row exists before the process does, so a running game is
        // never left untracked by a database failure.
        let started_at = unix_now();
        let game_id = game.id.clone();
        let session_id =
            self.db.run(move |c| repo::start_session(c, &game_id, started_at, SessionSource::App)).await?;

        // `None`: handed to its store (or to Windows, for an Xbox game).
        let launched = match self.store_target_to_run(game).await {
            Some(LaunchTarget::Link(url)) => open_link(url).await.map(|()| None),
            Some(LaunchTarget::AppsFolder(target)) => open_apps_folder(target).await.map(|()| None),
            None => self.spawn_exe(game).await.map(Some),
        };
        let started = match launched {
            Ok(started) => started,
            Err(err) => {
                if let Err(cleanup) = self.db.run(move |c| repo::delete_session(c, session_id)).await {
                    tracing::warn!(error = %cleanup, "could not drop the session of a failed launch");
                }
                return Err(err);
            }
        };
        let (start, started_at) = match started {
            None | Some(Started::Elevated { pid: None }) => (Start::Awaited, started_at),
            Some(Started::Direct { pid }) => (Start::Pid(pid), started_at),
            Some(Started::Elevated { pid: Some(pid) }) => {
                // The user took a moment on the UAC prompt: play starts now.
                let now = unix_now();
                if let Err(err) = self.db.run(move |c| repo::session_appeared(c, session_id, now)).await {
                    tracing::warn!(error = %err, "could not move the start of an elevated session");
                }
                (Start::Pid(pid), now)
            }
        };
        if start == Start::Awaited
            && let Err(err) = self.db.run(move |c| repo::await_session(c, session_id)).await
        {
            tracing::warn!(error = %err, "could not mark the session as awaiting its game");
        }
        self.tracker.begin(&Launch {
            game_id: &game.id,
            title: &game.title,
            exe_path: &game.exe_path,
            install_dir: &game.install_dir,
            start,
            session_id,
            started_at,
        });
        self.wake.notify_one();
        let store = game.store.map(Store::as_str);
        tracing::info!(game_id = %game.id, ?start, store, elevated = matches!(started, Some(Started::Elevated { .. })), "game launched");
        Ok(self.announce_launch(&game.id, &game.title, started_at, start == Start::Awaited))
    }

    /// Tells the other modules and every window that a game is running, or
    /// (`awaiting`) that someone else was asked to start it.
    fn announce_launch(&self, game_id: &str, title: &str, started_at: i64, awaiting: bool) -> GameStatus {
        self.bus.publish(DomainEvent::GameLaunched { game_id: game_id.to_owned(), title: title.to_owned(), started_at });
        let status = GameStatus { game_id: game_id.to_owned(), running: true, started_at: Some(started_at), awaiting };
        self.emit(GAME_STATUS_EVENT, status.clone());
        self.last_game.notify_one();
        status
    }

    /// Keeps "Play: …" in the tray icon's menu on the game played last: looks
    /// once at the start (nobody waits for it), then after every change
    /// ([`Self::changed`]) and every start of a game.
    pub fn spawn_last_game(&self) {
        let library = self.clone();
        tauri::async_runtime::spawn(async move {
            loop {
                // A game that runs is the last one played, before its session is counted; of two,
                // the one the tray widget puts in front: it has run longest.
                let playing = library.running().into_iter().min_by_key(|status| status.started_at).map(|status| status.game_id);
                match library.db.run(move |c| repo::last_game(c, playing.as_deref())).await {
                    Ok(game) => tray_menu::last_game(&library.app, game.map(|GameName { id, title }| LastGame { id, title })),
                    Err(err) => tracing::warn!(error = %err, "could not read which game was played last"),
                }
                library.last_game.notified().await;
                tokio::time::sleep(LAST_GAME_SETTLES).await;
            }
        });
    }

    /// "Play: …" in the tray icon's menu. While a game runs or this one is
    /// already starting, it only shows the tray widget, which says so.
    async fn play_from_tray(&self, id: String) {
        let game = match self.game(&id).await {
            Ok(game) => game,
            Err(err) => return tracing::warn!(error = %err, game_id = %id, "the game picked in the tray menu is gone"),
        };
        if !self.tracker.is_idle() {
            return tray::open_widget(&self.app);
        }
        self.play_or_tell(game).await;
    }

    /// A game's desktop shortcut was opened: that game starts, whatever else
    /// runs. The user is told when it is not in the library any more.
    async fn play_from_shortcut(&self, id: String) {
        match self.game_here(id.clone()).await {
            Ok(game) => self.play_or_tell(game).await,
            Err(err) => {
                tracing::warn!(error = %err, game_id = %id, "the game of a desktop shortcut was not found");
                let (title, text) = tray_play::missing_text(self.locale());
                toast::show(&self.app, title, text, shell::open_library);
            }
        }
    }

    /// The game, when it is in the library now: a record set aside (its store
    /// removed the game) counts as gone, unless a look finds it back.
    async fn game_here(&self, id: String) -> AppResult<Game> {
        if !self.is_aside(id.clone()).await? {
            return self.game(&id).await;
        }
        // One look at a time: the one going on may be finding it.
        let _looking = self.presence.looking.lock().await;
        if self.is_aside(id.clone()).await? {
            self.look_in_turn().await;
        }
        if self.is_aside(id.clone()).await? { Err(AppError::NotFound("Oyun".into())) } else { self.game(&id).await }
    }

    async fn is_aside(&self, id: String) -> AppResult<bool> {
        self.db.run(move |c| Ok(repo::games_aside(c)?.iter().any(|game| game.id == id))).await
    }

    /// The language of what Rust says itself.
    fn locale(&self) -> Locale {
        let store = self.app.try_state::<AppearanceStore>();
        store.map_or_else(system_locale, |store| store.get().locale(system_locale()))
    }

    /// Starts `game`; one that runs already is shown in the tray widget, and
    /// any other failure is told with a notification.
    async fn play_or_tell(&self, game: Game) {
        let Err(err) = self.launch(game.id.clone()).await else { return };
        let held = self.untouched(&game.id).is_err();
        if matches!(err, AppError::Conflict(_)) && !held {
            return tray::open_widget(&self.app);
        }
        tracing::warn!(error = %err, game_id = %game.id, "could not start a game asked for outside the window");
        if let Some((title, text)) = tray_play::failure_text(self.locale(), &game.title, &err, held) {
            toast::show(&self.app, title, text, shell::open_library);
        }
    }

    /// How this game's store is asked to start it, when it is to be started
    /// that way: Steam and the stores with a switch when it is on, Xbox always.
    async fn store_target_to_run(&self, game: &Game) -> Option<LaunchTarget> {
        if let Some(app_id) = self.steam_app_id_to_run(game).await {
            return Some(LaunchTarget::Link(steam::run_url(app_id)));
        }
        let store = game.store.filter(|s| *s != Store::Steam)?;
        if store != Store::Xbox && !game.launch_via_store {
            return None;
        }
        stores::launch_target(store, game.store_id.as_deref()?)
    }

    /// The app id to hand to Steam, when this game is to be started that way.
    async fn steam_app_id_to_run(&self, game: &Game) -> Option<u32> {
        if !game.launch_via_steam {
            return None;
        }
        if game.steam_app_id.is_some() {
            return game.steam_app_id;
        }
        let dir = PathBuf::from(&game.install_dir);
        blocking(move || Ok(steam::app_id_for(&dir))).await.ok().flatten()
    }

    /// Starts the exe; may wait for the user's answer on the UAC prompt.
    async fn spawn_exe(&self, game: &Game) -> AppResult<Started> {
        let exe = PathBuf::from(&game.exe_path);
        let install_dir = PathBuf::from(&game.install_dir);
        let args = launcher::parse_launch_args(&game.launch_args)?;
        let run_as_admin = game.run_as_admin;
        blocking(move || {
            // The exe's own folder first: most games resolve data relative to it.
            let cwd = match exe.parent() {
                Some(dir) if dir.is_dir() => dir.to_path_buf(),
                _ => install_dir,
            };
            launcher::launch(&Target { exe: &exe, working_dir: &cwd, args: &args }, run_as_admin)
        })
        .await
    }

    pub async fn set_run_as_admin(&self, id: String, enabled: bool) -> AppResult<Game> {
        let game = self.db.run(move |c| repo::set_run_as_admin(c, &id, enabled, unix_now())).await?;
        self.changed();
        Ok(game)
    }

    // ── Settings & passive capture ───────────────────────────────────────

    pub async fn settings(&self) -> AppResult<LibrarySettings> {
        self.db.run(|c| repo::library_settings(c)).await
    }

    pub async fn set_settings(&self, settings: LibrarySettings) -> AppResult<LibrarySettings> {
        self.db.run(move |c| repo::set_library_settings(c, &settings)).await?;
        self.apply_settings(settings);
        Ok(settings)
    }

    /// Reads the stored settings at startup (before the tracker starts).
    pub fn load_settings(&self) -> AppResult<()> {
        let settings = self.db.run_blocking(|c| repo::library_settings(c))?;
        self.apply_settings(settings);
        Ok(())
    }

    fn apply_settings(&self, settings: LibrarySettings) {
        let was = self.capture.enabled.swap(settings.capture_external, Ordering::SeqCst);
        if settings.capture_external && !was {
            self.capture.since.store(unix_now(), Ordering::SeqCst);
            // Wake the tracker loop if it is parked.
            self.wake.notify_one();
        }
        tracing::info!(capture_external = settings.capture_external, "library settings applied");
    }

    /// The library as the passive watcher sees it; rebuilt after changes.
    async fn watcher(&self) -> AppResult<Arc<Watcher>> {
        let generation = self.capture.generation.load(Ordering::SeqCst);
        if let Some((built, watcher)) = self.capture.cached().as_ref()
            && *built == generation
        {
            return Ok(Arc::clone(watcher));
        }
        let watcher = Arc::new(Watcher::new(&self.list().await?));
        // A change during the read leaves an older generation: rebuilt next time.
        *self.capture.cached() = Some((generation, Arc::clone(&watcher)));
        Ok(watcher)
    }

    /// Starts a session for every library game running without one.
    async fn capture_external(&self, procs: &[ProcessInfo], now: i64) {
        let watcher = match self.watcher().await {
            Ok(watcher) => watcher,
            Err(err) => {
                tracing::warn!(error = %err, "could not read the library for passive capture");
                return;
            }
        };
        if watcher.is_empty() {
            return;
        }
        for sighting in watcher.sightings(procs) {
            // The same reservation a launch takes: a game Vanta Deck is
            // starting or already tracks is never captured a second time.
            if !self.tracker.try_reserve(&sighting.game_id) {
                continue;
            }
            let game_id = sighting.game_id.clone();
            if let Err(err) = self.begin_found(sighting, now).await {
                tracing::warn!(error = %err, %game_id, "could not start tracking an outside launch");
                self.tracker.release(&game_id);
            }
        }
    }

    async fn begin_found(&self, sighting: Sighting, now: i64) -> AppResult<()> {
        let Sighting { game_id, title, exe_path, install_dir, started } = sighting;
        let started_at = watcher::found_started_at(started, self.capture.since.load(Ordering::SeqCst), now);
        let id = game_id.clone();
        let session_id =
            self.db.run(move |c| repo::start_session(c, &id, started_at, SessionSource::External)).await?;
        self.tracker.begin(&Launch {
            game_id: &game_id,
            title: &title,
            exe_path: &exe_path,
            install_dir: &install_dir,
            start: Start::Found,
            session_id,
            started_at,
        });
        tracing::info!(%game_id, started_at, "game started outside Vanta Deck; tracking it");
        self.announce_launch(&game_id, &title, started_at, false);
        Ok(())
    }

    pub fn running(&self) -> Vec<GameStatus> {
        self.tracker.running()
    }

    /// What the library is in the middle of (`core::busy`).
    pub fn busy(&self) -> Vec<BusyItem> {
        let item = |kind: BusyKind| move |title: String| BusyItem { kind, title };
        self.tracker.titles().into_iter().map(item(BusyKind::Game)).chain(self.mover.moving().map(item(BusyKind::GameMove))).chain(self.removals.busy()).collect()
    }

    /// Polls the process table every [`tracker::POLL_INTERVAL`] while at
    /// least one game is running, and every [`WATCH_INTERVAL`] for games
    /// started outside Vanta Deck while passive capture is on; parks on a
    /// notification when neither is needed.
    /// Adds the play sessions Cloud Save found on Drive (played on another
    /// PC, or before a clean install) to their game, looks at the games
    /// installed from a download (`DomainEvent::GameInstalled`), and starts the
    /// one picked in the tray menu (`DomainEvent::GameLaunchRequested`) or
    /// opened from the desktop (`DomainEvent::GameShortcutOpened`).
    pub fn spawn_session_listener(&self) {
        let library = self.clone();
        let mut rx = self.bus.subscribe();
        tauri::async_runtime::spawn(async move {
            loop {
                match rx.recv().await {
                    Ok(DomainEvent::PlaySessionsFound { game_id, sessions }) => {
                        let id = game_id.clone();
                        match library.db.run(move |c| repo::import_sessions(c, &id, &sessions)).await {
                            Ok(0) => {}
                            Ok(changed) => {
                                tracing::info!(%game_id, changed, "play sessions from Drive added or completed");
                                library.changed();
                            }
                            Err(err) => tracing::warn!(error = %err, %game_id, "could not add play sessions from Drive"),
                        }
                    }
                    // Not here: a start may wait for the user's answer to Windows.
                    Ok(DomainEvent::GameLaunchRequested { game_id }) => {
                        let library = library.clone();
                        tauri::async_runtime::spawn(async move { library.play_from_tray(game_id).await });
                    }
                    Ok(DomainEvent::GameShortcutOpened { game_id }) => {
                        let library = library.clone();
                        tauri::async_runtime::spawn(async move { library.play_from_shortcut(game_id).await });
                    }
                    Ok(DomainEvent::GameInstalled { completed_id, folder, title, shortcut }) => {
                        let library = library.clone();
                        tauri::async_runtime::spawn(async move { library.installed_game(completed_id, folder, title, shortcut).await });
                    }
                    Ok(_) => {}
                    // What was missed comes again with the next sync.
                    Err(RecvError::Lagged(skipped)) => tracing::warn!(skipped, "library listener lagged"),
                    Err(RecvError::Closed) => break,
                }
            }
        });
    }

    pub fn spawn_tracker(&self) {
        let library = self.clone();
        tauri::async_runtime::spawn(async move {
            let mut system: Option<sysinfo::System> = None;
            let mut polls: u32 = 0;
            let mut last_watch: Option<tokio::time::Instant> = None;
            loop {
                let idle = library.tracker.is_idle();
                if idle && !library.capture.enabled.load(Ordering::SeqCst) {
                    // Release the process table while nothing is tracked.
                    system = None;
                    last_watch = None;
                    library.wake.notified().await;
                    continue;
                }
                tokio::time::sleep(if idle { WATCH_INTERVAL } else { tracker::POLL_INTERVAL }).await;
                let current = match system.take() {
                    Some(s) => s,
                    None => match sysinfo::System::new() {
                        Ok(s) => s,
                        Err(err) => {
                            tracing::warn!(error = %err, "process table unavailable");
                            continue;
                        }
                    },
                };
                let polled = tauri::async_runtime::spawn_blocking(move || {
                    let mut current = current;
                    let procs = tracker::snapshot(&mut current);
                    (current, procs)
                })
                .await;
                let Ok((current, procs)) = polled else {
                    tracing::warn!("process snapshot task failed");
                    continue;
                };
                system = Some(current);
                let now = unix_now();
                let finished = library.tracker.poll(&procs, now);
                for appeared in library.tracker.take_appeared() {
                    library.begin_awaited(appeared).await;
                }
                for status in library.tracker.take_shifted() {
                    library.emit(GAME_STATUS_EVENT, status);
                }
                for session in finished {
                    library.finish(session).await;
                }
                // After the sessions: a game whose session just ended is not
                // running any more, one still tracked is skipped.
                let due = last_watch.is_none_or(|at| at.elapsed() + tracker::POLL_INTERVAL / 2 >= WATCH_INTERVAL);
                if due && library.capture.enabled.load(Ordering::SeqCst) {
                    last_watch = Some(tokio::time::Instant::now());
                    library.capture_external(&procs, now).await;
                }
                polls = polls.wrapping_add(1);
                if polls.is_multiple_of(HEARTBEAT_EVERY_POLLS) {
                    library.heartbeat().await;
                }
            }
        });
    }

    /// A Steam-started game showed up: its session and clock start here.
    async fn begin_awaited(&self, Appeared { game_id, session_id, at }: Appeared) {
        if let Err(err) = self.db.run(move |c| repo::session_appeared(c, session_id, at)).await {
            tracing::warn!(error = %err, %game_id, "could not move the session start");
        }
        self.emit(GAME_STATUS_EVENT, GameStatus { game_id, running: true, started_at: Some(at), awaiting: false });
    }

    async fn finish(&self, session: FinishedSession) {
        let FinishedSession { game_id, title, session_id, ended_at, duration_secs, discard } = session;
        let ended = game_id.clone();
        let recorded = self
            .db
            .run(move |c| {
                if discard {
                    repo::delete_session(c, session_id)
                } else {
                    repo::finish_session(c, session_id, ended_at, duration_secs)
                }
            })
            .await;
        if let Err(err) = recorded {
            tracing::error!(error = %err, %game_id, "could not record play session");
        }
        // Only a game seen to have run and gone is "exited": that is what
        // triggers a backup of its saves.
        let event = if discard {
            tracing::info!(%game_id, "game never appeared; session dropped");
            DomainEvent::NeverStarted { game_id: game_id.clone() }
        } else {
            tracing::info!(%game_id, duration_secs, "game exited");
            DomainEvent::GameExited { game_id: game_id.clone(), title, duration_secs }
        };
        self.bus.publish(event);
        self.emit(GAME_STATUS_EVENT, GameStatus { game_id, running: false, started_at: None, awaiting: false });
        self.changed();
        if !discard {
            self.look_at_steams_date(ended);
        }
    }

    /// Our session may have ended before the game did; Steam's date tells. Its
    /// playtime is looked at too, later.
    fn look_at_steams_date(&self, game_id: String) {
        let library = self.clone();
        tauri::async_runtime::spawn(async move {
            tokio::time::sleep(STEAM_DATE_AFTER).await;
            // Removed meanwhile: nothing to date.
            if let Ok(game) = library.game(&game_id).await
                && game.store == Some(Store::Steam)
            {
                library.take_steam_dates(vec![game]).await;
                tokio::time::sleep(STEAM_HOURS_AFTER).await;
                library.take_steam_hours().await;
            }
        });
    }

    async fn heartbeat(&self) {
        for (game_id, holders) in self.tracker.holders() {
            tracing::debug!(%game_id, ?holders, "game kept alive by");
        }
        let seen = self.tracker.heartbeats();
        if seen.is_empty() {
            return;
        }
        if let Err(err) = self.db.run(move |c| repo::touch_sessions(c, &seen)).await {
            tracing::warn!(error = %err, "could not record session heartbeat");
        }
    }

    /// Closes sessions a previous run left open (quit or crash mid-game),
    /// counting each up to its last heartbeat.
    pub fn recover_open_sessions(&self) -> AppResult<()> {
        let recovered = self.db.run_blocking(repo::recover_open_sessions)?;
        if recovered > 0 {
            tracing::warn!(recovered, "closed play sessions left open by a previous run");
        }
        Ok(())
    }

    // ── Artwork ──────────────────────────────────────────────────────────

    async fn api_key(&self) -> AppResult<Option<String>> {
        blocking(|| secrets::get(SecretKey::SteamGridDbApiKey)).await
    }

    async fn require_api_key(&self) -> AppResult<String> {
        self.api_key().await?.ok_or_else(|| AppError::InvalidInput("SteamGridDB API anahtarı ayarlanmadı".into()))
    }

    pub async fn search_artwork_games(&self, term: String) -> AppResult<Vec<SgdbGame>> {
        let key = self.require_api_key().await?;
        self.sgdb.search(&key, &term).await
    }

    pub async fn artwork_options(&self, sgdb_game_id: i64, kind: ArtworkKind) -> AppResult<Vec<ArtworkOption>> {
        let key = self.require_api_key().await?;
        self.sgdb.images(&key, kind, sgdb_game_id).await
    }

    /// Writes a stored image into a slot, works out the game's tone again
    /// when its cover or hero changed, and deletes the file it replaced (or,
    /// if the slot was not written, the new file). Emits nothing: callers
    /// announce the change once.
    async fn assign(&self, game_id: &str, kind: ArtworkKind, stored: Option<StoredImage>, mode: SlotWrite) -> AppResult<SlotOutcome> {
        let id = game_id.to_owned();
        let new_path = stored.map(|s| s.path);
        let path = new_path.clone();
        let outcome = self.db.run(move |c| repo::set_artwork(c, &id, kind, path.as_deref(), mode, unix_now())).await;
        if kind != ArtworkKind::Logo && matches!(outcome, Ok(SlotOutcome::Written { .. })) {
            let id = game_id.to_owned();
            let retoned = async { self.retone(self.db.run(move |c| repo::tone_source(c, &id)).await?).await }.await;
            // The picture is in place either way; the game keeps its last tone.
            if let Err(err) = retoned {
                tracing::warn!(error = %err, game_id, "could not work out the game's tone");
            }
        }
        let orphan = match &outcome {
            Ok(SlotOutcome::Written { previous }) => previous.clone(),
            Ok(SlotOutcome::Kept) | Err(_) => new_path,
        };
        if let Some(orphan) = orphan {
            let store = self.store.clone();
            blocking(move || {
                store.discard(&orphan);
                Ok(())
            })
            .await?;
        }
        outcome
    }

    /// The user's own choice for a slot: replaces, then announces.
    async fn assign_chosen(&self, game_id: &str, kind: ArtworkKind, stored: Option<StoredImage>) -> AppResult<Game> {
        self.assign(game_id, kind, stored, SlotWrite::Replace).await?;
        self.changed();
        self.game(game_id).await
    }

    /// Downloads a SteamGridDB image and validates/stores it in the cache.
    async fn download_into_cache(&self, game_id: &str, kind: ArtworkKind, url: &str) -> AppResult<StoredImage> {
        let bytes = self.sgdb.download(url).await?;
        let store = self.store.clone();
        let id = game_id.to_owned();
        blocking(move || store.save(&id, kind, &bytes)).await
    }

    /// Works out a game's tone from its cached pictures and stores it, unless
    /// they changed meanwhile. `true` if it was stored.
    async fn retone(&self, source: ToneSource) -> AppResult<bool> {
        let store = self.store.clone();
        let (cover, hero) = (source.cover_path.clone(), source.hero_path.clone());
        let tone = blocking(move || store.tone(cover.as_deref(), hero.as_deref())).await?;
        self.db.run(move |c| repo::set_tone(c, &source, tone.as_deref(), TONE_VERSION)).await
    }

    /// Artwork from earlier versions, once, in the background: tones an
    /// older tone finder worked out (from the cached pictures, nothing is
    /// downloaded), then pictures stored before they were shrunk on saving.
    pub fn tidy_old_artwork(&self) {
        let library = self.clone();
        tauri::async_runtime::spawn(async move {
            tokio::time::sleep(RETONE_AFTER).await;
            library.retone_old().await;
            tokio::time::sleep(SHRINK_AFTER).await;
            library.shrink_old().await;
        });
    }

    /// One game at a time; a game that fails keeps its tone and is tried again at the next start.
    async fn retone_old(&self) {
        let sources = match self.db.run(|c| repo::untoned(c, TONE_VERSION)).await {
            Ok(sources) => sources,
            Err(err) => return tracing::warn!(error = %err, "could not look for tones to work out again"),
        };
        let mut stored = 0u32;
        for source in sources {
            let id = source.id.clone();
            match self.retone(source).await {
                Ok(done) => stored += u32::from(done),
                Err(err) => tracing::warn!(error = %err, game_id = %id, "could not work out the game's tone"),
            }
        }
        if stored > 0 {
            tracing::info!(stored, version = TONE_VERSION, "game tones worked out again");
            self.changed();
        }
    }

    /// Each picture is replaced once by a smaller copy, one at a time. A slot
    /// that is already small enough costs a look at the file's header.
    async fn shrink_old(&self) {
        let games = match self.list().await {
            Ok(games) => games,
            Err(err) => return tracing::warn!(error = %err, "could not look for large artwork"),
        };
        let mut shrunk = 0;
        for game in games {
            let slots = [(ArtworkKind::Cover, game.cover_path), (ArtworkKind::Hero, game.hero_path), (ArtworkKind::Logo, game.logo_path)];
            for (kind, path) in slots {
                let Some(path) = path else { continue };
                match self.shrink_slot(&game.id, kind, path).await {
                    Ok(done) => shrunk += u32::from(done),
                    Err(err) => tracing::warn!(error = %err, game_id = %game.id, ?kind, "could not shrink stored artwork"),
                }
            }
        }
        if shrunk > 0 {
            tracing::info!(shrunk, "large artwork from earlier versions is smaller now");
        }
    }

    async fn shrink_slot(&self, game_id: &str, kind: ArtworkKind, old: String) -> AppResult<bool> {
        let (store, id, path) = (self.store.clone(), game_id.to_owned(), old.clone());
        let Some(new) = blocking(move || store.shrink_stored(&id, kind, &path)).await? else { return Ok(false) };
        let (id, from, to) = (game_id.to_owned(), old.clone(), new.clone());
        let swapped = self.db.run(move |c| repo::swap_artwork(c, &id, kind, &from, &to)).await;
        let unused = if matches!(swapped, Ok(true)) {
            self.changed();
            tokio::time::sleep(OLD_PICTURE_KEPT).await;
            old
        } else {
            new
        };
        let store = self.store.clone();
        blocking(move || {
            store.discard(&unused);
            Ok(())
        })
        .await?;
        swapped
    }

    pub async fn apply_artwork(
        &self,
        game_id: String,
        kind: ArtworkKind,
        url: String,
        sgdb_game_id: Option<i64>,
    ) -> AppResult<Game> {
        self.game(&game_id).await?;
        let stored = self.download_into_cache(&game_id, kind, &url).await?;
        if let Some(sgdb_id) = sgdb_game_id {
            let id = game_id.clone();
            self.db.run(move |c| repo::set_steamgriddb_id(c, &id, sgdb_id)).await?;
        }
        self.assign_chosen(&game_id, kind, Some(stored)).await
    }

    pub async fn set_local_artwork(&self, game_id: String, kind: ArtworkKind, source: String) -> AppResult<Game> {
        self.game(&game_id).await?;
        let store = self.store.clone();
        let id = game_id.clone();
        let stored = blocking(move || store.import_local(&id, kind, Path::new(&source))).await?;
        self.assign_chosen(&game_id, kind, Some(stored)).await
    }

    pub async fn clear_artwork(&self, game_id: String, kind: ArtworkKind) -> AppResult<Game> {
        self.assign_chosen(&game_id, kind, None).await
    }

    /// Best-effort cover/hero/logo for freshly added games. Failures are
    /// logged, never surfaced.
    fn fetch_artwork_in_background(&self, ids: Vec<String>) {
        if ids.is_empty() {
            return;
        }
        let library = self.clone();
        tauri::async_runtime::spawn(async move { library.fetch_artwork_of(ids).await });
    }

    /// Once after the start: games without any picture that no lookup has got
    /// an answer for (from before pictures came without a key, or added offline).
    pub async fn fetch_first_artwork(&self) {
        match self.db.run(|c| repo::never_looked_up(c)).await {
            Ok(ids) => self.fetch_artwork_of(ids).await,
            Err(err) => tracing::warn!(error = %err, "could not look for games without pictures"),
        }
    }

    async fn fetch_artwork_of(&self, ids: Vec<String>) {
        if ids.is_empty() {
            return;
        }
        let mut sources = self.art_sources().await;
        let mut failures_in_a_row = 0;
        let mut found_nothing = false;
        for id in ids {
            let lookup = self.auto_artwork(&mut sources, &id).await.unwrap_or_else(|err| ArtLookup { failure: Some(err), ..ArtLookup::default() });
            if let Some(err) = &lookup.failure {
                tracing::warn!(error = %err, game_id = %id, "automatic artwork lookup failed");
            }
            failures_in_a_row = if lookup.failed() && lookup.stores_failed { failures_in_a_row + 1 } else { 0 };
            found_nothing |= !lookup.changed && lookup.failure.is_none();
            if failures_in_a_row >= ARTWORK_GIVE_UP_AFTER {
                break; // offline: the next start looks again
            }
        }
        // A picture announces itself; that there is none (`Game::art_looked`) would go unseen.
        if found_nothing {
            self.changed();
        }
    }

    async fn art_sources(&self) -> ArtSources {
        let key = self.api_key().await;
        if let Err(err) = &key {
            tracing::warn!(error = %err, "could not read the SteamGridDB key");
        }
        ArtSources { sgdb_left_out: key.is_err(), sgdb_key: key.ok().flatten(), sgdb_failures: 0, key_refused: false }
    }

    /// Fills the empty slots of one game: from SteamGridDB when there is a
    /// key, then — each slot it left empty — from the stores. A failing slot
    /// does not stop the others. Announces one change per game, not per image.
    async fn auto_artwork(&self, sources: &mut ArtSources, game_id: &str) -> AppResult<ArtLookup> {
        let _turn = self.artwork_queue.lock().await;
        let game = match self.game(game_id).await {
            Err(AppError::NotFound(_)) => return Ok(ArtLookup::default()), // removed while it waited
            game => game?,
        };
        let mut missing = missing_artwork(&game);
        if missing.is_empty() {
            return Ok(ArtLookup::default());
        }
        let mut changed = false;
        let mut failure = None;
        let mut stores_failed = false;
        if let Some(key) = sources.sgdb_key.clone() {
            let answered = self.fill_from_sgdb(&key, &game, &mut missing, &mut changed).await;
            sources.note(&answered);
            failure = answered.err();
        }
        if !missing.is_empty()
            && let Err(err) = self.fill_from_stores(&game, missing, &mut changed).await
        {
            failure = Some(err);
            stores_failed = true;
        }
        if changed {
            self.changed();
        }
        if failure.is_none() && !sources.sgdb_left_out {
            let (id, title) = (game.id.clone(), game.title.clone());
            self.db.run(move |c| repo::set_art_looked(c, &id, &title, unix_now())).await?;
        }
        Ok(ArtLookup { changed, failure, stores_failed })
    }

    /// Takes the slots it fills out of `missing`. An error: SteamGridDB could
    /// not be asked for (some of) them.
    async fn fill_from_sgdb(&self, key: &str, game: &Game, missing: &mut Vec<ArtworkKind>, changed: &mut bool) -> AppResult<()> {
        // A SteamGridDB entry matched before wins over a title search, unless
        // the game has no image at all (a wrong match the user cleared).
        let has_an_image = game.cover_path.is_some() || game.hero_path.is_some() || game.logo_path.is_some();
        let sgdb_id = match game.steamgriddb_id.filter(|_| has_an_image) {
            Some(id) => id,
            None => {
                let found = self.sgdb.search(key, &game.title).await?;
                let Some(found) = found.into_iter().find(|g| match_score(&game.title, &g.name).is_some()) else {
                    return Ok(());
                };
                let (id, title) = (game.id.clone(), game.title.clone());
                if !self.db.run(move |c| repo::match_steamgriddb_id(c, &id, &title, found.id)).await? {
                    missing.clear(); // renamed or removed meanwhile: nothing to fill by this name
                    return Ok(());
                }
                found.id
            }
        };
        let mut failure = None;
        for kind in std::mem::take(missing) {
            if failure.as_ref().is_some_and(is_key_refused) {
                missing.push(kind);
                continue;
            }
            tokio::time::sleep(ARTWORK_PACE).await;
            match self.auto_fill_slot(key, game, kind, sgdb_id).await {
                Ok(Some(filled)) => *changed |= filled,
                Ok(None) => missing.push(kind),
                Err(err) => {
                    tracing::warn!(error = %err, game_id = %game.id, ?kind, "automatic artwork slot failed");
                    missing.push(kind);
                    failure = Some(err);
                }
            }
        }
        failure.map_or(Ok(()), Err)
    }

    /// Fills `missing` with what Steam or the Xbox store shows (`store_art`).
    /// An error: a store could not be asked for (some of) them.
    async fn fill_from_stores(&self, game: &Game, missing: Vec<ArtworkKind>, changed: &mut bool) -> AppResult<()> {
        let app_id = steam_app_id_of(game).await?;
        let mut art = StoreArt::new(&self.shops, &game.title, app_id, &self.manifest_index);
        let mut failure = None;
        for kind in missing {
            let filled = async {
                let Some(bytes) = art.picture(kind).await? else { return Ok(false) };
                let (store, id) = (self.store.clone(), game.id.clone());
                let stored = blocking(move || store.save(&id, kind, &bytes)).await?;
                let outcome = self.assign(&game.id, kind, Some(stored), SlotWrite::FillEmpty { title: game.title.clone() }).await?;
                AppResult::Ok(matches!(outcome, SlotOutcome::Written { .. }))
            };
            match filled.await {
                Ok(filled) => *changed |= filled,
                Err(err) => {
                    tracing::warn!(error = %err, game_id = %game.id, ?kind, "no picture from the stores");
                    failure = Some(err);
                }
            }
        }
        failure.map_or(Ok(()), Err)
    }

    /// Looks up artwork for every game with an empty slot, one at a time.
    /// Never replaces an image that is already set.
    pub async fn fetch_missing_artwork(&self) -> AppResult<ArtworkBatchReport> {
        if self.batch_running.swap(true, Ordering::SeqCst) {
            return Err(AppError::Conflict("Görseller zaten indiriliyor".into()));
        }
        let result = self.run_artwork_batch().await;
        self.batch_running.store(false, Ordering::SeqCst);
        // Always settle the progress bar, also when the run failed.
        self.emit(ARTWORK_PROGRESS_EVENT, ArtworkProgress { done: 0, total: 0, title: String::new(), finished: true });
        result
    }

    async fn run_artwork_batch(&self) -> AppResult<ArtworkBatchReport> {
        let mut sources = self.art_sources().await;
        let games: Vec<Game> = self.list().await?.into_iter().filter(|g| !missing_artwork(g).is_empty()).collect();
        let total = u32::try_from(games.len()).unwrap_or(u32::MAX);
        let mut report = ArtworkBatchReport { games: total, ..ArtworkBatchReport::default() };
        let mut failures_in_a_row = 0;
        for (done, game) in (0..).zip(games) {
            let progress = ArtworkProgress { done, total, title: game.title.clone(), finished: false };
            self.emit(ARTWORK_PROGRESS_EVENT, progress);
            let lookup = self.auto_artwork(&mut sources, &game.id).await?;
            report.updated += u32::from(lookup.changed);
            // A game SteamGridDB was not asked about any more is not one it does not have.
            report.failed += u32::from(lookup.failed() || (sources.sgdb_left_out && !lookup.changed));
            report.key_refused = sources.key_refused;
            failures_in_a_row = if lookup.failed() && lookup.stores_failed { failures_in_a_row + 1 } else { 0 };
            if let Some(err) = lookup.failure {
                tracing::warn!(error = %err, game_id = %game.id, "artwork lookup failed");
                if failures_in_a_row >= ARTWORK_GIVE_UP_AFTER {
                    return Err(err);
                }
            }
            tokio::time::sleep(ARTWORK_PACE).await;
        }
        Ok(report)
    }

    /// One slot from SteamGridDB. `None`: it has no (small enough) picture;
    /// `false`: the slot was filled by the user meanwhile.
    async fn auto_fill_slot(&self, key: &str, game: &Game, kind: ArtworkKind, sgdb_id: i64) -> AppResult<Option<bool>> {
        let game_id = game.id.as_str();
        for option in self.sgdb.images(key, kind, sgdb_id).await?.into_iter().take(MAX_CANDIDATES) {
            let stored = match self.download_into_cache(game_id, kind, &option.url).await {
                Ok(stored) => stored,
                Err(err) if is_over_size_limit(&err) => {
                    tracing::debug!(error = %err, game_id, ?kind, "artwork over the size limit, trying the next");
                    continue;
                }
                Err(err) => return Err(err),
            };
            let outcome = self.assign(game_id, kind, Some(stored), SlotWrite::FillEmpty { title: game.title.clone() }).await?;
            return Ok(Some(matches!(outcome, SlotOutcome::Written { .. })));
        }
        Ok(None)
    }

    // ── Patch notes ──────────────────────────────────────────────────────

    pub async fn patch_notes(&self, game_id: String, force_refresh: bool) -> AppResult<PatchNotes> {
        let game = self.game(&game_id).await?;
        let subject =
            NewsSubject { game_id, title: game.title, install_dir: game.install_dir, steam_app_id: game.steam_app_id };
        news::patch_notes(&self.db, &self.steam, &self.manifest_index, subject, force_refresh, unix_now()).await
    }

    /// Opens a cached item's `https` page — or the video or link in its
    /// `block` — in the default browser.
    pub async fn open_patch_note(&self, game_id: String, item_id: String, block: Option<usize>) -> AppResult<()> {
        let url = news::link_of(&self.db, game_id, &item_id, block).await?;
        open_link(url).await
    }

    // ── PCGamingWiki ─────────────────────────────────────────────────────

    /// The app id from the Steam manifest, else the one the patch notes found.
    async fn known_steam_app_id(&self, game: &Game) -> AppResult<Option<u32>> {
        if game.steam_app_id.is_some() {
            return Ok(game.steam_app_id);
        }
        let (id, key) = (game.id.clone(), normalize_title(&game.title));
        let cached = self.db.run(move |c| repo::news_cache(c, &id)).await?;
        Ok(cached.filter(|c| c.title_key == key).and_then(|c| c.app_id))
    }

    pub async fn pcgw_info(&self, game_id: String, force_refresh: bool) -> AppResult<PcgwInfo> {
        // A fresh answer does not wait behind other games' lookups.
        if !force_refresh && let Some(info) = pcgw::fresh(&self.db, &game_id, unix_now()).await? {
            return Ok(info);
        }
        let _turn = self.pcgw_turn.lock().await;
        let game = self.game(&game_id).await?;
        let steam_app_id = self.known_steam_app_id(&game).await?;
        let subject = PcgwSubject { game_id, title: game.title, steam_app_id };
        pcgw::pcgw_info(&self.db, &self.pcgw, subject, force_refresh, unix_now()).await
    }

    pub async fn open_reference(&self, game_id: String, target: ReferenceTarget) -> AppResult<()> {
        let game = self.game(&game_id).await?;
        let steam_app_id = self.known_steam_app_id(&game).await?;
        let cached = self.db.run(move |c| repo::pcgw_cache(c, &game_id)).await?.and_then(|c| c.page_url);
        open_link(pcgw::reference_url(target, &game.title, steam_app_id, cached.as_deref())?).await
    }

    // ── Screenshots ──────────────────────────────────────────────────────

    fn scanned(&self) -> MutexGuard<'_, HashMap<String, Vec<Shot>>> {
        // Whole lists replaced in one step: a poisoned lock is consistent.
        self.shots.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Looks for the game's screenshots now (no background scanning).
    pub async fn screenshots(&self, game_id: String) -> AppResult<Vec<Screenshot>> {
        let game = self.game(&game_id).await?;
        let previews = self.previews.clone();
        let (shots, listed) = blocking(move || {
            previews.prune_thumbs();
            let shots = screenshots::scan(&Roots::of_this_pc(), &game.title, game.steam_app_id);
            let listed = previews.describe(&shots);
            Ok((shots, listed))
        })
        .await?;
        self.scanned().insert(game_id, shots);
        Ok(listed)
    }

    /// The scanned screenshot called `id`, checked against the disk.
    async fn screenshot(&self, game_id: &str, id: String) -> AppResult<Shot> {
        let shots = self.scanned().get(game_id).cloned().unwrap_or_default();
        blocking(move || screenshots::pick(&shots, &id).cloned()).await
    }

    /// A local copy of a screenshot: small for a card, `large` for the viewer.
    pub async fn screenshot_copy(&self, game_id: String, id: String, large: bool) -> AppResult<String> {
        let shot = self.screenshot(&game_id, id).await?;
        let turns = if large { &self.viewer_turn } else { &self.thumb_turns };
        let _slot = turns.acquire().await.map_err(|_| AppError::Conflict("Uygulama kapanıyor".into()))?;
        let previews = self.previews.clone();
        blocking(move || if large { previews.large(&shot) } else { previews.thumb(&shot) }).await
    }

    pub async fn reveal_screenshot(&self, game_id: String, id: String) -> AppResult<()> {
        let shot = self.screenshot(&game_id, id).await?;
        blocking(move || {
            tauri_plugin_opener::reveal_item_in_dir(&shot.path).map_err(|err| {
                tracing::warn!(error = %err, "could not show a screenshot in Explorer");
                AppError::NotFound("Ekran görüntüsü".into())
            })
        })
        .await
    }

    // ── SteamGridDB key ──────────────────────────────────────────────────

    pub async fn api_key_configured(&self) -> AppResult<bool> {
        Ok(self.api_key().await?.is_some())
    }

    /// The page that shows the user their key, in the browser.
    pub async fn open_key_page(&self) -> AppResult<()> {
        open_link(KEY_PAGE.to_owned()).await
    }

    /// Asks SteamGridDB about `key`, then stores it. Only a key it accepted is
    /// stored; until then the one before stays.
    pub async fn set_api_key(&self, key: String) -> AppResult<()> {
        let key = key.trim().to_owned();
        if key.is_empty() || key.len() > 256 || key.chars().any(char::is_whitespace) {
            return Err(AppError::InvalidInput("API anahtarı biçimi geçersiz".into()));
        }
        self.sgdb.check_key(&key).await?;
        blocking(move || secrets::set(SecretKey::SteamGridDbApiKey, &key)).await.map_err(|err| {
            tracing::warn!(error = %err, "the SteamGridDB key could not be stored");
            AppError::RemoteCoded { message: "Anahtar bu bilgisayara kaydedilemedi.".into(), code: ErrorCode::new("sgdb.keyNotStored") }
        })
    }

    pub async fn delete_api_key(&self) -> AppResult<()> {
        blocking(|| secrets::delete(SecretKey::SteamGridDbApiKey)).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn library(dirs: &[&str]) -> AppResult<Vec<Game>> {
        let games: Vec<NewGame> = dirs
            .iter()
            .map(|d| NewGame { title: (*d).into(), exe_path: format!("{d}\\game.exe"), install_dir: (*d).into() })
            .collect();
        Db::open_in_memory()?.run_blocking(|c| {
            repo::insert_games(c, &games, 1)?;
            repo::list_games(c)
        })
    }

    fn code(result: AppResult<String>) -> Option<String> {
        result.err().and_then(|e| e.code()).map(|c| c.code)
    }

    #[test]
    fn a_record_of_an_inner_folder_is_looked_at_anew_also_with_a_store() -> AppResult<()> {
        let mut games = library(&[r"D:\Games\Control\bin\x64", r"D:\Games\Hades"])?;
        games.sort_by(|a, b| a.install_dir.cmp(&b.install_dir));
        let [control, hades] = games.as_mut_slice() else { return Err(AppError::NotFound("games".into())) };
        let inner = Path::new(r"D:\Games\Control\bin\x64\Control.exe");
        assert!(!keeps_folder(control, inner));
        control.store = Some(Store::Epic);
        assert!(!keeps_folder(control, inner), "linked to its store later");
        control.install_dir = r"D:\Games\Control\bin".into();
        assert!(!keeps_folder(control, inner), "the exe lies deeper in it");
        let after = |found: &str| folder_after(control, inner, found.into());
        assert_eq!(after(r"D:\Games\Control"), r"D:\Games\Control");
        assert_eq!(after(r"D:\Games\Control\bin\x64"), r"D:\Games\Control\bin", "never smaller than it was");
        assert_eq!(folder_after(control, Path::new(r"E:\Control\Control.exe"), r"E:\Control".into()), r"E:\Control");
        assert!(keeps_folder(hades, Path::new(r"D:\Games\Hades\x64\Hades.exe")));
        assert!(!keeps_folder(hades, Path::new(r"D:\Other\Hades.exe")));
        Ok(())
    }

    #[test]
    fn one_wrong_result_is_hidden_and_nothing_wider() -> AppResult<()> {
        let games = library(&["D:\\Games\\Hades", "D:\\Games\\Tool"])?;
        assert_eq!(hideable(" D:\\Games\\OBS Studio\\ ", &games, None)?, "D:\\Games\\OBS Studio");
        // A sibling whose name only starts the same is no reason to refuse.
        assert_eq!(hideable("D:\\Games\\Had", &games, None)?, "D:\\Games\\Had");
        for wide in ["D:\\Games", "d:/games/", "D:\\Games\\HADES"] {
            assert_eq!(code(hideable(wide, &games, None)).as_deref(), Some("library.ignoreHoldsGames"), "{wide}");
        }
        for invalid in ["D:\\", "D:", "", "Games\\Tool", "D:\\Games\\a\nb"] {
            assert_eq!(code(hideable(invalid, &games, None)).as_deref(), Some("library.ignoreInvalid"), "{invalid:?}");
        }
        Ok(())
    }

    #[test]
    fn the_entry_being_hidden_does_not_stand_in_its_own_way() -> AppResult<()> {
        let games = library(&["D:\\Games\\Hades", "D:\\Games\\Tool"])?;
        let tool = games.iter().find(|g| g.title.ends_with("Tool")).map(|g| g.id.clone());
        assert_eq!(hideable("D:\\Games\\Tool", &games, tool.as_deref())?, "D:\\Games\\Tool");
        Ok(())
    }

    #[test]
    fn a_shortcut_owed_to_an_install_goes_to_the_game_picked_there() {
        let mut owed = vec![r"D:\Games\Hades".to_owned(), r"E:\X\".to_owned()];
        assert!(!take_owed(&mut owed, r"D:\Games\Hades II\h.exe"), "another folder");
        assert!(take_owed(&mut owed, r"d:\games\hades\x64\H.exe"));
        assert!(!take_owed(&mut owed, r"D:\Games\Hades\h.exe"), "once");
        assert!(take_owed(&mut owed, r"E:\X\x.exe") && owed.is_empty());
    }
}
