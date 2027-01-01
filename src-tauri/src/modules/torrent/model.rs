//! Types of the torrent module, mirrored in `src/lib/tauri.ts`.

use serde::{Deserialize, Serialize};

use crate::core::elevate::StartPriority;
use crate::core::error::{AppError, ErrorCode};
use crate::core::event_bus::InstallLibraryOutcome;

/// Files listed in a preview; the rest is only counted.
pub const PREVIEW_FILES: usize = 500;

/// What the user asked to preview: a pasted magnet, a picked `.torrent` file, or
/// a finished download once more (its files turned out damaged).
#[derive(Debug, Clone, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum InspectSource {
    Magnet { value: String },
    File { path: String },
    Completed { id: i64 },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PreviewFile {
    /// Path inside the torrent, parts joined with `/`.
    pub path: String,
    pub bytes: u64,
}

/// What a download is when it is no game (`payload::content_of`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Content {
    /// A film, or episodes: played as they are.
    Video,
    /// A copy of a film disc (`BDMV`, `VIDEO_TS`): one film in many files that
    /// only make sense together.
    Disc,
}

/// What a torrent holds, shown before anything is downloaded.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Preview {
    pub name: String,
    pub total_bytes: u64,
    pub file_count: usize,
    /// The first [`PREVIEW_FILES`] files.
    pub files: Vec<PreviewFile>,
    /// A film, by all of its files; `None` = a game, or nothing we know.
    pub content: Option<Content>,
    /// The folder it will go into unless the user picks another one.
    pub destination: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "state", rename_all = "camelCase")]
pub enum InspectState {
    /// Fetching the metadata (a magnet asks the swarm; up to 25 s).
    Resolving,
    Ready { preview: Preview },
    /// `message` is the Turkish fallback; `code`/`params` (when the failure
    /// has one) let the frontend word it in the interface language.
    Failed {
        message: String,
        #[serde(flatten)]
        coded: Option<ErrorCode>,
    },
}

impl InspectState {
    pub fn failed(err: &AppError) -> Self {
        Self::Failed { message: err.to_string(), coded: err.code() }
    }
}

/// Payload of `vanta://torrent-confirm`: one step of a preview.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct InspectUpdate {
    pub id: u64,
    pub title: String,
    #[serde(flatten)]
    pub state: InspectState,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum TorrentStatus {
    /// Checking files already on disk.
    Checking,
    Downloading,
    /// Complete and uploading to others.
    Seeding,
    Paused,
    /// Complete and stopped.
    Completed,
    Error,
}

/// Why a download stopped. The engine's own text never leaves Rust (it may
/// name a tracker and its passkey); the frontend words these.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum DownloadFailure {
    /// The drive it writes to is full.
    DiskFull,
    /// Saved, but not in the engine: the drive it is on is not connected.
    DriveMissing,
    /// Saved, but the engine did not take it for another reason.
    NotLoaded,
    Other,
}

impl DownloadFailure {
    /// It was never started in this run (`saved`), rather than stopped.
    pub fn never_loaded(self) -> bool {
        matches!(self, Self::DriveMissing | Self::NotLoaded)
    }
}

/// Why a running download gets nothing (`stall`): only what the engine sees now.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Waiting {
    /// Connected to nobody.
    Nobody,
    /// Nobody among those connected has all of it.
    Incomplete,
    /// Connected to someone who has all of it, and still nothing comes.
    NoData,
    /// Paused by us: a film that is watched while it arrives comes first.
    Film,
}

/// Payload of `vanta://torrent-progress`: all a window shows of the downloads.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TorrentProgress {
    pub rows: Vec<TorrentRow>,
    /// The last minute, one sample a second, oldest first; shorter until a
    /// minute has passed, empty before the first download runs.
    pub history: Vec<SpeedSample>,
    /// Downloaded since the app started.
    pub session_bytes: u64,
}

/// Bytes per second, every download together.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SpeedSample {
    pub down: u64,
    pub up: u64,
}

/// One row of the downloads list.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TorrentRow {
    pub id: usize,
    pub name: String,
    /// The folder made for it.
    pub folder: String,
    pub status: TorrentStatus,
    pub progress_bytes: u64,
    pub total_bytes: u64,
    /// `false` when nobody knows how far a failed download got
    /// (`progress`): the two figures above then mean nothing.
    pub progress_known: bool,
    /// Bytes per second.
    pub download_speed: u64,
    pub upload_speed: u64,
    pub uploaded_bytes: u64,
    /// Seconds left at the current speed; `None` when stalled or done.
    pub eta_secs: Option<u64>,
    /// Running, but nothing has come for some minutes (`stall`).
    pub waiting: Option<Waiting>,
    pub error: Option<DownloadFailure>,
    /// Piece map in `pieces::BINS` bins (`0..=100` each) while unfinished;
    /// empty once complete or while the engine has no map yet.
    pub pieces: Vec<u8>,
    /// Pieces the map stands for (`0` without a map): hover shows ranges.
    pub piece_count: u32,
    /// A film: there is nothing to install. `None` also while its files are
    /// not known yet.
    pub content: Option<Content>,
    /// "Bitince kur": what happens once it finishes (Step 16.17).
    pub install_plan: Option<PlannedInstall>,
}

/// What the user chose for a download ("Bitince kur", Step 16.17):
/// `torrent_add` and `torrent_set_install_plan`.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InstallPlan {
    /// The folder games go into; the game's own folder is this plus
    /// `installer::suggested_name` of the download's name.
    pub install_root: String,
    /// Delete the downloaded files once the install was verified clean.
    pub wipe_setup: bool,
    /// Put the PC to sleep once every planned install is over.
    pub sleep_after: bool,
    /// A shortcut on the desktop once the game is in the library.
    #[serde(default)]
    pub shortcut: bool,
}

/// A running download's plan, as its row shows it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PlannedInstall {
    /// The game's folder.
    pub target: String,
    pub wipe_setup: bool,
    pub sleep_after: bool,
    pub shortcut: bool,
}

/// Where a finished download's "Kur ve unut" chain stands (`autopilot`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum AutoInstallStage {
    /// Waits for the install slot (`waiting_for` = the install ahead).
    Queued,
    /// A game is running (`waiting_for` = its title).
    WaitingGame,
    /// The engine is being started: the UAC prompt may be on screen.
    Permission,
    /// The engine runs (its progress is the usual `vanta://install-progress`).
    Installing,
    /// The installed files are checked against their MD5 lists.
    Verifying,
    /// The library is asked to add the game.
    Library,
    /// The downloaded files are being deleted.
    Cleaning,
    Done,
    /// It cannot install by itself (`stop` says why): the user installs it
    /// from the dialog (the wizard never opens by itself).
    NeedsWizard,
    /// The chain stopped (`stop` says why); nothing was deleted.
    Stopped,
}

/// Why a chain does not go on by itself: it stopped, or, for the last three,
/// it needs the user from the start (`needsWizard`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum AutoInstallStop {
    /// The UAC prompt was declined, or nobody answered it.
    PermissionDenied,
    InstallFailed,
    /// The engine's own check or the MD5 lists found a problem.
    VerifyFailed,
    /// The folder may not be installed into (refused, or overlaps the
    /// download).
    NoTarget,
    /// The game's folder holds files already: nothing installs over them by
    /// itself.
    NotEmpty,
    /// The game would not fit on the drive.
    NoSpace,
    /// Not a repack (`setup_<game>.exe`): it installs in its own window.
    OwnSetup,
    /// Files the default installation needs were left out of the download.
    MissingFiles,
    /// The engine cannot open this repack, or could not before.
    Unsupported,
}

/// Why a plan was let go: nothing in the download installs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum PlanDrop {
    /// Archives only: the user unpacks them.
    Archive,
    /// The game is ready to play.
    Ready,
    /// A film or series, or a disc copy: there is nothing to install.
    Video,
    /// No installer and no game was found.
    Unknown,
}

/// What comes after a download that just finished.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum AfterDownload {
    /// No plan: the user goes on from its card.
    User,
    /// In line to install by itself ("Bitince kur").
    Install,
    /// Planned, but only its own window installs it.
    OwnSetup,
    /// Planned, but the plan was let go.
    #[serde(untagged)]
    Dropped(PlanDrop),
}

/// A finished download's chain, on its card (`CompletedDownload.autoInstall`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AutoInstallView {
    pub stage: AutoInstallStage,
    /// Only when `stage` is `stopped` or `needsWizard` (there `None` = a plan
    /// of an older version, before the reason was kept).
    pub stop: Option<AutoInstallStop>,
    /// `noSpace`: what the game's drive has to have free (`None` after a
    /// restart: only the reason is kept).
    pub needed_bytes: Option<u64>,
    /// The game's folder.
    pub target: String,
    /// What wiping deletes: the downloaded files.
    pub setup_bytes: u64,
    pub wipe_setup: bool,
    pub sleep_after: bool,
    pub waiting_for: Option<String>,
    /// `verifyFailed`: the files that were corrupt, missing or refused.
    pub problems: Option<u32>,
    /// After the library step.
    pub library: Option<InstallLibraryOutcome>,
    /// `library` is `added` or `already`: the game's id.
    pub game_id: Option<String>,
    /// `done`: the downloaded files were deleted.
    pub wiped: bool,
    /// Some installed files could not be checked by anything: the downloaded
    /// files stay, also with `wipe_setup`.
    pub unchecked: bool,
}

/// The room for a new download on the drive it would go to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DestinationSpace {
    /// `None` when Windows does not say (a network folder).
    pub free_bytes: Option<u64>,
    /// What unfinished downloads on the same drive still have to write.
    pub pending_bytes: u64,
}

/// What cleaning up an unfinished engine install would delete.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PartialInstall {
    /// The whole folder goes.
    pub target: String,
    pub files: u64,
    pub bytes: u64,
}

/// One file a finished download brought, relative to its folder
/// (`completed_torrents.files_json`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CompletedFile {
    /// Parts joined with `/`; checked when the torrent was added.
    pub path: String,
    pub bytes: u64,
}

/// What is recorded when a finished download leaves the engine.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CompletedRecord {
    pub info_hash: String,
    pub name: String,
    pub total_bytes: u64,
    pub output_folder: String,
    pub files: Vec<CompletedFile>,
    pub completed_at: i64,
    /// The last install from it that finished (`repo::set_installed`).
    pub installed: Option<Installed>,
    /// SHA-256 of the install engine that could not unpack it.
    pub engine_failed: Option<String>,
    /// Its downloaded files were deleted after a verified install.
    pub setup_wiped: bool,
}

/// A finished install of a download.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Installed {
    pub at: i64,
    pub folder: String,
}

/// What a finished download is (`payload::detect`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum PayloadKind {
    /// `setup.exe` (FitGirl, DODI, KaOs…): the Vanta engine or its wizard.
    Repack,
    /// `setup_<game>.exe` (GOG…): its own wizard.
    Installer,
    /// An installed or portable game: only has to be put in its place.
    Ready,
    /// `rar`, `7z`, `zip`, `iso`…: the user unpacks it.
    Archive,
    /// A film or episodes. Whatever program lies beside them is never offered.
    Video,
    /// A copy of a film disc: only its folder is opened.
    Disc,
    Unknown,
}

impl From<Content> for PayloadKind {
    fn from(content: Content) -> Self {
        match content {
            Content::Video => Self::Video,
            Content::Disc => Self::Disc,
        }
    }
}

/// An installer found in a finished download.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SetupInfo {
    /// Relative to the download's folder; names it in `InstallOptionsInput`.
    pub relative_path: String,
    /// MD5 manifests are there to verify against.
    pub has_md5: bool,
    /// It takes the install folder from us; otherwise the user picks the same
    /// folder in its window.
    pub inno: bool,
    /// With its parts.
    pub bytes: u64,
}

/// A finished download the engine no longer holds (its files are free).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CompletedDownload {
    pub id: i64,
    pub name: String,
    pub total_bytes: u64,
    pub folder: String,
    pub file_count: usize,
    pub completed_at: i64,
    /// The folder is still on disk.
    pub present: bool,
    pub kind: PayloadKind,
    /// It brought an installer or archives (`payload::came_packed`): a game in
    /// its folder was put there by them.
    pub packed: bool,
    /// The installers to choose from, the biggest first.
    pub setups: Vec<SetupInfo>,
    /// Folder name proposed for the game.
    pub suggested_name: String,
    /// Installed from here, and the game's folder is still there.
    pub installed: Option<Installed>,
    /// The download's folder is the game's own (it was ready to play): its
    /// files are not setup files and are never deleted from here.
    pub in_place: bool,
    /// A game of the library is played from these files (`played`): like
    /// `in_place`, they are never deleted from here.
    pub holds_game: bool,
    /// This version of the install engine could not unpack it: the dialog
    /// starts with the repack's wizard.
    pub engine_failed: bool,
    /// "Kur ve unut": where its chain stands, while it has one.
    pub auto_install: Option<AutoInstallView>,
    /// The downloaded files were deleted after a verified install (Kur ve
    /// unut): the folder being gone is expected, not a warning.
    pub setup_wiped: bool,
}

/// A download that finished downloading just now.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct JustFinished {
    /// Its record.
    pub id: i64,
    pub name: String,
    pub after: AfterDownload,
}

/// A plan let go other than at the finish `JustFinished` tells of.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PlanDropped {
    pub name: String,
    pub why: PlanDrop,
}

/// Payload of `vanta://torrent-completed`: the whole list, the downloads that
/// finished downloading just now (not released by hand) and the plans let go
/// since the last one.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CompletedUpdate {
    pub items: Vec<CompletedDownload>,
    pub just_finished: Vec<JustFinished>,
    pub plans_dropped: Vec<PlanDropped>,
}

/// A ready game was put in its place (or left where it is).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PlacedGame {
    pub folder: String,
    /// The old folder, when something in it could not be moved or deleted.
    pub leftover: Option<String>,
    /// What the library answered; it never turns a finished move into an error.
    pub library: InstallLibraryOutcome,
    /// `Added` / `Already`: the game's id.
    pub game_id: Option<String>,
}

/// A folder of the PC that can go into the film folder ("Başka klasörden al").
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FilmFolder {
    pub name: String,
    pub source: String,
    /// The folder it would become.
    pub target: String,
    pub files: u64,
    pub bytes: u64,
    /// On the drive of `target`; `None` when Windows does not say.
    pub free_bytes: Option<u64>,
}

/// It is in the film folder now.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TakenFilm {
    pub folder: String,
    /// The old folder, when something in it could not be moved or deleted.
    pub leftover: Option<String>,
}

/// The setup files of an installed game were deleted ("Temizle").
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DeletedSetup {
    pub freed: u64,
    /// The download stays in the list: its game is not in the library yet.
    pub kept: bool,
}

/// A checked install folder and the room on its drive.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct InstallTarget {
    pub path: String,
    pub free_bytes: Option<u64>,
    pub exists: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum InstallPhase {
    /// `setup.exe` is running.
    Running,
    /// Closed after installing: exit 0 and a fresh uninstall log.
    Completed,
    /// Cancelled in the wizard (exit 2 / 5), or rolled back (nothing left).
    Cancelled,
    /// Closed with an Inno error code.
    Failed,
    /// Closed, files were written, but nothing proves it finished.
    Uncertain,
}

/// The components the installer recorded (`core::inno`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ComponentAudit {
    pub selected: Vec<String>,
    pub deselected: Vec<String>,
    /// Selected components that install a redistributable.
    pub redist_selected: Vec<String>,
}

/// Which installer a run uses.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum InstallEngine {
    /// The Vanta install engine (`arc-unpack-vanta`): no window, one UAC prompt.
    Arc,
    /// The repack's own `setup.exe` wizard.
    Wizard,
}

/// What the install engine is doing (its `phaseId`, in fixed words).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum EngineStage {
    Scanning,
    /// Codec tools and installer scripts being set up.
    Preparing,
    /// The repack's archives checked against their MD5 lists.
    Verifying,
    /// Game files being written.
    Installing,
    /// The installed files checked against the repack's MD5 list.
    Checking,
    Other,
}

/// What a step of the repack's install script does.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum StepKind {
    Extract,
    Run,
    Other,
}

/// The step of the install script running now ("Adım 3/11 · fg-02.bin").
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EngineStep {
    pub index: u32,
    pub total: u32,
    pub kind: StepKind,
    /// The archive or program it works on (a file name, never a path).
    pub file: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum MessageLevel {
    Warn,
    Error,
}

/// A line the engine logged (English, technical; shown as is).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EngineMessage {
    pub level: MessageLevel,
    pub text: String,
}

/// An archive the engine has no working decoder for.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UnpackFailure {
    /// Its file name (`fg-02.bin`).
    pub archive: String,
    /// It holds the game's sound.
    pub audio: bool,
}

/// How an engine run ended, from its `done` line.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EngineReport {
    /// Files written and verified.
    pub files_ok: u64,
    /// Files the repack's MD5 list covers.
    pub files_md5: u64,
    /// Files written from archives whose checksums the engine cannot read.
    pub files_unverified: u64,
    pub bytes: u64,
    /// Archives extracted again after an early extraction failed.
    pub retries: u64,
    /// The first problems (at most 50); `problem_count` counts them all.
    pub problems: Vec<String>,
    pub problem_count: u64,
    /// The archive it could not unpack: trying again stops at the same place.
    pub unpack_failure: Option<UnpackFailure>,
    /// The engine's own error text, when it failed.
    pub error: Option<String>,
    pub secs: f64,
    /// The last warnings and errors the engine logged (at most 30).
    pub messages: Vec<EngineMessage>,
}

/// Payload of `vanta://install-progress` (wizard: about every 2 s; engine:
/// at most 4 times a second while running).
/// `(run_id, seq)` orders the snapshots: a later run has a larger `run_id`,
/// a later snapshot of the same run a larger `seq`.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct InstallProgress {
    /// Numbers the installer runs of this app session, from 1.
    pub run_id: u64,
    /// Grows with every snapshot sent (never repeats within a session).
    pub seq: u64,
    /// The user stopped following the run ("Takibi bırak"); nothing was ended.
    pub dismissed: bool,
    pub completed_id: i64,
    pub name: String,
    pub target: String,
    pub engine: InstallEngine,
    pub phase: InstallPhase,
    /// Bytes now in the install folder (engine: bytes it wrote).
    pub written_bytes: u64,
    /// The installer process, while known.
    pub pid: Option<u32>,
    pub elevated: bool,
    pub started_at: i64,
    /// The installer's exit code, once it closed and it could be read.
    pub exit_code: Option<i32>,
    /// A redistributable installer (DirectX, Visual C++, …) is running now.
    pub redist_running: bool,
    /// The repack's after-install file check (QuickSFV) is open now.
    pub file_check_open: bool,
    /// From the installer's uninstall record, after it closed.
    pub components: Option<ComponentAudit>,
    /// The installed game keeps an MD5 list Vanta can verify it against.
    pub has_installed_manifest: bool,
    /// Engine: how far the whole install is (`0..=100`, never going back;
    /// `engine::overall_percent`), once it can tell.
    pub percent: Option<f32>,
    pub stage: Option<EngineStage>,
    pub step: Option<EngineStep>,
    /// Engine: over the last 5 s of the current stage.
    pub bytes_per_sec: Option<u64>,
    /// Engine: of the stage that writes (or checks) the game; `None` before.
    pub eta_secs: Option<u64>,
    /// Engine: the user asked it to stop; it stops within 30 s.
    pub cancel_requested: bool,
    /// Engine: how it ended (after `done`).
    pub report: Option<EngineReport>,
    /// Engine: the run did not finish, the folder was new or empty before it,
    /// and nothing writes there any more: its files may be removed
    /// (`torrent_install_clean_partial`, separate confirmation).
    pub partial_cleanable: bool,
    /// Engine: the run ended while Vanta Deck was closed or cut off
    /// ("yarıda kaldı"); restored from its run folder at the next start.
    pub interrupted: bool,
    /// "Kur ve unut" started it: its chain asks the library and tells the
    /// user, `library` stays `None` here.
    pub planned: bool,
    /// What the library answered for a completed run the user started
    /// (`Installs::answered`); `None` until then.
    pub library: Option<InstallLibraryOutcome>,
    /// `Added` / `Already`: the game's id.
    pub game_id: Option<String>,
    /// The user wants the downloaded files gone once the installed game checked
    /// out ("Kurulunca indirilen dosyaları sil"): what came of it. `None` = not
    /// asked for.
    pub setup_fate: Option<SetupFate>,
    /// `Deleted`: the bytes that went.
    pub setup_freed: Option<u64>,
    /// A desktop shortcut is asked for. For the library, not for the page.
    #[serde(skip)]
    pub shortcut: bool,
}

impl InstallProgress {
    /// It ended well, and what becomes of its setup files is still being seen
    /// to: the game is asked about and checked, then they may go.
    pub fn is_settling(&self) -> bool {
        self.phase == InstallPhase::Completed && matches!(self.setup_fate, Some(SetupFate::Waiting | SetupFate::Checking))
    }

    /// It ended well, and the library is still to say what it did with the
    /// game. Never a planned one: its chain gets the answer.
    pub fn is_unanswered(&self) -> bool {
        self.phase == InstallPhase::Completed && !self.planned && self.library.is_none()
    }
}

/// `InstallProgress.setup_fate`. Everything but `Deleted` leaves the files.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum SetupFate {
    /// The install has not ended well (yet).
    Waiting,
    /// The installed game is being checked (`VerifyUpdate`), then they go.
    Checking,
    Deleted,
    /// Some of the installed game's files are not whole.
    Damaged,
    /// Some installed files could not be checked by anything.
    Unchecked,
    /// They could not be deleted, or not all of them.
    Failed,
}

/// One component of a repack, as the engine's `probe` reads its installer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ComponentOption {
    /// What `--components` takes (lower case).
    pub name: String,
    pub description: String,
    pub default_on: bool,
    /// Its archive was downloaded (otherwise it cannot be chosen).
    #[serde(default = "yes")]
    pub archive_present: bool,
    /// Part of the base game: always installed.
    #[serde(default)]
    pub base: bool,
    /// One of a group where exactly one is chosen (a language).
    #[serde(default)]
    pub exclusive: bool,
}

const fn yes() -> bool {
    true
}

/// A runtime the repack would install (the engine never does; read-only).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RepackRuntime {
    pub id: String,
    pub label: String,
    pub installed: bool,
}

/// The engine's RAM advice for this computer (`engine::memory_plan`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MemoryAdvice {
    /// Physical memory; `0` when it could not be read.
    pub total_bytes: u64,
    /// The limit "Otomatik" uses (`None` = the engine's own default).
    pub auto_limit_gb: Option<u32>,
    pub auto_heavy_jobs: Option<u32>,
}

/// What installing a repack with the engine would be (`arc-unpack-vanta
/// probe`, run as the user; changes nothing).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProbeReport {
    pub schema: u32,
    pub engine_version: String,
    /// The engine can install it; otherwise the repack's wizard is used.
    pub supported: bool,
    /// Why not (the engine's English text).
    #[serde(default)]
    pub reason: Option<String>,
    #[serde(default)]
    pub game: Option<String>,
    #[serde(default)]
    pub inno_version: Option<String>,
    #[serde(default)]
    pub components: Vec<ComponentOption>,
    #[serde(default)]
    pub runtimes: Vec<RepackRuntime>,
    /// Bytes the default selection writes into the target.
    #[serde(default)]
    pub output_bytes: Option<u64>,
    /// Steps of the installer's script for the default selection.
    #[serde(default)]
    pub steps: u32,
    /// Archives the default selection needs that were not downloaded.
    #[serde(default)]
    pub missing_archives: Vec<String>,
    /// Filled in by Vanta Deck, not the engine.
    #[serde(default, skip_deserializing)]
    pub memory: MemoryAdvice,
}

/// How the user wants a repack installed (`torrent_install_start`).
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InstallOptionsInput {
    pub engine: InstallEngine,
    /// Engine: the components to install (from the probe; base ones are
    /// always added). `None` = the repack's default selection.
    #[serde(default)]
    pub components: Option<Vec<String>>,
    /// Engine: RAM limit in GB; `None` = automatic (`engine::memory_plan`).
    #[serde(default)]
    pub memory_limit_gb: Option<u32>,
    /// How the install competes with the rest of the desktop.
    #[serde(default)]
    pub priority_mode: PriorityMode,
    /// Wizard: which installer to start (`SetupInfo.relative_path`), when the
    /// download has several. Checked against those found there.
    #[serde(default)]
    pub setup: Option<String>,
    /// Engine: delete the downloaded files once the installed game checked out.
    #[serde(default)]
    pub wipe_setup: bool,
    /// A shortcut on the desktop once the game is in the library.
    #[serde(default)]
    pub shortcut: bool,
}

/// `InstallOptionsInput.priorityMode`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum PriorityMode {
    /// Below normal priority (the engine also leaves a processor core free):
    /// the computer stays usable while a game is unpacked.
    #[default]
    Balanced,
    /// Normal priority, every core.
    Full,
}

impl PriorityMode {
    pub fn start_priority(self) -> StartPriority {
        match self {
            Self::Balanced => StartPriority::BelowNormal,
            Self::Full => StartPriority::Normal,
        }
    }
}

/// Payload of `vanta://install-verify`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct VerifyUpdate {
    pub completed_id: i64,
    #[serde(flatten)]
    pub progress: super::installer::VerifyProgress,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TorrentSettings {
    /// The folder new downloads go into (resolved, also when it is the default).
    pub download_dir: String,
    /// `true` while no folder was chosen: `Downloads\Vanta Deck`.
    pub is_default: bool,
    /// The folder films and series go into (resolved).
    pub media_dir: String,
    /// `true` while none was chosen: the same folder as every download.
    pub media_is_default: bool,
    /// Keep uploading once complete. Off by default.
    pub seed_on_complete: bool,
    /// Download speed limit in KiB/s; `None` = unlimited.
    pub download_limit_kbps: Option<u32>,
    /// Upload speed limit in KiB/s; `None` = unlimited.
    pub upload_limit_kbps: Option<u32>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TorrentSettingsInput {
    /// `None` = back to the default folder.
    pub download_dir: Option<String>,
    /// `None` = films go where the other downloads go. Sent every time: left
    /// out, it would forget the user's folder.
    pub media_dir: Option<String>,
    pub seed_on_complete: bool,
    /// KiB/s; `None` or `0` = unlimited; above [`MAX_LIMIT_KBPS`] is refused.
    #[serde(default)]
    pub download_limit_kbps: Option<u32>,
    #[serde(default)]
    pub upload_limit_kbps: Option<u32>,
}

/// Highest speed limit accepted (KiB/s, about 1 GB/s): beyond it a limit is
/// meaningless and the byte rate would not fit the engine's 32-bit field.
pub const MAX_LIMIT_KBPS: u32 = 1_000_000;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_install_is_balanced_unless_full_power_is_asked_for() -> Result<(), serde_json::Error> {
        let read = |json: &str| serde_json::from_str::<InstallOptionsInput>(json).map(|o| o.priority_mode);
        assert_eq!(read(r#"{"engine":"arc"}"#)?, PriorityMode::Balanced);
        assert_eq!(read(r#"{"engine":"wizard","priorityMode":"balanced"}"#)?.start_priority(), StartPriority::BelowNormal);
        assert_eq!(read(r#"{"engine":"arc","priorityMode":"full"}"#)?.start_priority(), StartPriority::Normal);
        assert!(read(r#"{"engine":"arc","priorityMode":"realtime"}"#).is_err(), "nothing above normal can be asked for");
        Ok(())
    }

    #[test]
    fn a_failed_preview_carries_the_code_of_a_coded_error() -> Result<(), serde_json::Error> {
        let update = |err: AppError| InspectUpdate { id: 3, title: "x".into(), state: InspectState::failed(&err) };
        let json = serde_json::to_value(update(AppError::MetadataTimeout { secs: 25 }))?;
        assert_eq!(json["state"], "failed");
        assert_eq!(json["message"], "Meta veri 25 saniyede alınamadı; şu an paylaşan kimse olmayabilir");
        assert_eq!(json["code"], "torrent.metadataTimeout");
        assert_eq!(json["params"]["secs"], 25);
        let json = serde_json::to_value(update(AppError::InvalidInput("Geçersiz magnet".into())))?;
        assert_eq!(json["message"], "Geçersiz magnet");
        assert!(json.get("code").is_none(), "an uncoded error keeps the old shape");
        Ok(())
    }
}
