/**
 * Typed IPC seam — the ONLY file that imports from `@tauri-apps/api`.
 *
 * Features call `ipc.*`, `events.*` and `appWindow.*`; they never call
 * `invoke` with a string. Every Rust command registered in
 * `src-tauri/src/lib.rs` (`generate_handler!`) has exactly one entry in
 * `Commands` below, and its arg/result types mirror the Rust structs
 * (serde `camelCase`).
 *
 * Failure mode: every `ipc.*` promise rejects with `IpcCallError`, whose
 * `kind` mirrors `AppError::kind()` in `src-tauri/src/core/error.rs`; some
 * also carry a `coded` failure (`ErrorCode`) that `errorMessage` words in
 * the interface language (`./error-text.ts`).
 * Outside Tauri (plain `vite` in a browser) commands reject with kind
 * `"unknown"`, subscriptions are no-ops and window controls resolve.
 */
import { convertFileSrc, invoke, isTauri } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import { getCurrentWebview } from "@tauri-apps/api/webview";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { open } from "@tauri-apps/plugin-dialog";
import { getT } from "@/i18n";
import { isSyncPhase } from "./cloud-sync";
import { describeError, type ErrorCode, readErrorCode } from "./error-text";
import { isInstallProgress } from "./install-progress";
import type { PageFailure } from "./page-failure";

export type { ErrorCode, UnlistenFn };

// ── Shared types (mirror Rust) ────────────────────────────────────────────

/** `core::app_info::AppInfo` */
export interface AppInfo {
  name: string;
  version: string;
  dataDir: string;
}

/**
 * `core::timing::PageMarks`: milliseconds since the page began. A missing one
 * did not come; Rust takes any value and never refuses the call for it.
 */
export interface PageMarks {
  script?: number;
  commit?: number;
  data?: number;
  sent: number;
}

/** `core::autostart::StartWithWindows`: `elsewhere` = Windows starts another copy of Vanta Deck. */
export type StartWithWindows = "off" | "on" | "elsewhere";

/** `update::FailedStep`: where an update stopped. `signature` = the file was not signed with our key. */
export type UpdateFailedStep = "download" | "signature" | "install";

/** `update::Phase` */
export type UpdatePhase =
  | { state: "idle" }
  | { state: "available"; version: string }
  | { state: "downloading"; version: string; done: number; total: number | null }
  /** Downloaded and checked; installing would cut `waiting` short. */
  | { state: "ready"; version: string; waiting: BusyItem[] }
  | { state: "installing"; version: string }
  | { state: "failed"; version: string; step: UpdateFailedStep };

/** `update::UpdateStatus` */
export interface UpdateStatus {
  current: string;
  autoCheck: boolean;
  checking: boolean;
  /** Unix seconds of the last check that got an answer. */
  checkedAt: number | null;
  /** The last check got no answer (offline, GitHub down…). */
  checkFailed: boolean;
  phase: UpdatePhase;
}

/** `core::diagnostics::DiagnosticsReport` (Step 16 F5): the log lines are masked in Rust before they get here. */
export interface DiagnosticsReport {
  version: string;
  /** "Windows 11 Pro 25H2 (26100.2605)"; null when the registry would not say. */
  windows: string | null;
  /** The log's last lines, oldest first; names, paths, addresses, e-mails and SIDs already masked (`<path>`…). */
  logTail: string[];
  logFiles: number;
  logBytes: number;
  keepDays: number;
}

/** `core::event_bus::EventBusStats` */
export interface EventBusStats {
  capacity: number;
  subscribers: number;
}

/** `core::app_info::GlobalShortcutStatus` */
export interface GlobalShortcutStatus {
  accelerator: string;
  registered: boolean;
}

/** `busy::BusyKind` — what the app can be in the middle of. */
export type BusyKind = "game" | "install" | "setupWizard" | "gameMove" | "gameRemoval" | "saveRestore" | "saveBackup" | "uninstaller" | "download" | "watching" | "watchingDownload";

/** `busy::BusyItem` */
export interface BusyItem {
  kind: BusyKind;
  /** The game, download or film it is about. */
  title: string;
}

/** `core::app_info::CoreStatus` */
export interface CoreStatus {
  eventBus: EventBusStats;
  globalShortcut: GlobalShortcutStatus;
}

/** `modules::library::patch_blocks::PatchBlock`. Plain text and vetted URLs, never markup. */
export type PatchBlock =
  | { type: "heading"; text: string }
  | { type: "paragraph"; text: string }
  | { type: "bulletList"; items: string[] }
  | { type: "image"; url: string }
  | { type: "youtube"; videoId: string; thumbnailUrl: string; watchUrl: string }
  | { type: "link"; text: string; url: string };

/** `modules::library::news::PatchNote`. */
export interface PatchNote {
  id: string;
  title: string;
  publishedAt: number;
  blocks: PatchBlock[];
  url: string | null;
}

/** `modules::library::news::PatchNotes`. `appId: null` = no Steam feed. */
export interface PatchNotes {
  appId: number | null;
  items: PatchNote[];
  fetchedAt: number | null;
  stale: boolean;
}

/** `modules::library::model::Game` — timestamps are unix seconds. */
/** `library::model::PlayState`: what the user says about a game (Step 16.19). */
export type PlayState = "playing" | "finished" | "dropped";

export interface Game {
  id: string;
  title: string;
  exePath: string;
  installDir: string;
  launchArgs: string;
  coverPath: string | null;
  heroPath: string | null;
  logoPath: string | null;
  /** `#rrggbb` derived from the cover, for the ambient glow. */
  accentColor: string | null;
  steamgriddbId: number | null;
  /** Every source of pictures answered for this title: an empty slot was looked for. */
  artLooked: boolean;
  /** With the time of joined copies: add games up with `lib/copies.ts`, never with a plain sum. */
  totalPlaytimeSecs: number;
  lastPlayedAt: number | null;
  isFavorite: boolean;
  /** "Oynuyorum / Bitirdim / Bıraktım"; `null` until the user says. Only the user sets it. */
  playState: PlayState | null;
  /** When `playState` became what it is. */
  playStateAt: number | null;
  addedAt: number;
  updatedAt: number;
  /** From the Steam library's manifest; `null` for other games. */
  steamAppId: number | null;
  launchViaSteam: boolean;
  /** Where the game came from (Step 16 F1); `steam` for Steam games too. `null` = a folder scan or added by hand. */
  store: Store | null;
  /** The store's own id: a number (Steam, GOG, Ubisoft), Epic's `namespace:item:app`, Xbox's `PFN!AppId`. */
  storeId: string | null;
  /** Epic and Ubisoft Connect start it (Steam: `launchViaSteam`; Xbox: always Windows). */
  launchViaStore: boolean;
  /** Who packed a game without a store; `null` = not known. */
  origin: Origin | null;
  /** Its other copies; `null` for an ordinary game. */
  copies: GameCopies | null;
  /** Start through the Windows UAC prompt ("Yönetici olarak başlat"). */
  runAsAdmin: boolean;
  /** The user's own notes: plain text, at most 10 000 characters. */
  notes: string;
}

/** `pcgw::Support`. `hackable` = only with a fix or mod. */
export type TechSupport = "true" | "hackable" | "false" | "unknown";
/** `pcgw::Controller` */
export type ControllerSupport = "full" | "partial" | "false" | "unknown";

/** `pcgw::PcgwInfo` — `found: false` = PCGamingWiki has no page for the game. */
export interface PcgwInfo {
  found: boolean;
  pageTitle: string | null;
  engine: string | null;
  ultrawide: TechSupport;
  highFps: TechSupport;
  hdr: TechSupport;
  controller: ControllerSupport;
  checkedAt: number;
  /** Older than a week, and the wiki could not be reached just now. */
  stale: boolean;
}

/** `pcgw::ReferenceTarget` — Rust builds the address. */
export type ReferenceTarget = "pcgw" | "hltb";

/** `screenshots::ShotSource` */
export type ScreenshotSource = "steam" | "nvidia" | "amd" | "gameBar";

/** `screenshots::Screenshot`. The original is only ever named by its `id`. */
export interface Screenshot {
  id: string;
  source: ScreenshotSource;
  fileName: string;
  takenAt: number;
  /** The small copy, when it was made before; else ask `screenshotThumb`. */
  thumbPath: string | null;
}

/** `model::LibrarySettings` */
export interface LibrarySettings {
  /** Track library games started outside Vanta Deck (Steam, shortcuts). */
  captureExternal: boolean;
}

/** A Steam account that was used on this PC. */
export interface SteamAccount {
  id: number;
  /** The name it shows in Steam; `null`: Steam's file does not say. */
  name: string | null;
  /** Its time counts for the games in the library. */
  counted: boolean;
}

/** `model::SteamAccounts` */
export interface SteamAccounts {
  accounts: SteamAccount[];
  /** The last time a picked account's playtime could not be read. */
  unreadable: boolean;
}

/** `model::NewGame` */
export interface NewGame {
  title: string;
  exePath: string;
  installDir: string;
}

/** `model::GamePatch` */
export interface GamePatch {
  title: string;
  exePath: string;
  launchArgs: string;
  launchViaSteam: boolean;
}

/** `stores::Store` — the names are identities. */
export type Store = "steam" | "epic" | "gog" | "ubisoft" | "xbox";

/** `library::model::Origin`: who packed a game without a store. */
export type Origin = "fitgirl" | "dodi" | "elamigos" | "kaos";

/** `library::model::Source`: where a copy is from, as one word. */
export type Source = Store | Origin | "other";

/** `library::model::PlaytimePart` */
export interface PlaytimePart {
  source: Source;
  /** No record of that copy is in the library now. */
  removed: boolean;
  secs: number;
}

/** `library::model::OtherCopy` */
export interface OtherCopy {
  /** Opaque: only sent back with `answerCopies`. */
  node: string;
  title: string;
  source: Source;
  removed: boolean;
  /** Its own time. */
  secs: number;
}

/** `library::model::GameCopies` */
export interface GameCopies {
  /** The same for all copies that are joined: their time is one time. */
  group: string;
  /** Another record of this game is in the library now. */
  twin: boolean;
  /** What the shown time is made of, largest first; only when joined. */
  parts: PlaytimePart[];
  /** The copies this one is joined with (nodes). */
  joined: string[];
  /** Copies the user has not been asked about. */
  offered: OtherCopy[];
  /** Copies the user keeps apart (nodes). */
  apart: string[];
}

/** `stores::StoreState`: one store's line in "Mağazalardan bul". */
export interface StoreState {
  store: Store;
  state: "found" | "noGames" | "notInstalled" | "unreadable";
  /** Games its records list. */
  found: number;
  /** Of those, the ones the library has already. */
  inLibrary: number;
}

/** `stores::StoreGame`: a game a store lists that the library has not. */
export interface StoreGame {
  store: Store;
  storeId: string;
  title: string;
  installDir: string;
  /** The `.exe` it would be added with; `null` = none found, it cannot be added. */
  exeName: string | null;
  /** From the store's record (Steam, Epic); `null` = not counted. */
  sizeBytes: number | null;
}

/** `stores::StoreFind` */
export interface StoreFind {
  stores: StoreState[];
  games: StoreGame[];
}

/** `stores::StoreKey`: all the webview sends back of a pick. */
export interface StoreKey {
  store: Store;
  storeId: string;
}

/** `model::ImportReport` */
export interface ImportReport {
  added: number;
  skipped: number;
}

/** `model::ScanRoot` */
export interface ScanRoot {
  id: number;
  path: string;
  addedAt: number;
}

/** `model::IgnoredPath` — a folder the user called "not a game"; scans leave it out. */
export interface IgnoredPath {
  id: number;
  path: string;
  addedAt: number;
}

/** `mover::MovePhase` */
export type GameMovePhase = "scanning" | "copying" | "verifying" | "finalizing";

/** `folder_move::MoveProgress` — payload of `vanta://game-move-progress` (at most 4 a second). */
export interface GameMoveProgress {
  gameId: string;
  phase: GameMovePhase;
  copiedBytes: number;
  totalBytes: number;
  copiedFiles: number;
  totalFiles: number;
  /** `null` until measured, and outside the copy. */
  bytesPerSec: number | null;
}

/** `model::GameMoveReport` */
export interface GameMoveReport {
  /** The record with its new paths. */
  game: Game;
  movedBytes: number;
  movedFiles: number;
  /** Links and junctions left in the old folder. */
  skippedLinks: number;
  /** The old folder, when something in it could not be deleted. */
  sourceCleanupWarning: string | null;
  /** Starting through the store was on and is now off: its own record still names the old folder. */
  storeLaunchTurnedOff: boolean;
}

/** `uninstall::Method` — who removes the game: Steam, its own uninstaller, Windows' list, Vanta (the folder), or nobody (only the entry is left). */
export type UninstallMethod = "steam" | "own" | "windows" | "folder" | "record";

/** `uninstall::Wait` — what keeps the game's files for now; it ends by itself or the user ends it. */
export type UninstallWait = { kind: "download" | "sharing" | "install" | "saves" | "watching" } | { kind: "program"; name: string };

/** `uninstall::UninstallPlan` */
export interface UninstallPlan {
  method: UninstallMethod;
  folder: string;
  files: number;
  bytes: number;
  /** Links and junctions in the folder; they are never deleted. */
  links: number;
  /** The first names in the folder (all of them when `unsure`), folders first. */
  contents: string[];
  moreContents: number;
  /** The folder may hold more than this game: the dialog says so before anything is deleted. */
  unsure: boolean;
  /** File name of the game's own uninstaller. */
  uninstaller: string | null;
  /** The dialog waits for this to end, and asks again by itself. */
  waitsFor: UninstallWait | null;
}

/** `uninstall::UninstallReport` */
export interface UninstallReport {
  /** The game is not installed any more (unknown, so `false`, for Steam and Windows). */
  gone: boolean;
  files: number;
  freedBytes: number;
  /** Files still in the folder; empty folders do not count. */
  left: number;
  /** Those of `left` another program holds open. After Vanta's own deleting Windows refused the others. */
  held: number;
  /** Links and junctions still in the folder; they are never deleted. */
  links: number;
  /** Some of the files Vanta could not delete, relative to the folder. */
  leftNames: string[];
  recordRemoved: boolean;
}

export interface GameName {
  id: string;
  title: string;
}

/** `model::PresenceChange`: games that are not on this PC any more, and those that are back. */
export interface LibraryPresence {
  gone: GameName[];
  back: GameName[];
}

/** `model::ArtworkKind` */
export type ArtworkKind = "cover" | "hero" | "logo";

/** `model::GameStatus` — payload of `vanta://game-status`. */
export interface GameStatus {
  gameId: string;
  running: boolean;
  startedAt: number | null;
  /** Steam (another store, Windows) was asked to start it; not seen yet. */
  awaiting: boolean;
}

/** `scanner::ExeOption` */
export interface ExeOption {
  path: string;
  relative: string;
  sizeBytes: number;
  score: number;
}

/** `scan_evidence::Verdict` — whether a candidate is a game at all. */
export type ScanVerdict = "sure" | "unsure" | "no";

/** `scanner::ScanCandidate` — `exeOptions` is best-first and never empty. */
export interface ScanCandidate {
  title: string;
  installDir: string;
  exeOptions: ExeOption[];
  /** One of the exe options is already in the library. */
  alreadyAdded: boolean;
  verdict: ScanVerdict;
}

/** `scanner::ScanReport` — the counters explain an empty result. */
export interface ScanReport {
  candidates: ScanCandidate[];
  foldersChecked: number;
  exesIgnored: number;
  /** Paths of playable exes that lie among other things, not in a folder of their own: no candidates. */
  looseExes: string[];
  /** Left out because the user said they are not games. */
  foldersHidden: number;
  limitReached: boolean;
}

/** `artwork::SgdbGame` */
export interface SgdbGame {
  id: number;
  name: string;
  releaseDate: number | null;
  verified: boolean;
}

/** `artwork::ArtworkOption` — `url`/`thumb` are SteamGridDB CDN URLs. */
export interface ArtworkOption {
  id: number;
  url: string;
  thumb: string;
  width: number;
  height: number;
}

/** `model::ArtworkProgress` — payload of `vanta://artwork-progress`. */
export interface ArtworkProgress {
  done: number;
  total: number;
  title: string;
  finished: boolean;
}

/** `model::ArtworkBatchReport` */
export interface ArtworkBatchReport {
  games: number;
  updated: number;
  /** Games that got none because something could not be asked. */
  failed: number;
  /** SteamGridDB does not know the stored key. */
  keyRefused: boolean;
}

// ── Appearance (mirror `core::appearance`) ─────────────────────────────────

export type ThemeMode = "system" | "dark" | "light";
export type DarkPalette =
  | "vanta"
  | "abyssal-aqua"
  | "obsidian"
  | "tokyo-night"
  | "catppuccin-mocha"
  | "nord-slate"
  | "carbon-amber"
  | "emerald-night";
export type LightPalette =
  | "daylight"
  | "glacier-glass"
  | "warm-paper"
  | "arctic-mist"
  | "slate-light"
  | "catppuccin-latte";
export type UiFont = "geist" | "inter" | "system";
export type UiScale = "compact" | "default" | "comfortable";
/** Interface language: `system` follows Windows (English when not translated). */
export type Language = "system" | "tr" | "en";

/** The logo's and the loader's ink: `mono` = stroke in the text's colour, dot in the accent; `tinted` = both in the accent. */
export type InkStyle = "mono" | "tinted";
/** The drop at the end of the opening animation: soaked into the paper, or still a wet dome. */
export type SplashFinish = "absorb" | "wet";

export interface Appearance {
  mode: ThemeMode;
  darkPalette: DarkPalette;
  lightPalette: LightPalette;
  /** `#rrggbb` for the dark and the light theme; `null` = the palette's own accent. */
  accentDark: string | null;
  accentLight: string | null;
  font: UiFont;
  scale: UiScale;
  language: Language;
  /** The opening animation plays when the app starts. */
  splash: boolean;
  splashFinish: SplashFinish;
  ink: InkStyle;
  /** The light theme's ground shows a paper's relief behind the cards. */
  paperTexture: boolean;
}

// ── Cloud save (mirror `modules::cloud_save::model`) ───────────────────────

/** `model::PathSource` */
export type PathSource = "manifest" | "manual";

/** `model::SavePathView` — `template` is portable (`%APPDATA%/…`, `<install_dir>/…`). */
export interface SavePathView {
  template: string;
  source: PathSource;
  resolved: string | null;
  found: boolean;
}

/** `model::SaveState` */
export type SaveState = "noPaths" | "noFiles" | "neverBackedUp" | "upToDate" | "changed";

/** `model::CloudGame` */
export interface CloudGame {
  gameId: string;
  title: string;
  manifestName: string | null;
  paths: SavePathView[];
  autoBackup: boolean;
  state: SaveState;
  localFiles: number;
  localBytes: number;
  lastBackupAt: number | null;
  /** What went wrong last (Rust's Turkish text), its code when it has one, and for a cut-off restore where the overwritten files were saved: show `saveErrorText`. */
  lastError: string | null;
  lastErrorCode: ErrorCode | null;
  lastErrorSafety: string | null;
  /** For a cut-off restore of an unmatched backup: its `UnmatchedBackup.gameId`. */
  lastErrorFrom: string | null;
  snapshotCount: number;
  busy: boolean;
  ignored: boolean;
}

/** `model::Snapshot` — `id` is the Drive file id. */
export interface Snapshot {
  id: string;
  gameId: string;
  gameTitle: string;
  fileName: string;
  createdAt: number;
  sizeBytes: number;
  fileCount: number;
  sha256: string;
  contentHash: string;
}

/** `model::CloudGameDetail` — snapshots newest first. */
export interface CloudGameDetail {
  game: CloudGame;
  snapshots: Snapshot[];
}

/** `model::CloudSettings` */
export interface CloudSettings {
  autoBackup: boolean;
  keepCount: number;
  backupDelaySecs: number;
}

/** `model::ManifestStatus` */
export interface ManifestStatus {
  available: boolean;
  fetchedAt: number | null;
  games: number;
}

/** `model::ConnectPhase` — `waiting`: the user's turn at Google's page, which can be opened again. */
export type ConnectPhase = "opening" | "waiting" | "finishing";

/** `model::CloudStatus` — OAuth values never reach the frontend, only `clientConfigured` and `builtInClient`. */
export interface CloudStatus {
  connected: boolean;
  /** Google ended the connection, not the user: games closed now are backed up after the next connect. */
  connectionLost: boolean;
  /** The consent at Google that is open; `null`: none. */
  connecting: ConnectPhase | null;
  /** The user's own client is stored. */
  clientConfigured: boolean;
  /** This build carries Vanta Deck's own client: one "Connect with Google" button (Step 16.26). */
  builtInClient: boolean;
  accountEmail: string | null;
  lastSyncAt: number | null;
  activeJobs: string[];
  /** Games whose backup waits for its moment. */
  waitingJobs: string[];
  /** "Back up all" at work. */
  backupAll: BulkProgress | null;
  settings: CloudSettings;
  manifest: ManifestStatus;
}

/** `model::ManifestRefresh` — `notModified`: the local manifest was already the current one. */
export interface ManifestRefresh {
  notModified: boolean;
  status: CloudStatus;
}

/** `model::BackupResult` — `uploaded: false` = unchanged, nothing sent. */
export interface BackupResult {
  uploaded: boolean;
  snapshot: Snapshot | null;
  pruned: number;
}

/** `model::BulkProgress` */
export interface BulkProgress {
  done: number;
  total: number;
}

/** `model::BackupAllReport` */
export interface BackupAllReport {
  uploaded: number;
  unchanged: number;
  failed: number;
  skipped: number;
  /** Games whose own backup the user stopped. */
  cancelled: number;
  /** The user stopped the whole run. */
  stopped: boolean;
}

/** `model::UnmatchedBackup` — backups on Drive whose game is not in this library. */
export interface UnmatchedBackup {
  gameId: string;
  title: string;
  snapshotCount: number;
  latestSnapshotId: string;
  latestAt: number;
  latestSizeBytes: number;
  /** All its versions together. */
  totalSizeBytes: number;
  suggestedGameId: string | null;
  /** Played time its folder's `playtime.json` holds, if it has one. */
  playtimeSecs: number | null;
}

/** `model::LinkedBackup` — payload (a list) of `vanta://cloud-linked`: earlier backups that linked themselves to this game. */
export interface LinkedBackup {
  gameId: string;
  title: string;
}

/** `model::RemoteScanReport` */
export interface RemoteScanReport {
  folders: number;
  snapshots: number;
  unmatched: UnmatchedBackup[];
}

/** `model::RestoreReport` */
export interface RestoreReport {
  filesRestored: number;
  safetyBackup: string | null;
}

/** `model::SyncPhase` */
export type SyncPhase =
  | "queued"
  | "scanning"
  | "packing"
  | "uploading"
  | "unchanged"
  | "done"
  | "failed"
  | "cancelled"
  | "downloading"
  | "restoring"
  | "restored"
  /** An earlier run of the app ended in the middle of a restore; `message` is where the overwritten files were saved. */
  | "restoreCut";

/** `model::SyncProgress` — payload of `vanta://cloud-sync`. */
export interface SyncProgress {
  gameId: string;
  title: string;
  phase: SyncPhase;
  progress: number | null;
  message: string | null;
}

// ── Game catalog (Step 5.1) ───────────────────────────────────────────────

/** `modules::catalog::model::CatalogSource`: what the user's own tool reads (`fitgirl`, always there), or a Hydra-style JSON catalog the user added. */
export interface CatalogSource {
  id: number;
  kind: "json" | "fitgirl";
  url: string;
  name: string;
  enabled: boolean;
  itemCount: number;
  /** Some entry has a magnet; `false` = every entry only opens a web page. */
  hasMagnets: boolean;
  /** The last refresh's failure (Rust's Turkish text)… */
  lastError: string | null;
  /** …and its code when it has one: show `describeError(lastError, lastErrorCode, t)`. */
  lastErrorCode: ErrorCode | null;
  lastFetchedAt: number | null;
  createdAt: number;
}

/** One suggested catalog (Step 16.25): `url` as `catalog_add_source` stores it. */
export interface SuggestedCatalog {
  name: string;
  url: string;
}

/** `catalog::tool::model::ToolStep`: what the tool is doing. `total`: only if the site said so. */
export interface CatalogToolStep {
  phase: "downloading" | "reading" | "storing";
  posts: number;
  total: number | null;
  /** Games found so far; not every version of the tool counts them. */
  games: number | null;
}

/** `catalog::tool::model::CatalogToolState`; how its last run went says its source (`lastError`). */
export interface CatalogToolState {
  sourceId: number;
  /** `null` while it does not run. */
  step: CatalogToolStep | null;
  /** The whole archive has been read at least once. */
  ready: boolean;
  /** Of the tool, once it is installed. */
  version: string | null;
  /** JSON catalogs its first reading switched off, until the user has seen it. */
  switchedOff: number;
}

/** `watch_catalog::model::WatchEntry`: a film, a series or an anime the user's own program lists. No address and no magnet is among it. */
export interface WatchEntry {
  id: string;
  kind: "film" | "series";
  /** An anime film stays a film, and is found on the Anime tab. */
  anime: boolean;
  name: string;
  originalName: string | null;
  year: number | null;
  /** The most fitting first, as the source writes them. */
  genres: readonly string[];
  /** A film's length. */
  seconds: number | null;
  /** A picture on this PC; `null`: a plate with its initials. */
  coverPath: string | null;
  /** There is a picture to fetch (`ipc.watchCatalog.covers`). */
  coverWaits: boolean;
  /** Unix seconds. */
  addedAt: number;
  /** Episodes listed, the specials too; `0` for a film. */
  episodes: number;
  /** One download holds a whole season. */
  batch: boolean;
  /** What its button opens: nothing, the download window, or its page, where a season or an episode is chosen. */
  offer: "none" | "one" | "parts";
}

/** `watch_catalog::model::WatchDetail`: what only its own page shows. */
export interface WatchDetail {
  summary: string | null;
  /** Empty for a film. */
  seasons: readonly WatchSeason[];
}

export interface WatchSeason {
  /** `0`: the specials. */
  number: number;
  hasDownload: boolean;
  /** The episodes the season's one download holds; `null`: it has none, or nobody said. */
  batchSpan: { first: number; last: number } | null;
  episodes: readonly WatchEpisode[];
}

export interface WatchEpisode {
  number: number;
  name: string | null;
  seconds: number | null;
  hasDownload: boolean;
  /** Unix seconds; when its download came out. */
  releasedAt: number | null;
  /** `1080p`; the best there is. */
  quality: string | null;
  bytes: number | null;
}

export interface WatchStep {
  phase: "downloading" | "reading" | "storing";
  read: number;
  /** Only if the program said so. */
  total: number | null;
  /** Records stored so far; only if the program counts them. */
  records: number | null;
}

/** `watch_catalog::model::WatchSourceState`. */
export interface WatchSourceState {
  /** There is a program to ask. */
  connected: boolean;
  /** `null` while it does not run. */
  step: WatchStep | null;
  /** It has been read at least once. */
  ready: boolean;
  lastError: string | null;
  lastErrorCode: ErrorCode | null;
}

/** How an entry relates to the library (`possibleUpdate`: looks newer than the installed game). */
export type LibraryMatch = "none" | "installed" | "possibleUpdate";

/** One catalog card. Links stay in Rust: a magnet flag and the link hosts only. */
export interface CatalogItem {
  id: number;
  sourceId: number;
  sourceName: string;
  title: string;
  cleanTitle: string;
  /** Key of the shared cover cache; `onCatalogCoversUpdated` names it. */
  coverKey: string;
  versionHint: string | null;
  fileSize: string | null;
  fileSizeBytes: number | null;
  /** Room the installed game takes, at most. */
  installedBytes: number | null;
  hasMagnet: boolean;
  /** Host of each https link; the position is `ipc.catalog.openLink`'s index. */
  directHosts: string[];
  uploadTs: number | null;
  /** Local copy (asset protocol), never a remote address. */
  coverPath: string | null;
  /** The cover was looked up; `false` = ask `ipc.catalog.resolveCovers`. */
  coverChecked: boolean;
  libraryMatch: LibraryMatch;
}

export type CatalogSort = "newest" | "title" | "size_desc" | "size_asc";

export interface CatalogQuery {
  /** Words every title must contain (prefix match); blank = everything, newest first. */
  query: string;
  /** Only entries of these sources; `null` = every enabled one, empty = none. */
  sourceIds: number[] | null;
  sort: CatalogSort;
  /** 1-based. */
  page: number;
  /** Cards per page (Rust caps it at 96; 0 = 24). */
  limit: number;
}

export interface CatalogPage {
  items: CatalogItem[];
  total: number;
  page: number;
  limit: number;
}

export interface CatalogRefreshReport {
  sources: number;
  updated: number;
  unchanged: number;
  failed: number;
  /** Entries that were not listed before. */
  added: number;
}

/** Which source a refresh is at (`index` from 1). */
export interface CatalogRefreshProgress {
  index: number;
  total: number;
  name: string;
}

/** A cover lookup finished: the local file, or `null` for none. */
export interface CatalogCover {
  key: string;
  imagePath: string | null;
}

// ── Torrent (Step 3.6) ────────────────────────────────────────────────────

/** `model::InspectSource` — what to preview: a pasted magnet or a picked `.torrent`. */
export type TorrentInspectSource =
  | { kind: "magnet"; value: string }
  | { kind: "file"; path: string }
  /** A finished download once more, by its record. */
  | { kind: "completed"; id: number };

export interface TorrentPreviewFile {
  /** Path inside the torrent, parts joined with `/`. */
  path: string;
  bytes: number;
}

/** `model::Content` — a film or series, or a copy of a film disc: nothing in it installs. */
export type FilmContent = "video" | "disc";

/** `model::Preview` — what a torrent holds, before anything is downloaded. */
export interface TorrentPreview {
  name: string;
  totalBytes: number;
  fileCount: number;
  /** The first 500 files. */
  files: TorrentPreviewFile[];
  /** Told by every file, not by the listed ones alone; `null` = neither. */
  content: FilmContent | null;
  /** Where it goes unless another folder is picked: a film into the film folder. */
  destination: string;
}

/** `model::InspectUpdate` — payload of `vanta://torrent-confirm`. Id `0` only reports a failure. */
export type TorrentInspectUpdate = { id: number; title: string } & (
  | { state: "resolving" }
  | { state: "ready"; preview: TorrentPreview }
  /** `message` is Rust's Turkish fallback; `code`/`params` when the failure has one (see `failureText`). */
  | { state: "failed"; message: string; code?: string; params?: Record<string, number> }
);

/** `model::DestinationSpace` — the room for a new download on the drive it would go to. */
export interface DestinationSpace {
  /** `null` when Windows does not say (a network folder). */
  freeBytes: number | null;
  /** What unfinished downloads on the same drive still have to write. */
  pendingBytes: number;
}

export type TorrentStatus = "checking" | "downloading" | "seeding" | "paused" | "completed" | "error";

/** `model::DownloadFailure` — why a download stopped; worded by the UI. */
export type DownloadFailure = "diskFull" | "driveMissing" | "notLoaded" | "other";

/** `model::SpeedSample` — bytes per second, every download together. */
export interface SpeedSample {
  down: number;
  up: number;
}

/**
 * `model::TorrentProgress` — payload of `vanta://torrent-progress`: looked at
 * every second, sent only when something changed and a window is shown.
 */
export interface TorrentProgress {
  rows: TorrentRow[];
  /** The last minute, one sample a second, oldest first (empty before the first download runs). */
  history: SpeedSample[];
  /** Downloaded since the app started. */
  sessionBytes: number;
}

/** `model::Waiting` — why a download gets nothing, as far as the engine sees. */
export type Waiting =
  /** Connected to nobody. */
  | "nobody"
  /** Nobody among those connected has all of it. */
  | "incomplete"
  /** Connected to someone who has all of it, and still nothing comes. */
  | "noData"
  /** Paused by Vanta Deck: a film that is watched while it arrives comes first. */
  | "film";

/** `model::TorrentRow` */
export interface TorrentRow {
  id: number;
  name: string;
  /** The folder made for it. */
  folder: string;
  status: TorrentStatus;
  progressBytes: number;
  totalBytes: number;
  /** `false` when nobody knows how far a failed download got: the two figures above mean nothing then. */
  progressKnown: boolean;
  /** Bytes per second. */
  downloadSpeed: number;
  uploadSpeed: number;
  uploadedBytes: number;
  etaSecs: number | null;
  /** Running, but nothing has come for about five minutes, or it makes way for a film; `null` = it gets data, or does not run. */
  waiting: Waiting | null;
  error: DownloadFailure | null;
  /** Piece map in 96 bins, each 0–100 (% of its pieces present); empty once finished. */
  pieces: number[];
  /** Pieces the map stands for; `0` without a map. */
  pieceCount: number;
  /** "Bitince kur" is on for this download (Step 16.17); `null` = off. */
  installPlan: PlannedInstall | null;
  /** A film has no "Bitince kur"; `null` also while nobody knows its files. */
  content: FilmContent | null;
}

// ── Kur ve unut (Step 16.17) ──────────────────────────────────────────────

/** `model::InstallPlan` — what the user chose: games go into `installRoot` (the game's own folder is it + Rust's suggested name). */
export interface InstallPlan {
  installRoot: string;
  wipeSetup: boolean;
  sleepAfter: boolean;
  /** A desktop shortcut once the game is in the library. */
  shortcut: boolean;
}

/** `model::PlannedInstall` — a running download's plan; `target` = root + suggested name. */
export interface PlannedInstall {
  target: string;
  wipeSetup: boolean;
  sleepAfter: boolean;
  shortcut: boolean;
}

/** `model::AutoInstallStage` — where a finished download's "Bitince kur" chain is. */
export type AutoInstallStage =
  /** Waits for the install slot; `waitingFor` = the install ahead. */
  | "queued"
  /** A game is running; `waitingFor` = its title. */
  | "waitingGame"
  /** The engine started, Windows' permission prompt is not answered yet. */
  | "permission"
  /** The engine runs (figures from the normal install progress, `completedId` matches). */
  | "installing"
  /** MD5 check of the installed files (figures from the normal install verify). */
  | "verifying"
  | "library"
  | "cleaning"
  | "done"
  /** It cannot install by itself (`AutoInstallView.stop` says why): the user installs with the dialog. */
  | "needsWizard"
  /** See `AutoInstallView.stop`. */
  | "stopped";

/** `model::AutoInstallStop` — why a chain stopped, or (the last three) why it needs the user (`needsWizard`). */
export type AutoInstallStop =
  | "permissionDenied"
  | "installFailed"
  | "verifyFailed"
  | "noTarget"
  /** The game's folder holds files already. */
  | "notEmpty"
  | "noSpace"
  /** Not a repack: it installs in its own window. */
  | "ownSetup"
  /** Files the default installation needs were not downloaded. */
  | "missingFiles"
  /** The engine cannot open this repack. */
  | "unsupported";

/** `model::AutoInstallView` */
export interface AutoInstallView {
  stage: AutoInstallStage;
  /** Set only when `stage` is `stopped` or `needsWizard` (there `null` = a plan of an older version). */
  stop: AutoInstallStop | null;
  /** `noSpace`: what the game's drive has to have free; `null` after a restart. */
  neededBytes: number | null;
  /** The game's folder. */
  target: string;
  /** Size of the downloaded files (what wiping deletes). */
  setupBytes: number;
  wipeSetup: boolean;
  sleepAfter: boolean;
  waitingFor: string | null;
  /** `verifyFailed`: corrupt + missing files. */
  problems: number | null;
  /** After the library step; `pick` = several candidates, the user picks. */
  library: InstallLibraryOutcome | null;
  /** `added` / `already`: the game's id. */
  gameId: string | null;
  /** `done`: the downloaded files were deleted. */
  wiped: boolean;
  /** Some installed files could not be checked by anything: the downloaded files stay, also with `wipeSetup`. */
  unchecked: boolean;
}

/** `event_bus::InstallLibraryOutcome` — what the library did with a game installed from a download. */
export type InstallLibraryOutcome = "added" | "already" | "pick";

// ── Finished downloads & repack installer (Step 4.5) ──────────────────────

/**
 * `model::PayloadKind` — what a finished download is, told from its files:
 * `repack` = `setup.exe`, `installer` = `setup_<game>.exe` (GOG), `ready` = a
 * game that only has to be put in its place, `archive` = the user unpacks it,
 * `video` = a film or series, `disc` = a copy of a film disc.
 */
export type PayloadKind = "repack" | "installer" | "ready" | "archive" | FilmContent | "unknown";

/** `model::SetupInfo` — an installer found in a finished download. */
export interface SetupInfo {
  /** Relative to the download's folder; names it in `InstallOptionsInput`. */
  relativePath: string;
  /** MD5 manifests are there to verify against. */
  hasMd5: boolean;
  /** It takes the install folder from us; otherwise the user picks it in its window. */
  inno: boolean;
  /** With its parts. */
  bytes: number;
}

/** `model::PlacedGame`. */
export interface PlacedGame {
  folder: string;
  /** The old folder, when something in it could not be moved or deleted. */
  leftover: string | null;
  /** What the library answered; it never makes a finished move an error. */
  library: InstallLibraryOutcome;
  /** `added` / `already`: the game's id. */
  gameId: string | null;
}

/** `model::FilmFolder`: a folder of the PC that can go into the film folder. */
export interface FilmFolder {
  name: string;
  source: string;
  /** The folder it would become. */
  target: string;
  files: number;
  bytes: number;
  /** On the drive of `target`; `null` when Windows does not say. */
  freeBytes: number | null;
}

/** `model::TakenFilm`. */
export interface TakenFilm {
  folder: string;
  /** The old folder, when something in it could not be moved or deleted. */
  leftover: string | null;
}

/** `core::playable::DownloadRef`: a running download (the engine's id), a finished one, or either of them by its torrent. */
export type DownloadRef = { kind: "engine" | "finished"; id: number } | { kind: "hash"; id: string };

/** `player::model::EpisodeState`. `missing`: its file is gone. */
export type EpisodeState = "ready" | "arriving" | "checking" | "missing";

/** `player::model::Episode`: one video of a download. */
export interface Episode {
  id: string;
  title: string;
  /** Its name in the download. */
  file: string;
  bytes: number;
  state: EpisodeState;
  /** A trailer, an interview…: after the episodes. */
  extra: boolean;
  /** Seconds; where it goes on. `null` = from the beginning. */
  position: number | null;
  duration: number | null;
  watched: boolean;
  playing: boolean;
  /** While it arrives. */
  coming: Coming | null;
}

/** `player::flow::Flow`: can it be watched to its end without a break? `unknown`: nobody knows how long it is, or nothing comes right now. */
export type Flow = { kind: "now" } | { kind: "in"; seconds: number } | { kind: "tooSlow" } | { kind: "unknown" };

/** `player::model::ComingFetch`: how its download stands. */
export type ComingFetch = "arriving" | "nobody" | "offline" | "paused" | "gameMode" | "makesWay" | "checking" | "failed";

/** `player::model::Coming`. */
export interface Coming {
  /** What is there, each from and to between 0 and 1. */
  parts: [number, number][];
  flow: Flow;
  fetch: ComingFetch;
  /** The user wants to hear once it can be watched without a break. */
  called: boolean;
}

/** `player::model::Episodes`. */
export interface Episodes {
  infoHash: string;
  episodes: Episode[];
  /** The one "watch" opens; `null` while none is here. */
  upNext: string | null;
}

// ── Films and series ──────────────────────────────────────────────────────

/** `media::library::model::TitleKind`. Anime is either of them, with `anime` set. */
export type TitleKind = "film" | "series";

/** `model::Watchable`: what "watch" opens (`ipc.player.play` with the pack's hash). */
export interface Watchable {
  pack: string;
  fileId: string;
  season: number | null;
  episode: number | null;
  /** Counted from the very first episode, when the files say nothing of seasons. */
  absolute: number | null;
}

/** `model::Ask`. `which`: several shows could be it. `sameFilm`: perhaps one with another film of the list. `episode`: a file without a place. */
export type TitleAsk = "which" | "sameFilm" | "episode";

/** `model::TitleCard`: a film or a series in the grid. */
export interface TitleCard {
  id: string;
  kind: TitleKind;
  anime: boolean;
  name: string;
  /** Its other names, for the search. */
  names: string[];
  year: number | null;
  coverPath: string | null;
  addedAt: number;
  seenAt: number | null;
  /** Videos that are here or on their way, without the extras. */
  videos: number;
  /** Of what "watch" opens; without it, of the best file. */
  state: VersionState;
  /** Everything that is here. */
  watched: boolean;
  /** Of what "watch" opens: how long it is, and what of it is left. `null`: nobody knows yet. */
  seconds: number | null;
  left: number | null;
  /** It was begun. */
  goesOn: boolean;
  upNext: Watchable | null;
  ask: TitleAsk | null;
  /** None of its files is a download's: it may be taken off the list while they stay. */
  onDisk: boolean;
}

/** `model::MediaRoot`: a folder that is read for films. */
export interface MediaRoot {
  /** `null`: the film folder of the downloads. */
  id: number | null;
  path: string;
  addedAt: number | null;
  /** Videos in it that are not called like a film and that nobody added; `null`: not read yet. */
  unknown: number | null;
  /** It is not there now. */
  missing: boolean;
  /** The user said that what lies in it is anime. */
  anime: boolean;
  /** Folders in it the user said that of, as they are written from there. */
  animeBelow: string[];
}

/** `model::ScanGroup`: a title that was found in a folder and is not in the list. */
export interface ScanGroup {
  id: number;
  name: string;
  kind: TitleKind;
  year: number | null;
  /** It is called like a film or a show. */
  sure: boolean;
  /** It was left out before. */
  unwanted: boolean;
  videos: number;
  bytes: number;
  /** Below the folder; empty: in the folder itself. */
  folder: string;
}

/** `model::MediaScan`. Nothing of it is kept until `addFound`. */
export interface MediaScan {
  token: string;
  groups: ScanGroup[];
  /** Videos that are in the list already. */
  known: number;
  /** Copies of film discs, which are left alone. */
  discs: number;
  /** There is more in it than was looked at. */
  cut: boolean;
  /** The folder is read already. */
  reads: boolean;
  /** The user said that what lies in it is anime. */
  anime: boolean;
}

/** `model::ScanSeen`. */
export interface ScanSeen {
  files: number;
  videos: number;
}

/** `model::ScanAdded`. */
export interface ScanAdded {
  titles: number;
  files: number;
}

/** `model::MediaList`. */
export interface MediaList {
  /** The downloads were read: before that a film may be missing. */
  ready: boolean;
  titles: TitleCard[];
}

/** `model::TrackLanguage`. `name`: only the file's name says so. */
export interface TrackLanguage {
  code: string;
  from: "name" | "file";
}

/** `model::VersionState`. `waiting`: its download is not loaded. `gone`: deleted. `away`: its drive is not connected. */
export type VersionState = "ready" | "arriving" | "checking" | "waiting" | "gone" | "away";

/** `model::Version`: one file of a film or an episode. */
export interface Version {
  fileId: string;
  pack: string;
  fileName: string;
  bytes: number;
  state: VersionState;
  resolution: string | null;
  hdr: string | null;
  /** Empty: nobody said. */
  audio: TrackLanguage[];
  subtitles: TrackLanguage[];
  position: number | null;
  duration: number | null;
  watched: boolean;
}

/** `model::TitleEpisode`. Without `versions` it is not here (or not out yet). */
export interface TitleEpisode {
  season: number | null;
  number: number | null;
  /** The last one of a file that holds several. */
  numberTo: number | null;
  absolute: number | null;
  name: string | null;
  summary: string | null;
  /** `2027-01-10`. */
  airDay: string | null;
  /** Unix seconds; `null`: only the day is known. */
  airAt: number | null;
  /** Seconds, as the guide has it. */
  runtime: number | null;
  versions: Version[];
}

/** `model::Season`; `number: null`: episodes counted from the very first one. */
export interface Season {
  number: number | null;
  episodes: TitleEpisode[];
}

/** `model::Candidate`: a show this could be. */
export interface Candidate {
  source: string;
  value: string;
  name: string;
  year: number | null;
  country: string | null;
}

/** `model::Why`: why "watch" opens this version and not another. */
export type VersionWhy = "begun" | "audio" | "subtitle" | "screen" | "size";

/** `model::TitlePage`. */
export interface TitlePage {
  card: TitleCard;
  /** Who told the names and dates. */
  source: string | null;
  originalName: string | null;
  country: string | null;
  summary: string | null;
  status: "running" | "ended" | "planned" | null;
  seasons: Season[];
  /** Episodes nobody could place. */
  unplaced: Version[];
  extras: Version[];
  /** Of a film. */
  versions: Version[];
  candidates: Candidate[];
  /** With `ask: "sameFilm"`: the film of the list it could be. */
  sameAs: { id: string; name: string; year: number | null } | null;
  why: VersionWhy | null;
}

/** `model::TitleFacts`: what the user says a title is. */
export interface TitleFacts {
  name: string;
  year: number | null;
  kind: TitleKind;
  /** `null`: the user did not touch that; the folder its files lie in says it. */
  anime: boolean | null;
}

/** `model::Place`: where a file belongs. */
export interface FilePlace {
  to: { kind: "title"; id: string } | { kind: "new"; name: string; year: number | null; title: TitleKind };
  season: number | null;
  episode: number | null;
  extra: boolean;
  /** Everything that comes with this name goes there too. */
  alike: boolean;
}

export type PlayerHdr = "auto" | "off";

/** `player::model::ShownSettings`. Languages are codes; `app` is the interface's, and `none` (alone) means no subtitles. */
export interface PlayerSettings {
  /** First and second choice; empty = what the file asks for. */
  audio: string[];
  subtitles: string[];
  hdr: PlayerHdr;
  mediaControls: boolean;
}

/** `player::model::PlayerStep`: Emaki itself, its start, or mpv, which Emaki fetches (bytes; 0 of 0 = not known yet). */
export type PlayerStep = { phase: "program" | "starting" } | { phase: "engine"; done: number; total: number };

/** `player::model::PlayerState`. */
export interface PlayerState {
  /** It is here, or there is one to download. */
  available: boolean;
  /** It and its video engine are here. */
  ready: boolean;
  version: string | null;
  /** `null` while nothing is being set up. */
  step: PlayerStep | null;
  /** Why the last setup failed. */
  problem: { message: string; code: ErrorCode | null } | null;
  playing: { infoHash: string; id: string; title: string; paused: boolean } | null;
  /** The film that waits for its first picture while it still arrives. */
  preparing: string | null;
  settings: PlayerSettings;
}

/** `player::model::CallNote`: what the player says without being asked. `failed`: it was asked for a while ago and did not open after all. */
export type PlayerNote =
  | { kind: "ready"; infoHash: string; id: string; title: string }
  | { kind: "failed"; infoHash: string; id: string; title: string; problem: { message: string; code: ErrorCode | null } };

/** `model::DeletedSetup`. */
export interface DeletedSetup {
  freed: number;
  /** The download stays in the list: its game is not in the library yet. */
  kept: boolean;
}

/** `model::CompletedDownload` — a finished download out of the engine (its files are free). */
export interface CompletedDownload {
  id: number;
  name: string;
  totalBytes: number;
  folder: string;
  fileCount: number;
  /** Unix seconds. */
  completedAt: number;
  /** Its folder is still there. */
  present: boolean;
  kind: PayloadKind;
  /** It brought an installer or archives: a game in its folder was put there by them, it is not the download. */
  packed: boolean;
  /** The installers to choose from, the biggest first. */
  setups: SetupInfo[];
  /** Folder name proposed for the game. */
  suggestedName: string;
  /** Installed from here (Unix seconds, the game's folder), and that folder is still there. */
  installed: { at: number; folder: string } | null;
  /** The download's folder is the game's own: its files are never deleted from here. */
  inPlace: boolean;
  /** A game of the library is played from these files: like `inPlace`, they are never deleted from here (Rust refuses). */
  holdsGame: boolean;
  /** This engine version could not unpack it: the dialog starts with the wizard. */
  engineFailed: boolean;
  /** "Bitince kur" chain (Step 16.17); `null` = none. */
  autoInstall: AutoInstallView | null;
  /** The downloaded files were deleted after a verified install (Kur ve unut); the folder being gone is expected, not a warning. */
  setupWiped: boolean;
}

/** `model::UnpackFailure` — an archive the engine has no working decoder for. */
export interface UnpackFailure {
  /** Its file name (`fg-02.bin`). */
  archive: string;
  /** It holds the game's sound. */
  audio: boolean;
}

/** `model::PlanDrop` — why "Bitince kur" was let go: nothing in the download installs. */
export type PlanDrop = "archive" | "ready" | "video" | "unknown";

/** `model::JustFinished` */
export interface JustFinished {
  /** Its record. */
  id: number;
  name: string;
  /** `user`: no plan · `install`: installs by itself next · `ownSetup`: planned, but its own window installs it · else its plan was let go. */
  after: "user" | "install" | "ownSetup" | PlanDrop;
}

/** `model::CompletedUpdate` — payload of `vanta://torrent-completed`. */
export interface CompletedUpdate {
  items: CompletedDownload[];
  /** Downloads that finished while the app watched them (announce once). */
  justFinished: JustFinished[];
  /** Plans let go other than at such a finish (announce once). */
  plansDropped: { name: string; why: PlanDrop }[];
}

/** `model::InstallTarget` — an install folder Rust checked. */
export interface InstallTarget {
  path: string;
  /** Free bytes on its drive; `null` if unknown. */
  freeBytes: number | null;
  exists: boolean;
}

/**
 * `model::InstallPhase` — `completed`: exit 0 and a fresh uninstall log;
 * `cancelled`: Inno exit 2/5 or rolled back; `failed`: another exit code;
 * `uncertain`: files written but nothing proves the run finished.
 */
export type InstallPhase = "running" | "completed" | "cancelled" | "failed" | "uncertain";

/** `model::PartialInstall` — what cleaning up an unfinished engine install would delete. */
export interface PartialInstall {
  /** The whole folder goes. */
  target: string;
  files: number;
  bytes: number;
}

/** `model::ComponentAudit` — components from the installer's uninstall record. */
export interface ComponentAudit {
  selected: string[];
  deselected: string[];
  /** Selected components that install a redistributable (DirectX, Visual C++, …). */
  redistSelected: string[];
}

/** `model::InstallEngine` — the Vanta install engine (`arc-unpack-vanta`) or the repack's own wizard. */
export type InstallEngine = "arc" | "wizard";

/** `model::EngineStage` — what the install engine is doing. */
export type EngineStage = "scanning" | "preparing" | "verifying" | "installing" | "checking" | "other";

/** `model::StepKind` — what a step of the repack's install script does. */
export type StepKind = "extract" | "run" | "other";

/** `model::EngineStep` — "Adım 3/11 · fg-02.bin". */
export interface EngineStep {
  index: number;
  total: number;
  kind: StepKind;
  /** A file name (never a path); show it `numeric`, never translated. */
  file: string | null;
}

/** `model::EngineMessage` — a warning/error the engine logged (English, technical). */
export interface EngineMessage {
  level: "warn" | "error";
  text: string;
}

/** `model::EngineReport` — how an engine run ended (its `done` line). */
export interface EngineReport {
  filesOk: number;
  filesMd5: number;
  /** Files written from archives whose checksums the engine cannot read. */
  filesUnverified: number;
  bytes: number;
  /** Archives extracted again after an early failure (the result is still MD5-checked). */
  retries: number;
  /** First problems (at most 50); `problemCount` counts them all. */
  problems: string[];
  problemCount: number;
  /** The archive the engine could not unpack; trying again stops at the same place. */
  unpackFailure: UnpackFailure | null;
  error: string | null;
  secs: number;
  /** The last warnings and errors (at most 30). */
  messages: EngineMessage[];
}

/**
 * `model::InstallProgress` — payload of `vanta://install-progress`.
 * `(runId, seq)` orders snapshots (`lib/install-progress.ts` `mergeInstall`).
 */
export interface InstallProgress {
  /** Numbers the installer runs of this app session, from 1. */
  runId: number;
  /** Grows with every snapshot sent. */
  seq: number;
  /** The user stopped following the run ("Takibi bırak"); nothing was ended. */
  dismissed: boolean;
  completedId: number;
  name: string;
  target: string;
  phase: InstallPhase;
  /** Size of the install folder so far. */
  writtenBytes: number;
  pid: number | null;
  /** Started through the Windows UAC prompt. */
  elevated: boolean;
  startedAt: number;
  /** The installer's exit code once it closed, when it could be read. */
  exitCode: number | null;
  /** A redistributable installer is running right now. */
  redistRunning: boolean;
  /** The repack's after-install file check (QuickSFV) is open right now. */
  fileCheckOpen: boolean;
  /** After it closed, when the installer left an uninstall record. */
  components: ComponentAudit | null;
  /** The installed game has an MD5 list to verify it against. */
  hasInstalledManifest: boolean;
  engine: InstallEngine;
  /** Engine: how far the whole install is (0–100, never going back), once it can tell. */
  percent: number | null;
  stage: EngineStage | null;
  step: EngineStep | null;
  /** Engine: over the last 5 s of the current stage. */
  bytesPerSec: number | null;
  etaSecs: number | null;
  /** Engine: the user asked it to stop (it stops within 30 s). */
  cancelRequested: boolean;
  /** Engine: how it ended. */
  report: EngineReport | null;
  /** Engine: unfinished, folder was new/empty before: `installCleanPartial` may remove its files. */
  partialCleanable: boolean;
  /** Engine: it ended while the app was closed ("yarıda kaldı"). */
  interrupted: boolean;
  /** Started by "Bitince kur": its chain asks the library and tells the user, `library` stays `null` here. */
  planned: boolean;
  /** What the library answered for a completed run the user started; `null` until then. */
  library: InstallLibraryOutcome | null;
  /** `added` / `already`: the game's id. */
  gameId: string | null;
  /** What came of "Kurulunca indirilen dosyaları sil"; `null` = not asked for. */
  setupFate: SetupFate | null;
  /** `deleted`: the bytes that went. */
  setupFreed: number | null;
}

/** `model::SetupFate` — the downloaded files stay in every state but `deleted`. */
export type SetupFate =
  /** The install has not ended well (yet). */
  | "waiting"
  /** The installed game is being checked (`VerifyUpdate`), then they go. */
  | "checking"
  | "deleted"
  /** Some of the installed game's files are not whole. */
  | "damaged"
  /** Some installed files could not be checked by anything. */
  | "unchecked"
  | "failed";

/** `model::ComponentOption` — a repack component, from the engine's probe. */
export interface ComponentOption {
  /** What `components` takes (lower case). */
  name: string;
  description: string;
  defaultOn: boolean;
  /** Its archive was downloaded; otherwise it cannot be chosen. */
  archivePresent: boolean;
  /** Part of the base game: always installed. */
  base: boolean;
  /** One of a group where exactly one is chosen (a language). */
  exclusive: boolean;
}

/** `model::RepackRuntime` — a runtime the repack would install (the engine never does). */
export interface RepackRuntime {
  id: string;
  label: string;
  installed: boolean;
}

/** `model::MemoryAdvice` — the engine's RAM plan for this computer. */
export interface MemoryAdvice {
  /** `0` when unknown. */
  totalBytes: number;
  /** What "Otomatik" uses; `null` = the engine's default. */
  autoLimitGb: number | null;
  autoHeavyJobs: number | null;
}

/** `model::ProbeReport` — what installing with the Vanta engine would be (nothing changed). */
export interface ProbeReport {
  schema: number;
  engineVersion: string;
  /** Otherwise the repack's wizard is used; `reason` says why (English). */
  supported: boolean;
  reason: string | null;
  game: string | null;
  innoVersion: string | null;
  components: ComponentOption[];
  runtimes: RepackRuntime[];
  /** Bytes the default selection writes. */
  outputBytes: number | null;
  steps: number;
  /** Archives the default selection needs that were not downloaded. */
  missingArchives: string[];
  memory: MemoryAdvice;
}

/** `model::InstallOptionsInput`. */
export interface InstallOptionsInput {
  engine: InstallEngine;
  /** Engine: components from the probe (base ones are added in Rust); omit for the defaults. */
  components?: string[] | null;
  /** Engine: RAM limit in GB; omit for automatic. */
  memoryLimitGb?: number | null;
  /** Omit for `balanced`. */
  priorityMode?: InstallPriority;
  /** Wizard: which installer to start (`SetupInfo.relativePath`); omit for the first. */
  setup?: string | null;
  /** Engine: delete the downloaded files once the installed game checked out. */
  wipeSetup?: boolean;
  /** A desktop shortcut once the game is in the library. */
  shortcut?: boolean;
}

/** `model::PriorityMode` — `balanced`: below normal priority, so the computer stays usable. */
export type InstallPriority = "balanced" | "full";

/** `installer::VerifyProgress`. */
export interface VerifyProgress {
  filesDone: number;
  filesTotal: number;
  bytesDone: number;
  bytesTotal: number;
  /** The file being hashed. */
  current: string;
}

/** `model::VerifyUpdate` — payload of `vanta://install-verify`. */
export type VerifyUpdate = { completedId: number } & VerifyProgress;

/** `installer::VerifyReport`. */
export interface VerifyReport {
  ok: number;
  corrupt: number;
  missing: number;
  /** Manifest lines pointing outside the download (never read). */
  rejected: number;
  /** First problem files (at most 50). */
  problems: string[];
  /** No manifest line could be read. */
  noManifest: boolean;
}

export interface TorrentSettings {
  /** The folder new downloads go into (resolved, also when default). */
  downloadDir: string;
  /** No folder chosen: `Downloads\Vanta Deck`. */
  isDefault: boolean;
  /** The folder films and series go into (resolved, also when none is chosen). */
  mediaDir: string;
  /** No film folder chosen: `downloadDir`. */
  mediaIsDefault: boolean;
  seedOnComplete: boolean;
  /** KiB/s; `null` = unlimited. */
  downloadLimitKbps: number | null;
  uploadLimitKbps: number | null;
}

export interface TorrentSettingsInput {
  /** `null` = back to the default folder. */
  downloadDir: string | null;
  /** `null` = films go where the other downloads go. */
  mediaDir: string | null;
  seedOnComplete: boolean;
  /** KiB/s; `null` or `0` = unlimited. */
  downloadLimitKbps: number | null;
  uploadLimitKbps: number | null;
}

// ── Storage, maintenance, automation (Step 4) ─────────────────────────────

/** `storage::model::Breakdown` — the used part of a drive, split. */
export interface DriveBreakdown {
  gamesBytes: number;
  downloadsBytes: number;
  appDataBytes: number;
  otherBytes: number;
}

/** `storage::model::Drive` */
export interface Drive {
  /** `C:\` */
  mount: string;
  label: string;
  totalBytes: number;
  freeBytes: number;
  isSystem: boolean;
  /** `null` when only the totals were asked for. */
  breakdown: DriveBreakdown | null;
}

/** `storage::model::GameStorage` */
export interface GameStorage {
  gameId: string;
  title: string;
  installDir: string;
  drive: string | null;
  /** `null` = the folder is missing. */
  sizeBytes: number | null;
  lastPlayedAt: number | null;
  coverPath: string | null;
}

/** `storage::model::FolderEntry` */
export interface FolderEntry {
  name: string;
  path: string;
  bytes: number;
  files: number;
  /** `false` = the files lying directly in the analysed folder, as one row. */
  isDir: boolean;
  /** A Windows housekeeping folder that measured 0 B (`$RECYCLE.BIN`…): hidden by default. */
  hidden: boolean;
}

/** `storage::model::FolderScan` */
export interface FolderScan {
  path: string;
  parent: string | null;
  totalBytes: number;
  totalFiles: number;
  entries: FolderEntry[];
  /** Children beyond the 200 listed (their sizes are in the total). */
  more: number;
  skipped: number;
  cancelled: boolean;
}

/** `storage::model::ScanProgress` — payload of `vanta://storage-scan-progress`. */
export interface StorageScanProgress {
  done: number;
  total: number;
  current: string;
}

/** `maintenance::runtimes::RuntimeId` */
export type RuntimeId = "vcRedistX64" | "vcRedistX86" | "dotnetDesktop" | "directX";
export type RuntimeState = "installed" | "partial" | "missing";

/** `maintenance::runtimes::RuntimeStatus` */
export interface RuntimeStatus {
  id: RuntimeId;
  name: string;
  state: RuntimeState;
  detail: string;
}

/** `maintenance::caches::CacheId` */
export type CacheId =
  | "directXShader"
  | "nvidiaDx"
  | "nvidiaGl"
  | "amdDx"
  | "userTemp"
  | "restoreBackups"
  | "steamHtml"
  | "epicWeb"
  | "discordCache";

/** `maintenance::caches::CacheGroup` — `shader` caches are rebuilt on the next game launch. */
export type CacheGroup = "safe" | "shader";

/** `maintenance::caches::CacheTarget` */
export interface CacheTarget {
  id: CacheId;
  group: CacheGroup;
  /** `null` = not on this PC. */
  path: string | null;
  bytes: number;
  files: number;
}

/** `maintenance::caches::Cleaned` */
export interface CacheCleaned {
  freedBytes: number;
  removedFiles: number;
  /** In use, read-only or refusing access: left alone. */
  skippedFiles: number;
}

/** `maintenance::caches::CleanReport` */
export interface CleanReport {
  total: CacheCleaned;
  targets: Array<{ id: CacheId } & CacheCleaned>;
}

/** `maintenance::stats::MaintenanceStats` — the lifetime freed-space counter. */
export interface MaintenanceStats {
  totalFreedBytes: number;
  cleanRuns: number;
  lastCleanedAt: number | null;
}

/** `maintenance::system::FeatureState` — `notSet` = no registry value (Windows default / unsupported). */
export type FeatureState = "on" | "off" | "notSet";

/** `maintenance::system::StartupItem` — a program in the user's `Run` key (name only, no arguments). */
export interface StartupItem {
  name: string;
  program: string;
}

/** `core::power::ActivePlan`. Shown through `lib/power-plan.ts`: `name` is in Windows' language. */
export interface ActivePowerPlan {
  /** Lowercase. */
  guid: string;
  name: string | null;
}

/** `maintenance::system::Readiness` — read-only game readiness of this PC. */
export interface Readiness {
  gameMode: FeatureState;
  hags: FeatureState;
  /** `null` when `powercfg` failed. */
  powerPlan: ActivePowerPlan | null;
  startup: StartupItem[];
}

/** `automation::model::Trigger` */
export type AutomationTrigger = "gameLaunched" | "gameExited" | "saveSynced" | "saveSyncFailed" | "allDownloadsCompleted";
export type PowerPlan = "balanced" | "highPerformance";

/**
 * `automation::model::Action`. While the game runs: `networkDpiProfile` stops the DPI engine (`stop`) or uses one of
 * its profiles ({@link DpiProfileId}), `fanProfile` uses a fan profile ({@link FanProfileId}).
 */
export type AutomationAction =
  | { kind: "pauseDownloads" }
  | { kind: "limitDownloads"; kbps: number }
  | { kind: "powerPlan"; plan: PowerPlan }
  | { kind: "notify" }
  | { kind: "cloudBackup" }
  | { kind: "systemSleep" }
  | { kind: "closeProcesses"; names: string[] }
  | { kind: "fanProfile"; profile: string }
  | { kind: "networkDpiProfile"; profile: string };

/** `automation::model::Rule` */
export interface AutomationRule {
  id: string;
  name: string;
  trigger: AutomationTrigger;
  /** `null` = any game. */
  gameId: string | null;
  gameTitle: string | null;
  action: AutomationAction;
  enabled: boolean;
  createdAt: number;
}

/** `automation::model::RuleInput` */
export interface AutomationRuleInput {
  name: string;
  trigger: AutomationTrigger;
  gameId: string | null;
  action: AutomationAction;
}

/** `automation::model::Template` */
export type AutomationTemplate =
  | "pauseDownloads"
  | "highPerformance"
  | "limitDownloads"
  | "competitivePause"
  | "competitiveLimit"
  | "cloudSaveOnExit"
  | "notifyWhenDownloadsDone"
  | "sleepWhenDownloadsDone";

/** `automation::model::LogEntry` */
export interface AutomationLog {
  id: number;
  ruleId: string | null;
  ruleName: string | null;
  event: string;
  outcome: "ok" | "skipped" | "failed";
  message: string;
  at: number;
}

/** `automation::model::Notice` — payload of `vanta://automation-notice`. */
export interface AutomationNotice {
  title: string;
  message: string;
}

/** `automation::model::SleepNotice` — payload of `vanta://sleep-countdown`. */
export interface SleepNotice {
  active: boolean;
  /** Unix seconds at which the PC sleeps unless cancelled. */
  deadlineAt: number;
  totalSecs: number;
  /** `""` when `origin` is `installs`. */
  ruleName: string;
  /** `installs`: "Kur ve unut" asked for it once its installs finished (Step 16.17). */
  origin: "rule" | "installs";
}

/** `automation::model::EngineStatus` */
export interface EngineStatus {
  powerPlan: ActivePowerPlan | null;
  /** Rules whose lasting action is in force (a game they fired for is running). */
  activeRuleIds: string[];
  sleep: SleepNotice | null;
}

/** `automation::game_mode::DpiChoice` — the **network** DPI engine (not a mouse's): left alone, stopped, or its lightest profile. */
export type GameModeDpi = "leave" | "stop" | "light";
/** Fan profiles game mode may ask for (never `bios`). */
export type GameModeFan = "silent" | "balanced" | "gaming" | "max";

/** `automation::game_mode::GameModeSettings` */
export interface GameModeSettings {
  autoOnLaunch: boolean;
  pauseDownloads: boolean;
  highPerformance: boolean;
  /** `null` = leave the fans alone. */
  fanProfile: GameModeFan | null;
  dpi: GameModeDpi;
}

/** `automation::game_mode::Part` */
export type GameModePart = "downloads" | "power" | "fans" | "dpi";
/**
 * `automation::game_mode::PartOutcome`: `applied` (done, or asked of the fans / DPI module, which act only while
 * their service runs), `shared` (a rule had done it already), `overruled` (a rule holds it with another value),
 * `skipped` (no High Performance plan on this PC), `failed`, `untouched` ("Dokunma").
 */
export type GameModeOutcome = "applied" | "shared" | "overruled" | "skipped" | "failed" | "untouched";

/** `automation::game_mode::GameModeView` — answer of the game mode commands and payload of `vanta://game-mode`. */
export interface GameModeView {
  on: boolean;
  source: "manual" | "auto" | null;
  /** Unix seconds it came on. */
  since: number | null;
  settings: GameModeSettings;
  /** What each part did when it came on; empty while off. */
  parts: Array<{ part: GameModePart; outcome: GameModeOutcome }>;
  highPerformanceAvailable: boolean;
}

/** `automation::dry_run::DryRun` — what a rule would do on this PC (nothing is done). */
export interface DryRunLine {
  ok: boolean;
  text: string;
}
export interface DryRun {
  ruleName: string;
  ok: boolean;
  lines: DryRunLine[];
}

/** `core::service_status::ServiceStatus` — every Phase 3 component answers with this. */
export type ServiceStatus =
  | { state: "notInstalled" }
  | { state: "stopped" }
  | { state: "needsElevation" }
  | { state: "running" }
  | { state: "error"; code: string; message: string };

/** `network::model::NetworkServices` */
export interface NetworkServices {
  dpi: ServiceStatus;
}

/** `network::model::ProfileId` */
export type DnsProfileId = "cloudflare" | "cloudflare_malware" | "quad9" | "adguard" | "google" | "custom";

/** `network::model::Servers` */
export interface DnsServers {
  ipv4: string[];
  ipv6: string[];
}

/** `network::model::DnsProfile` — `dohTemplate: null` = plain DNS. */
export interface DnsProfile extends DnsServers {
  id: DnsProfileId;
  dohTemplate: string | null;
}

/** `network::model::CustomInput` — checked in Rust (at most two addresses per family, an https address). */
export interface CustomDnsInput extends DnsServers {
  dohTemplate: string | null;
}

/** `network::model::DohMode` — `auto`: some queries may still go out unencrypted. */
export type DohMode = "on" | "auto" | "off";

/** `network::model::FamilyDns` */
export interface FamilyDns {
  servers: string[];
  /** From DHCP / the router. */
  automatic: boolean;
}

/** `network::model::Adapter` — a connected Ethernet or Wi-Fi adapter. */
export interface DnsAdapter {
  name: string;
  description: string;
  kind: "ethernet" | "wifi";
  interfaceIndex: number;
  interfaceGuid: string;
  dhcp: boolean;
  ipv4: FamilyDns;
  ipv6: FamilyDns;
  doh: DohMode;
  /** The known profile whose servers it uses. */
  profile: DnsProfileId | null;
  /** Static servers it had before Vanta Deck changed them. */
  previous: DnsServers | null;
}

/** `network::model::DnsState` */
export interface DnsState {
  adapters: DnsAdapter[];
  dohSupported: boolean;
  presets: DnsProfile[];
  custom: DnsProfile | null;
  /** Applied last. */
  selected: DnsProfileId;
}

/** `network::model::DnsChange` — read back from Windows after the change. */
export interface DnsChange {
  state: DnsState;
  /** `false` only when IPv6 is on and its servers were not taken; with IPv6 off there is nothing to apply. */
  ipv6Applied: boolean;
  /** Reset of an adapter with a fixed IP address: its earlier static servers came back. */
  restoredStatic: boolean;
  /** `false`: no name could be looked up afterwards. */
  resolves: boolean;
}

/** `network::model::ProbeReport` */
export interface ProbeReport {
  /** Exactly one of `latencyMs` and `error` is set. */
  results: Array<{ profile: DnsProfileId; latencyMs: number | null; error: ErrorCode | null }>;
  fastest: DnsProfileId | null;
}

// ── DPI engine (`network::dpi::model`) ────────────────────────────────────

/** `vanta_dpi_service::profiles::Profile`, the ready-made ones. */
export type DpiProfileId = "turkey_balanced" | "turkey_disorder" | "turkey_fake_ttl_low" | "turkey_minimal";
export type DpiScopeMode = "list_only" | "all_except_excluded";
/** `exclude` beats `include` and everything learned. */
export type DpiTier = "exclude" | "include";
export type DpiDomainEdit = "add" | "remove" | "enable" | "disable";
export type DpiLearnedAction = "promote" | "exclude" | "remove";

export interface DpiSettings {
  profile: DpiProfileId;
  scopeMode: DpiScopeMode;
  autoLearn: boolean;
  /** Drop QUIC handshakes, so browsers fall back to TCP. */
  quicDrop: boolean;
  discordUdpVoice: boolean;
  /** Changing it shows a UAC prompt. */
  startOnBoot: boolean;
}

/** `vanta_dpi_service::auto_list::LearnedDomain` */
export interface DpiLearnedDomain {
  domain: string;
  /** Unix seconds. */
  learnedAt: number;
  reason: "tcp_reset" | "no_answer";
}

export interface DpiDomainList {
  builtin: Array<{ id: string; domains: Array<{ domain: string; enabled: boolean }> }>;
  own: string[];
}

export interface DpiState {
  status: ServiceStatus;
  /** In force now; differs from the settings while a rule asks for another one. `null` = not running. */
  activeProfile: DpiProfileId | null;
  /** Since the service started; `handled` says nothing about whether a site opened. */
  counters: { startedAt: number; handled: number; excluded: number; learned: number } | null;
  /** What bothers a running service. */
  warning: ErrorCode | null;
  settings: DpiSettings;
  /** An automation rule stopped the service or switched its profile. */
  heldByRule: boolean;
  /** Newest first. */
  autoLearned: DpiLearnedDomain[];
  include: DpiDomainList;
  exclude: DpiDomainList;
  conflictingProcesses: string[];
  /** DNS is encrypted on every connected adapter; `null` = not known (yet). */
  dohActive: boolean | null;
  /** Of the service this app brings; `updateAvailable` = another build of it is installed. */
  serviceVersion: string;
  updateAvailable: boolean;
  filesMissing: boolean;
}

// ── Hardware and fans (`hardware::model`, `vanta_hw_service`) ────────────

/** `vanta_hw_service::profiles::BUILTIN` */
export type FanProfileId = "bios" | "silent" | "balanced" | "gaming" | "max";

/** A temperature (°C) and the duty (%) a fan has there. */
export interface CurvePoint {
  temp: number;
  duty: number;
}

/** `vanta_hw_service::config::FanMode` */
export type FanMode = { kind: "bios" } | { kind: "fixed"; duty: number } | { kind: "curve"; points: CurvePoint[] };

/** `vanta_hw_service::config::FanSettings`; the service refuses values out of its bounds. */
export interface FanSettings {
  mode: FanMode;
  /** `cpu`, `gpu` or a board sensor's id. */
  sensors: string[];
  combine: "max" | "avg";
  /** 0–20 °C. */
  hysteresisC: number;
  /** 0–60 s. */
  smoothingSecs: number;
  /** Percent per second. */
  rampUp: number;
  rampDown: number;
  minDuty: number;
  zeroRpm: boolean;
  kickStart: boolean;
}

export interface FanProfile {
  id: string;
  name: string;
  /** Fans set differently from the rest. */
  fans: Partial<Record<string, FanSettings>>;
  others: FanSettings;
  /** The last curve of a fan that has a fixed speed now. */
  curves: Partial<Record<string, CurvePoint[]>>;
}

/** What one save changes in a profile; `null`: that fan follows the profile's `others` again. */
export type FanChanges = Record<string, FanSettings | null>;

/** What the user said about a fan. */
export interface FanLabel {
  fanId: string;
  name: string | null;
  hidden: boolean;
  /** Its place in the list; `null` = after the placed ones. */
  position: number | null;
  /** Must never stand still, e.g. a pump. */
  protected: boolean;
}

/** `hardware_get_state`: what changes when somebody changes it. */
export interface HardwareState {
  status: ServiceStatus;
  /** Chosen by the user. */
  activeProfile: string;
  /** Used by an automation rule instead, right now. */
  heldProfile: string | null;
  profiles: FanProfile[];
  fans: FanLabel[];
  /** Windows starts the service itself. Changing it shows a UAC prompt. */
  startOnBoot: boolean;
  filesMissing: boolean;
  /** Of the service this app brings; `updateAvailable` = another build of it is installed. */
  serviceVersion: string;
  updateAvailable: boolean;
  /** The installed PawnIO driver's version; `null` = none. */
  pawnioVersion: string | null;
}

/** `null` in a reading = not known here, never zero. */
export interface CpuReading {
  name: string;
  /** Needs the service. */
  tempC: number | null;
  ccdTempsC: number[];
  loadPercent: number | null;
  clockMhz: number | null;
  /** Needs the service. */
  powerW: number | null;
}

export interface GpuReading {
  name: string;
  tempC: number | null;
  coreMhz: number | null;
  memoryMhz: number | null;
  powerW: number | null;
  vramUsedBytes: number | null;
  vramTotalBytes: number | null;
  loadPercent: number | null;
  fanPercent: number | null;
  fanRpm: number | null;
}

export interface FanReading {
  id: string;
  /** The chip's own name for the socket. */
  label: string;
  rpm: number | null;
  dutyPercent: number | null;
  controllable: boolean;
  /** Cools the processor: the service never stops it. Missing from an older service. */
  cpu?: boolean;
}

/** `vanta_hw_service::model::Readings` */
export interface HardwareReadings {
  cpu: CpuReading;
  gpus: GpuReading[];
  memory: { usedBytes: number; totalBytes: number };
  /** Needs the service. */
  drives: Array<{ name: string; nvme: boolean; tempC: number | null }>;
  board: {
    name: string | null;
    chips: Array<{ name: string; id: number; revision: number; baseAddress: number; readOnly: boolean }>;
    temps: Array<{ id: string; label: string; tempC: number }>;
  };
  fans: FanReading[];
}

/** An error or warning of the service: a `hardware.*` code and Turkish fallback text. */
export interface HardwareProblem {
  code: string;
  message: string;
}

/** Why a fan does what it does (`vanta_hw_service::engine::Control`). */
export type FanControl = "bios" | "fixed" | "curve" | "identify" | "calibrating" | "boost" | "critical" | "lostSensor";

export interface FanStatus {
  control: FanControl;
  targetDuty: number | null;
  /** Where the ramp is going. Missing from an older service, like the next one. */
  goalDuty?: number | null;
  /** The slowest it turns: the setting, what calibration found or what a stopping fan taught. */
  floorDuty?: number | null;
  /** Where on its curve the fan stands (smoothed). */
  tempC: number | null;
  stalled: boolean;
}

export interface FanCalibration {
  /** `false`: the socket is empty, or the fan has no speed signal. */
  connected: boolean;
  maxRpm: number;
  minSpinDuty: number;
  startDuty: number;
}

/** What the running service does (`hardware::model::LiveService`). */
export interface LiveHardwareService {
  profile: string;
  engine: {
    critical: boolean;
    boostSecsLeft: number;
    /** `fraction`: 0–1 over the whole run; `waiting`: whose turn comes later, missing from an older service. */
    calibration: { fan: string; number: number; total: number; phase: "spinUp" | "slowDown" | "startUp"; fraction: number; waiting?: string[] } | null;
    fans: Partial<Record<string, FanStatus>>;
    warnings: HardwareProblem[];
  };
  driver: { connected: boolean; problems: HardwareProblem[] };
  calibrations: Partial<Record<string, FanCalibration>>;
  /** Why fans are the BIOS's although the profile says otherwise. */
  controlError: HardwareProblem | null;
}

/** `hardware::model::Telemetry`: one second of measurements. */
export interface HardwareTelemetry {
  /** Only ever grows. */
  seq: number;
  readings: HardwareReadings;
  volumes: Array<{ mount: string; totalBytes: number; freeBytes: number }>;
  /** `null`: measured by the app itself, without the service. */
  service: LiveHardwareService | null;
}

export interface HardwareUninstallReport {
  /** PawnIO stayed: other programs use it too. */
  pawnioLeft: boolean;
  /** A killed service left fans at its own speed: the BIOS takes them back at the next start of Windows. */
  restartNeeded: boolean;
}

export interface DpiUninstallReport {
  /** Another program uses the shared WinDivert driver, so it stayed. */
  driverLeft: boolean;
}

export interface DpiAccessResult {
  target: "discord" | "steam";
  /** Exactly one of the two is set. */
  latencyMs: number | null;
  error: ErrorCode | null;
}

export interface DpiAccessReport {
  results: DpiAccessResult[];
  engineRunning: boolean;
}

export interface DpiProfileSearch {
  /** Empty `results`: the service did not take the profile in time. */
  trials: Array<{ profile: DpiProfileId; results: DpiAccessResult[] }>;
  /** Only a suggestion; `null` = none opened Discord. */
  best: DpiProfileId | null;
}

// ── ClawdStage (`modules::clawdstage::model`) ─────────────────────────────

export type ClawdstagePhase = "off" | "installing" | "starting" | "running" | "stopping" | "removing" | "failed";

/** Everything the section in the settings shows. Never holds the API's port or token. */
export interface ClawdstageState {
  installed: boolean;
  /** What is installed, or would be. */
  version: string;
  downloadBytes: number;
  /** A newer one; only while it is on. */
  update: ClawdstageUpdate | null;
  /** The version it is being updated to. */
  updating: string | null;
  phase: ClawdstagePhase;
  problem: ClawdstageProblem | null;
  enabled: boolean;
  /** To the hooks in Claude Code's settings. */
  agreed: boolean;
  pauseInGames: boolean;
  pausedByUser: boolean;
  pausedByGame: boolean;
  /** Not running, and the last end was no proper one. */
  hooksMayRemain: boolean;
  /** What the running program says. */
  live: ClawdstageLive | null;
}

export interface ClawdstageUpdate {
  version: string;
  /** It needs a newer Vanta Deck first. */
  needsApp: boolean;
}

export interface ClawdstageProblem extends ErrorCode {
  message: string;
  /** Its own last words, in English. */
  detail: string | null;
}

export interface ClawdstageLive {
  cardSettings: ClawdstageCardSettings;
  /** Entries that hide projects: names or full paths, as `hide(entry, false)` wants them. */
  hidden: string[];
  hooksAgreed: boolean;
  hooksInstalled: boolean;
  paused: boolean;
  delivery: "offline" | "unknownApplication" | "onItsWay" | "done" | "refused" | "unknown";
  card: ClawdstageCard | null;
  /** `null` while no such page is wanted. */
  projectPage: ClawdstageProjectPage | null;
  projects: ClawdstageProject[];
  problems: Array<"allHooksOff" | "addressNotAllowed" | "unreadable" | "unknown">;
}

export interface ClawdstageCardSettings {
  showProject: boolean;
  showFolder: boolean;
  showFile: boolean;
  showAgents: boolean;
  showVerb: boolean;
  showTimer: boolean;
  activityType: "playing" | "watching";
  reportSeconds: number;
  /** How long an idle card stays; 0 is until Claude Code closes. */
  hideIdleMinutes: number;
  discordClientId: string | null;
  /** The buttons under the card; the last needs its text and its address. */
  clawdstageButton: boolean;
  projectButton: boolean;
  customButton: boolean;
  customButtonLabel: string | null;
  customButtonUrl: string | null;
}

/** `""` takes one of the texts back; `null` would change nothing. */
export type ClawdstageCardChanges = Partial<{ [K in keyof ClawdstageCardSettings]: NonNullable<ClawdstageCardSettings[K]> }>;

/**
 * What ClawdStage knows about the public page of the project on the card.
 * `none`: not found, or a hidden project's. `unknown`: GitHub could not be
 * asked just now. `other`: a word of a newer version.
 */
export type ClawdstageProjectPage = "asking" | "public" | "none" | "unknown" | "other";

export interface ClawdstageCard {
  activityType: "playing" | "watching";
  details: string | null;
  state: string | null;
  /** Unix milliseconds. */
  startedAt: number | null;
  /** From the one folder the CSP allows. */
  image: string | null;
  imageText: string | null;
  /** Two at most, as Discord shows them. */
  buttons: ClawdstageCardButton[];
}

export interface ClawdstageCardButton {
  label: string;
  url: string;
}

export interface ClawdstageProject {
  path: string;
  name: string;
  hidden: boolean;
}

export type IpcErrorKind =
  | "io"
  | "tauri"
  | "db"
  | "secret"
  | "http"
  | "image"
  | "notFound"
  | "invalidInput"
  | "conflict"
  | "elevationCancelled"
  | "cancelled"
  | "remote"
  | "authRequired"
  | "googleClientMissing"
  | "integrity"
  | "restoreFailed";

/** Window labels from `tauri.conf.json`. */
export type WindowLabel = "main" | "tray-widget";

// ── Command table ─────────────────────────────────────────────────────────

type NoArgs = Record<string, never>;

interface Commands {
  app_info: { args: NoArgs; result: AppInfo };
  core_status: { args: NoArgs; result: CoreStatus };
  open_data_dir: { args: NoArgs; result: void };
  diagnostics_report: { args: { lines: number }; result: DiagnosticsReport };
  diagnostics_open_log_dir: { args: NoArgs; result: void };
  app_start_with_windows: { args: NoArgs; result: StartWithWindows };
  app_set_start_with_windows: { args: { on: boolean }; result: StartWithWindows };
  update_status: { args: NoArgs; result: UpdateStatus };
  watch_catalog_state: { args: NoArgs; result: WatchSourceState };
  watch_catalog_open: { args: NoArgs; result: WatchSourceState };
  watch_catalog_refresh: { args: NoArgs; result: { failed: boolean; added: number } };
  watch_catalog_list: { args: NoArgs; result: WatchEntry[] };
  watch_catalog_detail: { args: { id: string }; result: WatchDetail };
  watch_catalog_covers: { args: { ids: string[] }; result: null };
  watch_catalog_download: { args: { id: string; season: number | null; episode: number | null }; result: null };
  update_check: { args: NoArgs; result: UpdateStatus };
  update_install: { args: { confirmed: boolean }; result: UpdateStatus };
  update_set_auto_check: { args: { on: boolean }; result: UpdateStatus };
  update_open_notes: { args: NoArgs; result: void };
  get_appearance: { args: NoArgs; result: Appearance };
  set_appearance: { args: { appearance: Appearance }; result: Appearance };
  show_main_window: { args: { page: string | null }; result: void };
  hide_main_window: { args: NoArgs; result: void };
  toggle_tray_widget: { args: NoArgs; result: void };
  quit_app: { args: NoArgs; result: void };
  confirm_quit: { args: NoArgs; result: void };
  splash_show: { args: NoArgs; result: void };
  splash_done: { args: NoArgs; result: void };
  main_ready: { args: { marks: PageMarks }; result: boolean };
  main_sleep_answer: { args: { leaves: unknown }; result: void };
  take_missed_events: { args: NoArgs; result: unknown[] };
  tray_widget_ready: { args: { marks: PageMarks }; result: void };
  page_failed: { args: { failure: PageFailure }; result: void };
  // library
  list_games: { args: NoArgs; result: Game[] };
  scan_folder: { args: { path: string }; result: ScanReport };
  import_games: { args: { games: NewGame[] }; result: ImportReport };
  add_game_manual: { args: { title: string; exePath: string }; result: Game };
  update_game: { args: { id: string; patch: GamePatch }; result: Game };
  set_favorite: { args: { id: string; favorite: boolean }; result: Game };
  library_set_play_state: { args: { id: string; state: PlayState | null }; result: Game };
  library_answer_copies: { args: { gameId: string; others: string[]; same: boolean }; result: null };
  set_run_as_admin: { args: { id: string; enabled: boolean }; result: Game };
  library_shortcut: { args: { id: string }; result: boolean };
  library_set_shortcut: { args: { id: string; on: boolean }; result: boolean };
  library_find_store_games: { args: NoArgs; result: StoreFind };
  library_import_store_games: { args: { keys: StoreKey[] }; result: ImportReport };
  library_set_launch_via_store: { args: { gameId: string; enabled: boolean }; result: Game };
  get_library_settings: { args: NoArgs; result: LibrarySettings };
  set_library_settings: { args: { settings: LibrarySettings }; result: LibrarySettings };
  library_steam_accounts: { args: NoArgs; result: SteamAccounts };
  library_set_steam_accounts: { args: { ids: number[] }; result: SteamAccounts };
  remove_game: { args: { id: string }; result: void };
  launch_game: { args: { id: string }; result: GameStatus };
  running_games: { args: NoArgs; result: GameStatus[] };
  open_game_folder: { args: { id: string }; result: void };
  list_scan_roots: { args: NoArgs; result: ScanRoot[] };
  remove_scan_root: { args: { id: number }; result: ScanRoot[] };
  library_ignored_paths: { args: NoArgs; result: IgnoredPath[] };
  library_ignore_path: { args: { path: string }; result: IgnoredPath[] };
  library_ignore_game: { args: { gameId: string }; result: IgnoredPath[] };
  library_unignore_path: { args: { id: number }; result: IgnoredPath[] };
  search_artwork_games: { args: { term: string }; result: SgdbGame[] };
  list_artwork: { args: { sgdbGameId: number; kind: ArtworkKind }; result: ArtworkOption[] };
  apply_artwork: {
    args: { gameId: string; kind: ArtworkKind; url: string; sgdbGameId: number | null };
    result: Game;
  };
  set_local_artwork: { args: { gameId: string; kind: ArtworkKind; path: string }; result: Game };
  clear_artwork: { args: { gameId: string; kind: ArtworkKind }; result: Game };
  steamgriddb_key_status: { args: NoArgs; result: boolean };
  set_steamgriddb_key: { args: { key: string }; result: void };
  delete_steamgriddb_key: { args: NoArgs; result: void };
  open_steamgriddb_key_page: { args: NoArgs; result: null };
  fetch_missing_artwork: { args: NoArgs; result: ArtworkBatchReport };
  get_game_patch_notes: { args: { gameId: string; forceRefresh: boolean }; result: PatchNotes };
  open_patch_note: { args: { gameId: string; itemId: string }; result: null };
  open_patch_link: { args: { gameId: string; itemId: string; blockIndex: number }; result: null };
  library_update_game_extras: { args: { gameId: string; launchArgs: string | null; notes: string | null }; result: Game };
  library_get_pcgw_info: { args: { gameId: string; forceRefresh: boolean }; result: PcgwInfo };
  library_open_reference_link: { args: { gameId: string; target: ReferenceTarget }; result: null };
  library_list_screenshots: { args: { gameId: string }; result: Screenshot[] };
  library_prepare_screenshot_thumb: { args: { gameId: string; screenshotId: string }; result: string };
  library_prepare_screenshot_preview: { args: { gameId: string; screenshotId: string }; result: string };
  library_open_screenshot_folder: { args: { gameId: string; screenshotId: string }; result: null };
  library_move_game: { args: { gameId: string; targetParentDir: string }; result: GameMoveReport };
  library_cancel_game_move: { args: { gameId: string }; result: null };
  library_uninstall_plan: { args: { gameId: string; measured: boolean }; result: UninstallPlan };
  library_uninstall: { args: { gameId: string; folder: string; method: UninstallMethod }; result: UninstallReport };
  library_reveal_folder: { args: { gameId: string }; result: null };
  // cloud save
  cloud_status: { args: NoArgs; result: CloudStatus };
  cloud_connect: { args: { clientId: string; clientSecret: string }; result: CloudStatus };
  cloud_cancel_connect: { args: NoArgs; result: void };
  cloud_reopen_consent: { args: NoArgs; result: void };
  cloud_disconnect: { args: { forgetClient: boolean }; result: CloudStatus };
  cloud_update_settings: { args: { settings: CloudSettings }; result: CloudStatus };
  cloud_refresh_manifest: { args: NoArgs; result: ManifestRefresh };
  cloud_search_manifest: { args: { query: string }; result: string[] };
  cloud_games: { args: NoArgs; result: CloudGame[] };
  cloud_game_detail: { args: { gameId: string }; result: CloudGameDetail };
  cloud_detect_paths: { args: { gameId: string; manifestName: string | null }; result: CloudGame };
  cloud_add_path: { args: { gameId: string; path: string }; result: CloudGame };
  cloud_remove_path: { args: { gameId: string; template: string }; result: CloudGame };
  cloud_set_game_auto: { args: { gameId: string; enabled: boolean }; result: CloudGame };
  cloud_backup_game: { args: { gameId: string; force: boolean }; result: BackupResult };
  cloud_backup_all: { args: NoArgs; result: BackupAllReport };
  cloud_save_cancel_backup: { args: { gameId: string }; result: boolean };
  cloud_save_cancel_all_backups: { args: NoArgs; result: boolean };
  cloud_scan_remote: { args: NoArgs; result: RemoteScanReport };
  cloud_unmatched: { args: NoArgs; result: UnmatchedBackup[] };
  cloud_link_backup: { args: { gameId: string; orphanId: string }; result: null };
  cloud_delete_backup: { args: { gameId: string }; result: number };
  cloud_restore: { args: { gameId: string; snapshotId: string }; result: RestoreReport };
  cloud_set_game_ignored: { args: { gameId: string; ignored: boolean }; result: CloudGame };
  cloud_scan_disk: { args: NoArgs; result: CloudGame[] };
  cloud_archives: { args: NoArgs; result: CloudGame[] };
  catalog_list_sources: { args: NoArgs; result: CatalogSource[] };
  catalog_suggested: { args: NoArgs; result: SuggestedCatalog[] };
  catalog_tool_state: { args: NoArgs; result: CatalogToolState };
  catalog_tool_open: { args: NoArgs; result: CatalogToolState };
  catalog_dismiss_switched_off: { args: NoArgs; result: null };
  catalog_add_source: { args: { url: string; enabled: boolean }; result: CatalogSource };
  catalog_remove_source: { args: { id: number }; result: null };
  catalog_toggle_source: { args: { id: number; enabled: boolean }; result: CatalogSource };
  catalog_refresh_sources: { args: { sourceId: number | null }; result: CatalogRefreshReport };
  catalog_query: { args: { query: CatalogQuery }; result: CatalogPage };
  catalog_resolve_covers: { args: { titles: string[] }; result: CatalogCover[] };
  catalog_download_item: { args: { id: number }; result: null };
  catalog_open_link: { args: { id: number; index: number }; result: null };
  torrent_inspect: { args: { source: TorrentInspectSource }; result: number };
  torrent_cancel_inspect: { args: { id: number }; result: null };
  torrent_add: { args: { id: number; destination: string | null; selectedFiles: number[] | null; plan: InstallPlan | null }; result: null };
  torrent_set_install_plan: { args: { id: number; plan: InstallPlan | null }; result: null };
  torrent_cancel_auto_install: { args: { id: number }; result: null };
  torrent_retry_auto_install: { args: { id: number }; result: null };
  torrent_destination_space: { args: { destination: string | null; film: boolean }; result: DestinationSpace };
  torrent_list: { args: NoArgs; result: TorrentRow[] };
  torrent_pause_all: { args: NoArgs; result: null };
  torrent_resume_all: { args: NoArgs; result: null };
  torrent_pause: { args: { id: number }; result: null };
  torrent_resume: { args: { id: number }; result: null };
  torrent_remove: { args: { id: number; deleteFiles: boolean }; result: null };
  torrent_open_folder: { args: { id: number }; result: null };
  torrent_release: { args: { id: number }; result: CompletedDownload };
  torrent_completed_list: { args: NoArgs; result: CompletedDownload[] };
  torrent_completed_remove: { args: { id: number; deleteFiles: boolean }; result: number };
  torrent_delete_setup: { args: { id: number }; result: DeletedSetup };
  torrent_completed_open_folder: { args: { id: number }; result: null };
  torrent_install_target: { args: { path: string }; result: InstallTarget };
  torrent_place_ready: { args: { id: number; target: string | null }; result: PlacedGame };
  torrent_cancel_place: { args: { id: number }; result: null };
  torrent_film_look: { args: { source: string }; result: FilmFolder };
  torrent_film_take: { args: { source: string }; result: TakenFilm };
  torrent_film_cancel: { args: Record<string, never>; result: null };
  media_list: { args: NoArgs; result: MediaList };
  media_title: { args: { id: string }; result: TitlePage };
  media_look: { args: NoArgs; result: null };
  media_rename: { args: { id: string; facts: TitleFacts }; result: string };
  media_merge: { args: { id: string; into: string }; result: string };
  media_mark: { args: { fileIds: string[]; watched: boolean }; result: null };
  media_place_file: { args: { fileId: string; place: FilePlace }; result: string };
  media_reveal: { args: { fileId: string }; result: null };
  media_roots: { args: NoArgs; result: MediaRoot[] };
  media_root_remove: { args: { id: number }; result: MediaRoot[] };
  media_scan: { args: { path: string; token: string }; result: MediaScan };
  media_scan_cancel: { args: { token: string }; result: null };
  media_scan_add: { args: { token: string; groups: number[]; anime: boolean }; result: ScanAdded };
  media_leave_out: { args: { id: string; out: boolean }; result: null };
  player_state: { args: NoArgs; result: PlayerState };
  player_install: { args: NoArgs; result: null };
  player_episodes: { args: { download: DownloadRef }; result: Episodes };
  player_play: { args: { download: DownloadRef; id: string | null }; result: null };
  player_call: { args: { download: DownloadRef; id: string; on: boolean }; result: null };
  set_player_settings: { args: { settings: Partial<PlayerSettings> }; result: PlayerState };
  torrent_verify_setup: { args: { id: number }; result: VerifyReport };
  torrent_install_probe: { args: { id: number; target: string }; result: ProbeReport };
  torrent_install_start: { args: { id: number; target: string; options: InstallOptionsInput }; result: InstallProgress };
  torrent_install_cancel: { args: { id: number }; result: InstallProgress };
  torrent_install_partial_info: { args: { id: number }; result: PartialInstall };
  torrent_install_clean_partial: { args: { id: number }; result: number };
  torrent_verify_installed: { args: { id: number }; result: VerifyReport };
  torrent_install_status: { args: NoArgs; result: InstallProgress | null };
  torrent_install_dismiss: { args: { id: number }; result: InstallProgress };
  torrent_settings: { args: NoArgs; result: TorrentSettings };
  set_torrent_settings: { args: { settings: TorrentSettingsInput }; result: TorrentSettings };
  storage_drives: { args: { detailed: boolean; refresh: boolean }; result: Drive[] };
  storage_games: { args: { refresh: boolean }; result: GameStorage[] };
  storage_scan_folder: { args: { path: string }; result: FolderScan };
  storage_cancel_scan: { args: NoArgs; result: null };
  storage_open_folder: { args: { path: string }; result: null };
  maintenance_runtimes: { args: NoArgs; result: RuntimeStatus[] };
  maintenance_open_runtime_download: { args: { id: RuntimeId }; result: null };
  maintenance_open_installed_apps: { args: NoArgs; result: null };
  maintenance_scan_caches: { args: NoArgs; result: CacheTarget[] };
  maintenance_clean_caches: { args: { ids: CacheId[] }; result: CleanReport };
  maintenance_stats: { args: NoArgs; result: MaintenanceStats };
  maintenance_readiness: { args: NoArgs; result: Readiness };
  automation_rules: { args: NoArgs; result: AutomationRule[] };
  automation_add_rule: { args: { rule: AutomationRuleInput }; result: AutomationRule };
  automation_add_template: { args: { template: AutomationTemplate; gameId: string | null }; result: AutomationRule };
  automation_set_rule_enabled: { args: { id: string; enabled: boolean }; result: null };
  automation_remove_rule: { args: { id: string }; result: null };
  automation_logs: { args: NoArgs; result: AutomationLog[] };
  automation_status: { args: NoArgs; result: EngineStatus };
  automation_test_rule: { args: { id: string }; result: DryRun };
  automation_cancel_sleep: { args: NoArgs; result: boolean };
  automation_game_mode: { args: NoArgs; result: GameModeView };
  automation_set_game_mode: { args: { on: boolean }; result: GameModeView };
  automation_save_game_mode: { args: { settings: GameModeSettings }; result: GameModeView };
  // network
  network_get_dns_state: { args: NoArgs; result: DnsState };
  network_apply_dns: { args: { interfaceIndex: number; profile: DnsProfileId; custom: CustomDnsInput | null }; result: DnsChange };
  network_reset_dns: { args: { interfaceIndex: number }; result: DnsChange };
  network_probe_dns: { args: NoArgs; result: ProbeReport };
  network_service_status: { args: NoArgs; result: NetworkServices };
  network_get_dpi_state: { args: NoArgs; result: DpiState };
  network_install_dpi: { args: NoArgs; result: DpiState };
  network_uninstall_dpi: { args: NoArgs; result: DpiUninstallReport };
  network_start_dpi: { args: { despiteOthers: boolean }; result: DpiState };
  network_stop_dpi: { args: NoArgs; result: DpiState };
  network_update_dpi_config: { args: { settings: DpiSettings }; result: DpiState };
  network_set_dpi_domain: { args: { domain: string; tier: DpiTier; edit: DpiDomainEdit }; result: DpiState };
  network_manage_auto_learned: { args: { domain: string; action: DpiLearnedAction }; result: DpiState };
  network_test_dpi_access: { args: NoArgs; result: DpiAccessReport };
  network_find_best_dpi_profile: { args: NoArgs; result: DpiProfileSearch };
  // clawdstage
  clawdstage_state: { args: NoArgs; result: ClawdstageState };
  clawdstage_install: { args: NoArgs; result: ClawdstageState };
  clawdstage_uninstall: { args: { deleteSettings: boolean }; result: ClawdstageState };
  clawdstage_switch: { args: { on: boolean; agree: boolean }; result: ClawdstageState };
  clawdstage_pause: { args: { on: boolean }; result: ClawdstageState };
  clawdstage_set_pause_in_games: { args: { on: boolean }; result: ClawdstageState };
  clawdstage_change: { args: { changes: ClawdstageCardChanges }; result: ClawdstageState };
  clawdstage_hide: { args: { entry: string; hidden: boolean }; result: ClawdstageState };
  clawdstage_set_hooks: { args: { on: boolean }; result: ClawdstageState };
  clawdstage_clean_hooks: { args: NoArgs; result: ClawdstageState };
  clawdstage_look_for_update: { args: NoArgs; result: ClawdstageState };
  clawdstage_update: { args: NoArgs; result: ClawdstageState };
  clawdstage_update_notice: { args: NoArgs; result: string | null };
  // hardware
  hardware_get_state: { args: NoArgs; result: HardwareState };
  hardware_next_telemetry: { args: { after: number | null }; result: HardwareTelemetry };
  hardware_install: { args: NoArgs; result: HardwareState };
  hardware_uninstall: { args: NoArgs; result: HardwareUninstallReport };
  hardware_start: { args: NoArgs; result: HardwareState };
  hardware_stop: { args: NoArgs; result: HardwareState };
  hardware_set_profile: { args: { profile: string }; result: HardwareState };
  hardware_set_fans: { args: { profile: string; changes: FanChanges }; result: HardwareState };
  hardware_set_fan_label: { args: { fan: string; name: string | null; hidden: boolean }; result: HardwareState };
  hardware_set_fan_order: { args: { fans: string[] }; result: HardwareState };
  hardware_set_fan_protected: { args: { fan: string; on: boolean }; result: HardwareState };
  hardware_set_start_on_boot: { args: { on: boolean }; result: HardwareState };
  hardware_boost: { args: { seconds: number }; result: null };
  hardware_identify_fan: { args: { fan: string }; result: null };
  hardware_calibrate: { args: { fans: string[] }; result: null };
}

export class IpcCallError extends Error {
  readonly command: string;
  /** `"unknown"` when the failure didn't come from `AppError` (e.g. not running in Tauri). */
  readonly kind: IpcErrorKind | "unknown";
  /** The failure's code and values, when Rust sent one (`message` stays the Turkish fallback). */
  readonly coded: ErrorCode | null;

  constructor(command: string, kind: IpcErrorKind | "unknown", message: string, coded: ErrorCode | null = null) {
    super(message);
    this.name = "IpcCallError";
    this.command = command;
    this.kind = kind;
    this.coded = coded;
  }
}

function isAppError(e: unknown): e is { kind: IpcErrorKind; message: string } {
  return (
    typeof e === "object" &&
    e !== null &&
    "kind" in e &&
    typeof e.kind === "string" &&
    "message" in e &&
    typeof e.message === "string"
  );
}

/** The text of a failed torrent preview, in the interface language when the failure is coded. */
export function failureText(update: { message: string; code?: string; params?: Record<string, number> }): string {
  return describeError(update.message, readErrorCode(update), getT());
}

/** A user-facing message for any rejection from `ipc.*`, in the interface language when the failure is coded. */
export function errorMessage(e: unknown): string {
  if (e instanceof IpcCallError) return describeError(e.message, e.coded, getT());
  if (e instanceof Error) return e.message;
  return String(e);
}

async function call<K extends keyof Commands>(
  command: K,
  args: Commands[K]["args"],
): Promise<Commands[K]["result"]> {
  if (!isTauri()) {
    throw new IpcCallError(command, "unknown", "Not running inside Tauri");
  }
  try {
    return await invoke<Commands[K]["result"]>(command, args);
  } catch (e) {
    if (isAppError(e)) throw new IpcCallError(command, e.kind, e.message, readErrorCode(e));
    throw new IpcCallError(command, "unknown", String(e));
  }
}

// ── Public surface ────────────────────────────────────────────────────────

/** Pages another window may open in `main`; mirrors `core::shell::NAVIGABLE_PAGES`. */
const LINKED_PAGES = ["downloads", "library", "cloud-save"] as const;
export type LinkedPage = (typeof LINKED_PAGES)[number];

export const ipc = {
  appInfo: () => call("app_info", {}),
  coreStatus: () => call("core_status", {}),
  /** Shows `main`; `page` also opens that page in it. */
  showMainWindow: (page: LinkedPage | null = null) => call("show_main_window", { page }),
  /** Hides `main` to the tray; the app keeps running. */
  hideMainWindow: () => call("hide_main_window", {}),
  /** Hides the widget if open, otherwise opens it bottom-right on the primary monitor. */
  toggleTrayWidget: () => call("toggle_tray_widget", {}),
  /** Quits, unless that would cut something short: then `main` asks first (`events.onQuitBlocked`). */
  quitApp: () => call("quit_app", {}),
  /** Main window only: the user's answer to that question. */
  confirmQuit: () => call("confirm_quit", {}),
  openDataDir: () => call("open_data_dir", {}),
  /** Main window only (Step 16 F5): the copyable diagnostics, at most 500 masked log lines. */
  diagnostics: {
    report: (lines: number) => call("diagnostics_report", { lines }),
    openLogDir: () => call("diagnostics_open_log_dir", {}),
  },
  /** Main window only: whether Windows starts the app in the tray at sign-in (read from the registry). */
  startWithWindows: () => call("app_start_with_windows", {}),
  /** Main window only: turns that on for this copy of the app, or off. Answers with the registry's new state. */
  setStartWithWindows: (on: boolean) => call("app_set_start_with_windows", { on }),
  /** Main window only: where an update stands (`events.onUpdateStatus` for changes). */
  updateStatus: () => call("update_status", {}),
  /** Main window only: asks the project's GitHub releases now. */
  updateCheck: () => call("update_check", {}),
  /**
   * Main window only: downloads and checks the signature. Without `confirmed`
   * that is all (`ready`, with what installing now would cut short, for the
   * question); with it, the user said yes: it installs and the app ends.
   */
  updateInstall: (confirmed: boolean) => call("update_install", { confirmed }),
  updateSetAutoCheck: (on: boolean) => call("update_set_auto_check", { on }),
  /** Main window only: the release page of the version on offer (an address Rust builds). */
  updateOpenNotes: () => call("update_open_notes", {}),
  /** Main window only: the page has rendered. `true` = the opening animation is still up. */
  mainReady: (marks: PageMarks) => call("main_ready", { marks }),
  /**
   * Main window only: the answer to `events.onMaySleep`. `null` = stay; otherwise
   * what the next page gets back as `window.__VANTA_WOKE__` (plain JSON, at most 256 KiB).
   */
  mainSleepAnswer: (leaves: unknown) => call("main_sleep_answer", { leaves }),
  /**
   * Main window only, once per page: what Rust kept while there was no
   * page (deep sleep, a start in the tray; `core::away_log`), oldest first, narrowed like the live events; an
   * entry that does not read is left out.
   */
  takeMissedEvents: async (): Promise<MissedEvent[]> =>
    (await call("take_missed_events", {})).flatMap((entry) => {
      const missed = readMissed(entry);
      return missed ? [missed] : [];
    }),
  /** Tray widget only: its page has drawn, the window may be shown. */
  trayWidgetReady: (marks: PageMarks) => call("tray_widget_ready", { marks }),
  /** A page or the whole window could not be drawn: one line in the log. */
  pageFailed: (failure: PageFailure) => call("page_failed", { failure }),
  /** The splash window only. */
  splash: {
    /** The first frame is drawn: the window may be seen. */
    show: () => call("splash_show", {}),
    /** The animation has played, or is not wanted. */
    done: () => call("splash_done", {}),
  },

  appearance: {
    get: () => call("get_appearance", {}),
    set: (appearance: Appearance) => call("set_appearance", { appearance }),
  },

  library: {
    list: () => call("list_games", {}),
    /** Preview only — writes nothing but the remembered scan root. */
    scan: (path: string) => call("scan_folder", { path }),
    import: (games: NewGame[]) => call("import_games", { games }),
    addManual: (title: string, exePath: string) => call("add_game_manual", { title, exePath }),
    update: (id: string, patch: GamePatch) => call("update_game", { id, patch }),
    setFavorite: (id: string, favorite: boolean) => call("set_favorite", { id, favorite }),
    setPlayState: (id: string, state: PlayState | null) => call("library_set_play_state", { id, state }),
    /** Are these copies (nodes of its `copies`) the same game? `library-changed` brings the new times. */
    answerCopies: (gameId: string, others: string[], same: boolean) => call("library_answer_copies", { gameId, others, same }),
    /** Elevation goes through Windows' own UAC prompt; the app never runs as admin. */
    setRunAsAdmin: (id: string, enabled: boolean) => call("set_run_as_admin", { id, enabled }),
    /** Whether the desktop shortcut Vanta made for the game is still there. */
    hasShortcut: (id: string) => call("library_shortcut", { id }),
    /** Puts one on the desktop or takes it away; answers whether there is one now. */
    setShortcut: (id: string, on: boolean) => call("library_set_shortcut", { id, on }),
    /** "Mağazalardan bul": reads the stores' own records; writes nothing. */
    findStoreGames: () => call("library_find_store_games", {}),
    /** Only `(store, storeId)` goes; Rust reads the folder and the `.exe` itself. */
    importStoreGames: (keys: StoreKey[]) => call("library_import_store_games", { keys }),
    /** "<Mağaza> üzerinden başlat" (Steam, Epic, Ubisoft Connect). */
    setLaunchViaStore: (gameId: string, enabled: boolean) => call("library_set_launch_via_store", { gameId, enabled }),
    settings: () => call("get_library_settings", {}),
    setSettings: (settings: LibrarySettings) => call("set_library_settings", { settings }),
    steamAccounts: () => call("library_steam_accounts", {}),
    /** The accounts whose time counts from now on; Rust reads them at once. */
    setSteamAccounts: (ids: number[]) => call("library_set_steam_accounts", { ids }),
    /** Forgets the record and cached artwork; never deletes game files. */
    remove: (id: string) => call("remove_game", { id }),
    launch: (id: string) => call("launch_game", { id }),
    running: () => call("running_games", {}),
    openFolder: (id: string) => call("open_game_folder", { id }),
    scanRoots: () => call("list_scan_roots", {}),
    /** Returns the folders that are left; nothing on the disk is touched. */
    removeScanRoot: (id: number) => call("remove_scan_root", { id }),
    ignoredPaths: () => call("library_ignored_paths", {}),
    /** "Not a game": the folder stays out of later scans. */
    ignorePath: (path: string) => call("library_ignore_path", { path }),
    /** The same for a library entry: its record goes too. */
    ignoreGame: (gameId: string) => call("library_ignore_game", { gameId }),
    unignorePath: (id: number) => call("library_unignore_path", { id }),
    patchNotes: (gameId: string, forceRefresh: boolean) => call("get_game_patch_notes", { gameId, forceRefresh }),
    /** Opens a cached item's page; Rust picks the URL. */
    openPatchNote: (gameId: string, itemId: string) => call("open_patch_note", { gameId, itemId }),
    /** Opens the video or link at `blockIndex` of an item. */
    openPatchLink: (gameId: string, itemId: string, blockIndex: number) =>
      call("open_patch_link", { gameId, itemId, blockIndex }),
    /** `null` leaves that one as it is. Rejects (and changes nothing) when the arguments do not parse. */
    updateExtras: (gameId: string, launchArgs: string | null, notes: string | null) =>
      call("library_update_game_extras", { gameId, launchArgs, notes }),
    /** PCGamingWiki's technical summary, cached for a week. */
    pcgwInfo: (gameId: string, forceRefresh: boolean) => call("library_get_pcgw_info", { gameId, forceRefresh }),
    openReference: (gameId: string, target: ReferenceTarget) => call("library_open_reference_link", { gameId, target }),
    /** Looks read-only in the known screenshot folders; newest first, at most 60. */
    screenshots: (gameId: string) => call("library_list_screenshots", { gameId }),
    /** Local path of the small copy of a listed screenshot (made if needed). */
    screenshotThumb: (gameId: string, screenshotId: string) => call("library_prepare_screenshot_thumb", { gameId, screenshotId }),
    /** Local path of the copy for the viewer. */
    screenshotPreview: (gameId: string, screenshotId: string) => call("library_prepare_screenshot_preview", { gameId, screenshotId }),
    /** Shows the original selected in Explorer. */
    revealScreenshot: (gameId: string, screenshotId: string) => call("library_open_screenshot_folder", { gameId, screenshotId }),
    /**
     * Moves the game's folder into `targetParentDir`; resolves when it is done
     * (progress on `events.onGameMove`). Rejects with a `move.*` code and the
     * original untouched when it is refused, cancelled or fails.
     */
    moveGame: (gameId: string, targetParentDir: string) => call("library_move_game", { gameId, targetParentDir }),
    cancelMove: (gameId: string) => call("library_cancel_game_move", { gameId }),
    /** How the game would be removed from the disk and what is in its folder; read-only. Not `measured`: without its numbers and names, which is quick. Rejects with an `uninstall.*` code. */
    uninstallPlan: (gameId: string, measured = true) => call("library_uninstall_plan", { gameId, measured }),
    /**
     * Removes it the way the plan said; `folder` and `method` only confirm what
     * was shown. Resolves when its own uninstaller closed or the folder is gone.
     */
    uninstall: (gameId: string, folder: string, method: UninstallMethod) =>
      call("library_uninstall", { gameId, folder, method }),
    /** Shows the game's folder selected in Explorer, in the folder around it. */
    revealFolder: (gameId: string) => call("library_reveal_folder", { gameId }),
  },

  artwork: {
    searchGames: (term: string) => call("search_artwork_games", { term }),
    list: (sgdbGameId: number, kind: ArtworkKind) => call("list_artwork", { sgdbGameId, kind }),
    apply: (gameId: string, kind: ArtworkKind, url: string, sgdbGameId: number | null) =>
      call("apply_artwork", { gameId, kind, url, sgdbGameId }),
    setLocal: (gameId: string, kind: ArtworkKind, path: string) =>
      call("set_local_artwork", { gameId, kind, path }),
    clear: (gameId: string, kind: ArtworkKind) => call("clear_artwork", { gameId, kind }),
    /** Fills empty slots only; progress on `events.onArtworkProgress`. */
    fetchMissing: () => call("fetch_missing_artwork", {}),
  },

  /** The key itself never reaches the frontend — only whether one is stored. */
  steamGridDb: {
    keyStatus: () => call("steamgriddb_key_status", {}),
    setKey: (key: string) => call("set_steamgriddb_key", { key }),
    deleteKey: () => call("delete_steamgriddb_key", {}),
    /** The site's key page in the browser; the address is fixed in Rust. */
    openKeyPage: () => call("open_steamgriddb_key_page", {}),
  },

  /** Google Drive cloud save. Tokens and the client secret never come back from Rust. */
  cloud: {
    /** The only cloud command the tray widget may call. */
    status: () => call("cloud_status", {}),
    /** Opens Google's consent page and resolves when the browser flow ends (≤ 5 min). Empty strings reuse the stored client. */
    connect: (clientId: string, clientSecret: string) => call("cloud_connect", { clientId, clientSecret }),
    /** `connect` then rejects with kind `cancelled`. */
    cancelConnect: () => call("cloud_cancel_connect", {}),
    /** The waiting consent's page again, for a tab that was closed. The address stays in Rust; a conflict when nothing waits. */
    reopenConsent: () => call("cloud_reopen_consent", {}),
    disconnect: (forgetClient: boolean) => call("cloud_disconnect", { forgetClient }),
    updateSettings: (settings: CloudSettings) => call("cloud_update_settings", { settings }),
    /** Downloads nothing when the server says the local one is current. */
    refreshManifest: () => call("cloud_refresh_manifest", {}),
    searchManifest: (query: string) => call("cloud_search_manifest", { query }),
    games: () => call("cloud_games", {}),
    gameDetail: (gameId: string) => call("cloud_game_detail", { gameId }),
    detectPaths: (gameId: string, manifestName: string | null) => call("cloud_detect_paths", { gameId, manifestName }),
    addPath: (gameId: string, path: string) => call("cloud_add_path", { gameId, path }),
    removePath: (gameId: string, template: string) => call("cloud_remove_path", { gameId, template }),
    setGameAuto: (gameId: string, enabled: boolean) => call("cloud_set_game_auto", { gameId, enabled }),
    backupGame: (gameId: string, force: boolean) => call("cloud_backup_game", { gameId, force }),
    backupAll: () => call("cloud_backup_all", {}),
    /** Stops the game's backup, running or waiting, which then rejects `cancelled`. `false`: there was none. */
    cancelBackup: (gameId: string) => call("cloud_save_cancel_backup", { gameId }),
    /** Stops "back up all" and every other backup. `false`: there was none. */
    cancelAllBackups: () => call("cloud_save_cancel_all_backups", {}),
    scanRemote: () => call("cloud_scan_remote", {}),
    unmatched: () => call("cloud_unmatched", {}),
    linkBackup: (gameId: string, orphanId: string) => call("cloud_link_backup", { gameId, orphanId }),
    /** Moves the Drive backups of a game not in the library to the Drive trash; saves on this PC stay. Resolves to the versions removed. */
    deleteBackup: (gameId: string) => call("cloud_delete_backup", { gameId }),
    /** Overwrites (never deletes) after a local safety backup of every overwritten file. */
    restore: (gameId: string, snapshotId: string) => call("cloud_restore", { gameId, snapshotId }),
    setGameIgnored: (gameId: string, ignored: boolean) => call("cloud_set_game_ignored", { gameId, ignored }),
    /** Looks for save folders of games that are not in the library. */
    scanDisk: () => call("cloud_scan_disk", {}),
    archives: () => call("cloud_archives", {}),
  },

  /** The game catalog: the user's own tool and Hydra-style JSON catalogs. Rust runs and fetches; links never reach the webview. */
  catalog: {
    sources: () => call("catalog_list_sources", {}),
    toolState: () => call("catalog_tool_state", {}),
    /** The page is open: the first reading begins if it is still to come. */
    toolOpen: () => call("catalog_tool_open", {}),
    dismissSwitchedOff: () => call("catalog_dismiss_switched_off", {}),
    /** The suggested list, read by Rust from its one fixed GitHub address; adding still goes through `addSource`. */
    suggested: () => call("catalog_suggested", {}),
    /** Rust downloads it (https, public hosts, ≤ 32 MiB) and checks it is a catalog before storing. */
    addSource: (url: string, enabled: boolean) => call("catalog_add_source", { url, enabled }),
    removeSource: (id: number) => call("catalog_remove_source", { id }),
    toggleSource: (id: number, enabled: boolean) => call("catalog_toggle_source", { id, enabled }),
    /** One source, or every enabled one when `sourceId` is null. */
    refresh: (sourceId: number | null = null) => call("catalog_refresh_sources", { sourceId }),
    /** Local FTS5 search; no network. */
    query: (query: CatalogQuery) => call("catalog_query", { query }),
    /** Clean titles of the cards on screen (≤ 24): known covers now, the rest via `onCatalogCoversUpdated`. */
    resolveCovers: (titles: string[]) => call("catalog_resolve_covers", { titles }),
    /** Sends the entry's magnet to the torrent confirmation dialog (Rust reads it). */
    download: (id: number) => call("catalog_download_item", { id }),
    /** Opens the entry's `index`-th https link in the browser (Rust reads it). */
    openLink: (id: number, index: number) => call("catalog_open_link", { id, index }),
  },
  /** The watch catalog: what the user's own program lists. Rust fetches and runs it; links never reach the webview. */
  watchCatalog: {
    state: () => call("watch_catalog_state", {}),
    /** The page is open: the first reading begins if it is still to come. */
    open: () => call("watch_catalog_open", {}),
    refresh: () => call("watch_catalog_refresh", {}),
    list: () => call("watch_catalog_list", {}),
    detail: (id: string) => call("watch_catalog_detail", { id }),
    /** The cards on screen without a cover (≤ 60); each comes via `onWatchCatalogCover`. */
    covers: (ids: string[]) => call("watch_catalog_covers", { ids }),
    /** Sends a magnet to the torrent confirmation dialog (Rust reads it). Without a season: the whole. */
    download: (id: string, season: number | null, episode: number | null) => call("watch_catalog_download", { id, season, episode }),
  },
  /** Embedded torrent client. Nothing downloads without a confirmed preview. */
  torrents: {
    /** Starts a preview; its steps arrive through `events.onTorrentConfirm`. */
    inspect: (source: TorrentInspectSource) => call("torrent_inspect", { source }),
    cancelInspect: (id: number) => call("torrent_cancel_inspect", { id }),
    /**
     * Adds a confirmed preview; `destination` null = the settings' folder, `selectedFiles` (preview positions)
     * null = every file, `plan` = "Bitince kur" (null = off).
     */
    add: (id: number, destination: string | null, selectedFiles: number[] | null = null, plan: InstallPlan | null = null) =>
      call("torrent_add", { id, destination, selectedFiles, plan }),
    /** Turns "Bitince kur" on, off (`null`) or changes it while a download runs (`id` = the running torrent). */
    setInstallPlan: (id: number, plan: InstallPlan | null) => call("torrent_set_install_plan", { id, plan }),
    /** "Vazgeç" on a finished download's chain (`id` = completed id); refused while a step is running. */
    cancelAutoInstall: (id: number) => call("torrent_cancel_auto_install", { id }),
    /** A chain stopped by a missed permission or a full drive is back in line with its choices; in any other state nothing changes. */
    retryAutoInstall: (id: number) => call("torrent_retry_auto_install", { id }),
    /** Free space where a download would go (`null` = the settings' folder); rejects a folder `add` would refuse. */
    destinationSpace: (destination: string | null, film: boolean) => call("torrent_destination_space", { destination, film }),
    pauseAll: () => call("torrent_pause_all", {}),
    /** Resumes the paused ones and tries the failed ones again. */
    resumeAll: () => call("torrent_resume_all", {}),
    list: () => call("torrent_list", {}),
    pause: (id: number) => call("torrent_pause", { id }),
    /** Also tries a failed download again: its files are checked, then it goes on from there. */
    resume: (id: number) => call("torrent_resume", { id }),
    remove: (id: number, deleteFiles: boolean) => call("torrent_remove", { id, deleteFiles }),
    openFolder: (id: number) => call("torrent_open_folder", { id }),
    /** "Paylaşımı durdur": a finished download leaves the engine, files kept. */
    release: (id: number) => call("torrent_release", { id }),
    completed: () => call("torrent_completed_list", {}),
    /** Bytes freed; files are deleted only with `deleteFiles` (only the torrent's own). */
    removeCompleted: (id: number, deleteFiles: boolean) => call("torrent_completed_remove", { id, deleteFiles }),
    /** "Sil" at the end of an install: only the downloaded files go; the download stays listed while its game is not in the library. */
    deleteSetup: (id: number) => call("torrent_delete_setup", { id }),
    openCompletedFolder: (id: number) => call("torrent_completed_open_folder", { id }),
    /** Checks an install folder in Rust and reads its drive's free space. */
    installTarget: (path: string) => call("torrent_install_target", { path }),
    /**
     * Moves a ready game into `target`, or leaves it where it is (`null`); either way its
     * folder is the game's from then on (progress on `events.onDownloadMove`) and the library
     * is asked about it (at most two minutes). Rejects with
     * a `move.*` code and the original untouched when it is refused, cancelled or fails.
     */
    placeReady: (id: number, target: string | null) => call("torrent_place_ready", { id, target }),
    cancelPlace: (id: number) => call("torrent_cancel_place", { id }),
    /** What moving the picked folder into the film folder would do; rejects when it may not be taken. */
    filmLook: (source: string) => call("torrent_film_look", { source }),
    /** Moves it (checked again; progress on `events.onFilmMove`). Rejects like `placeReady`. */
    filmTake: (source: string) => call("torrent_film_take", { source }),
    filmCancel: () => call("torrent_film_cancel", {}),
    /** Read-only MD5 check; progress through `events.onInstallVerify`. */
    verifySetup: (id: number) => call("torrent_verify_setup", { id }),
    /**
     * What the Vanta install engine would do (runs its probe as the user; nothing changes).
     * Rejects `notFound` (engine missing) / `integrity` (binary not the pinned one): use the wizard.
     */
    installProbe: (id: number, target: string) => call("torrent_install_probe", { id, target }),
    /** Installs — only from the user's confirmed dialog: the Vanta engine or the repack's wizard. */
    installStart: (id: number, target: string, options: InstallOptionsInput) =>
      call("torrent_install_start", { id, target, options }),
    /** Engine: asks the running install to stop; the result arrives as its last snapshot. */
    installCancel: (id: number) => call("torrent_install_cancel", { id }),
    /** Engine: the folder and size `installCleanPartial` would delete, for the question before it. */
    installPartialInfo: (id: number) => call("torrent_install_partial_info", { id }),
    /** Engine: removes an unfinished install's files (fresh folder only, separate confirmation); bytes freed. */
    installCleanPartial: (id: number) => call("torrent_install_clean_partial", { id }),
    /** Read-only MD5 check of the installed game; progress through `events.onInstallVerify`. */
    verifyInstalled: (id: number) => call("torrent_verify_installed", { id }),
    installStatus: () => call("torrent_install_status", {}),
    /** "Takibi bırak": stop following the running installer; nothing is ended. */
    installDismiss: (id: number) => call("torrent_install_dismiss", { id }),
    settings: () => call("torrent_settings", {}),
    setSettings: (settings: TorrentSettingsInput) => call("set_torrent_settings", { settings }),
  },
  /** Read-only disk analysis. Nothing is ever deleted; links are not followed. */
  storage: {
    /** `detailed` also measures games, downloads and app data (cached; `refresh` measures again). */
    drives: (detailed: boolean, refresh = false) => call("storage_drives", { detailed, refresh }),
    games: (refresh = false) => call("storage_games", { refresh }),
    /** Progress on `events.onStorageScanProgress`; a new scan stops the running one. */
    scanFolder: (path: string) => call("storage_scan_folder", { path }),
    cancelScan: () => call("storage_cancel_scan", {}),
    /** Shows an existing folder (never a file) in Explorer. */
    openFolder: (path: string) => call("storage_open_folder", { path }),
  },
  maintenance: {
    runtimes: () => call("maintenance_runtimes", {}),
    /** Rust opens the runtime's official Microsoft page; no URL crosses IPC. */
    openRuntimeDownload: (id: RuntimeId) => call("maintenance_open_runtime_download", { id }),
    /** Windows Settings → Installed apps. */
    openInstalledApps: () => call("maintenance_open_installed_apps", {}),
    scanCaches: () => call("maintenance_scan_caches", {}),
    /** Only after the user picked targets and confirmed. */
    cleanCaches: (ids: CacheId[]) => call("maintenance_clean_caches", { ids }),
    /** Space freed by every clean so far. */
    stats: () => call("maintenance_stats", {}),
    /** Game Mode, HAGS, the active power plan and startup programs (read-only). */
    readiness: () => call("maintenance_readiness", {}),
  },
  automation: {
    rules: () => call("automation_rules", {}),
    addRule: (rule: AutomationRuleInput) => call("automation_add_rule", { rule }),
    addTemplate: (template: AutomationTemplate, gameId: string | null = null) =>
      call("automation_add_template", { template, gameId }),
    setEnabled: (id: string, enabled: boolean) => call("automation_set_rule_enabled", { id, enabled }),
    remove: (id: string) => call("automation_remove_rule", { id }),
    logs: () => call("automation_logs", {}),
    status: () => call("automation_status", {}),
    /** "Test": previews what the rule would do on this PC; nothing is changed. */
    testRule: (id: string) => call("automation_test_rule", { id }),
    /** Cancels a running sleep countdown; `false` = none was running. */
    cancelSleep: () => call("automation_cancel_sleep", {}),
    /** Game mode (Step 16.16): on or off, what each part did, its settings. Main window and tray widget. */
    gameMode: () => call("automation_game_mode", {}),
    /** Main window and tray widget; everything is undone when it goes off, the last game closes or the app exits. */
    setGameMode: (on: boolean) => call("automation_set_game_mode", { on }),
    /** Main window only. While on, they take effect the next time it comes on. */
    saveGameMode: (settings: GameModeSettings) => call("automation_save_game_mode", { settings }),
  },
  network: {
    /** Connected adapters, their DNS and encryption, the profiles (read-only). */
    dnsState: () => call("network_get_dns_state", {}),
    /** One Windows UAC prompt; rejects `elevationCancelled` when declined (nothing changed). `custom` only for that profile. */
    applyDns: (interfaceIndex: number, profile: DnsProfileId, custom: CustomDnsInput | null) =>
      call("network_apply_dns", { interfaceIndex, profile, custom }),
    /** Back to automatic DNS; the same prompt. */
    resetDns: (interfaceIndex: number) => call("network_reset_dns", { interfaceIndex }),
    /** Asks every encrypted provider a real question and times it. */
    probeDns: () => call("network_probe_dns", {}),
    /** Also for the tray widget (read-only). */
    serviceStatus: () => call("network_service_status", {}),
    dpiState: () => call("network_get_dpi_state", {}),
    /** One UAC prompt; also repairs and updates. */
    installDpi: () => call("network_install_dpi", {}),
    /** One UAC prompt. */
    uninstallDpi: () => call("network_uninstall_dpi", {}),
    /** No prompt. Refused (`dpi.conflict`) while another tool of the kind runs, unless `despiteOthers`. */
    startDpi: (despiteOthers: boolean) => call("network_start_dpi", { despiteOthers }),
    stopDpi: () => call("network_stop_dpi", {}),
    updateDpi: (settings: DpiSettings) => call("network_update_dpi_config", { settings }),
    setDpiDomain: (domain: string, tier: DpiTier, edit: DpiDomainEdit) => call("network_set_dpi_domain", { domain, tier, edit }),
    manageLearned: (domain: string, action: DpiLearnedAction) => call("network_manage_auto_learned", { domain, action }),
    /** At most four seconds. */
    testDpiAccess: () => call("network_test_dpi_access", {}),
    /** About twenty seconds; needs the running service. */
    findBestDpiProfile: () => call("network_find_best_dpi_profile", {}),
  },
  /** Films and series. The page names a title or a file by its id; paths stay in Rust. */
  media: {
    /** Asked again whenever `events.onMediaChanged` says so. */
    list: () => call("media_list", {}),
    title: (id: string) => call("media_title", { id }),
    /** Looks at the downloads and the folders again; what changed comes as an event. */
    look: () => call("media_look", {}),
    /** What the user says stays: nothing found later writes over it. Each answers with the title it is now. */
    rename: (id: string, facts: TitleFacts) => call("media_rename", { id, facts }),
    merge: (id: string, into: string) => call("media_merge", { id, into }),
    /** The user has seen these files already, or not yet. */
    mark: (fileIds: string[], watched: boolean) => call("media_mark", { fileIds, watched }),
    placeFile: (fileId: string, place: FilePlace) => call("media_place_file", { fileId, place }),
    /** Shows a file in Explorer. */
    reveal: (fileId: string) => call("media_reveal", { fileId }),
    /** The folders that are read for films, the film folder first. */
    roots: () => call("media_roots", {}),
    /** Not read any more; its titles leave the list, its files stay. Answers with the folders left. */
    removeRoot: (id: number) => call("media_root_remove", { id }),
    /** What is in a picked folder; one at a time. How far it is comes with `events.onMediaScan`. */
    scan: (path: string, token: string) => call("media_scan", { path, token }),
    /** Ends the look, or forgets what it found. */
    cancelScan: (token: string) => call("media_scan_cancel", { token }),
    /** Takes the chosen titles in; the folder is read from now on, also without any. */
    addFound: (token: string, groups: number[], anime: boolean) => call("media_scan_add", { token, groups, anime }),
    /** A title leaves the list though its files stay, or comes back. */
    leaveOut: (id: string, out: boolean) => call("media_leave_out", { id, out }),
  },
  /** Main window only. Each answers with the state after it. */
  /** The film player. The page names a download and one of its videos; paths stay in Rust. */
  player: {
    /** What `events.onPlayerState` sends whenever it changes. */
    state: () => call("player_state", {}),
    /** Downloads it, once; the user was asked. Its steps come with the state. */
    install: () => call("player_install", {}),
    episodes: (download: DownloadRef) => call("player_episodes", { download }),
    /** Opens one where it was left, or the one that is next (`null`); `player.setupNeeded` = `install` has to run first. Comes back once the picture is there. */
    play: (download: DownloadRef, id: string | null) => call("player_play", { download, id }),
    /** "Tell me when it is ready" for a video that arrives (`events.onPlayerNote`), or no more. */
    call: (download: DownloadRef, id: string, on: boolean) => call("player_call", { download, id, on }),
    setSettings: (settings: Partial<PlayerSettings>) => call("set_player_settings", { settings }),
  },
  clawdstage: {
    state: () => call("clawdstage_state", {}),
    /** Downloads the pinned program; starts nothing. */
    install: () => call("clawdstage_install", {}),
    /** Ends it, takes its hooks out, deletes it. */
    uninstall: (deleteSettings: boolean) => call("clawdstage_uninstall", { deleteSettings }),
    /** `agree`: the user has just accepted the hooks in the consent window. */
    switch: (on: boolean, agree: boolean) => call("clawdstage_switch", { on, agree }),
    pause: (on: boolean) => call("clawdstage_pause", { on }),
    setPauseInGames: (on: boolean) => call("clawdstage_set_pause_in_games", { on }),
    change: (changes: ClawdstageCardChanges) => call("clawdstage_change", { changes }),
    hide: (entry: string, hidden: boolean) => call("clawdstage_hide", { entry, hidden }),
    /** `on`: only after the consent window, as `switch`. */
    setHooks: (on: boolean) => call("clawdstage_set_hooks", { on }),
    /** For hooks a killed ClawdStage has left. Also takes the consent back. */
    cleanHooks: () => call("clawdstage_clean_hooks", {}),
    /** Asks the network at most every ten minutes, and only while it is on. */
    lookForUpdate: () => call("clawdstage_look_for_update", {}),
    /** One that does not start is an error, and the old one runs again. */
    update: () => call("clawdstage_update", {}),
    /** The newer version the user has not heard of; each one once. */
    updateNotice: () => call("clawdstage_update_notice", {}),
  },
  hardware: {
    state: () => call("hardware_get_state", {}),
    /**
     * The latest measurement, once it is another one than `after` (about a second). Rust measures only while
     * somebody asks, and lets the call wait while the window is hidden.
     */
    nextTelemetry: (after: number | null) => call("hardware_next_telemetry", { after }),
    /** One UAC prompt; also repairs and updates. Does not start the service. */
    install: () => call("hardware_install", {}),
    /** One UAC prompt. The fans go back to the BIOS first; PawnIO stays. */
    uninstall: () => call("hardware_uninstall", {}),
    /** No prompt. */
    start: () => call("hardware_start", {}),
    /** No prompt. The fans go back to the BIOS. */
    stop: () => call("hardware_stop", {}),
    /** Also ends a pause and a rule's profile. */
    setProfile: (profile: string) => call("hardware_set_profile", { profile }),
    /** How fans behave in one profile; `null` = like the profile's other fans. Not for `bios`. All of the changes or none. */
    setFans: (profile: string, changes: FanChanges) => call("hardware_set_fans", { profile, changes }),
    setFanLabel: (fan: string, name: string | null, hidden: boolean) => call("hardware_set_fan_label", { fan, name, hidden }),
    /** Fans that are not named come last. */
    setFanOrder: (fans: string[]) => call("hardware_set_fan_order", { fans }),
    /** The running service follows at once. */
    setFanProtected: (fan: string, on: boolean) => call("hardware_set_fan_protected", { fan, on }),
    /** One UAC prompt. Neither starts nor stops the service now. */
    setStartOnBoot: (on: boolean) => call("hardware_set_start_on_boot", { on }),
    /** Every controllable fan at 100 % for at most 600 s; 0 ends it. */
    boost: (seconds: number) => call("hardware_boost", { seconds }),
    /** One fan at 80 % for five seconds. */
    identifyFan: (fan: string) => call("hardware_identify_fan", { fan }),
    /** An empty list ends a running calibration. */
    calibrate: (fans: string[]) => call("hardware_calibrate", { fans }),
  },
} as const;

/** Mirrors `core::main_sleep::MAY_SLEEP_EVENT`: hidden long enough (or a game started), may `main` close? */
const MAY_SLEEP_EVENT = "vanta://may-sleep";
/** Mirrors `core::shell::NAVIGATE_EVENT`; emitted to `main` when the tray widget opens a page. */
const NAVIGATE_EVENT = "vanta://navigate";
/** Mirrors `core::shell::QUIT_BLOCKED_EVENT`; emitted to `main`: what quitting would cut short. */
const QUIT_BLOCKED_EVENT = "vanta://quit-blocked";
/** Mirrors `update::STATUS_EVENT`. */
const UPDATE_STATUS_EVENT = "vanta://update-status";
/** Mirrors `update::ASK_EVENT`: the user clicked the Windows notification. */
const UPDATE_ASK_EVENT = "vanta://update-ask";
/** Mirrors `clawdstage::UPDATE_EVENT`: `clawdstage.updateNotice` has something to say. */
const CLAWDSTAGE_UPDATE_EVENT = "vanta://clawdstage-update";
/** Mirrors `core::shell::OPEN_PALETTE_EVENT`; emitted to `main` by `Alt+Shift+V`. */
const OPEN_PALETTE_EVENT = "vanta://open-command-palette";
/** Mirrors `library::service::GAME_STATUS_EVENT`; broadcast to every window. */
const GAME_STATUS_EVENT = "vanta://game-status";
/** Mirrors `library::service::LIBRARY_CHANGED_EVENT`; broadcast to every window. */
const LIBRARY_CHANGED_EVENT = "vanta://library-changed";
/**
 * Mirrors `library::service::LIBRARY_GAME_CHANGED_EVENT`; broadcast to every
 * window. One game changed (favourite, play state): its new row, in place of
 * `library-changed`, so the list is not asked for again.
 */
const LIBRARY_GAME_CHANGED_EVENT = "vanta://library-game-changed";
/** Mirrors `library::service::PRESENCE_EVENT`; broadcast to every window. */
const LIBRARY_PRESENCE_EVENT = "vanta://library-presence";
/** Mirrors `library::service::GAME_MOVE_EVENT`. */
const GAME_MOVE_EVENT = "vanta://game-move-progress";
/** Mirrors `torrent::service::PLACE_EVENT`; `gameId` is the finished download's id. */
const DOWNLOAD_MOVE_EVENT = "vanta://download-move-progress";
/** Mirrors `torrent::service::FILM_EVENT`; `gameId` is empty. */
const FILM_MOVE_EVENT = "vanta://film-move-progress";
/** Mirrors `cloud_save::service::CLOUD_SYNC_EVENT`; broadcast to every window. */
const CLOUD_SYNC_EVENT = "vanta://cloud-sync";
/** Mirrors `cloud_save::service::CLOUD_CHANGED_EVENT`; broadcast to every window. */
const CLOUD_CHANGED_EVENT = "vanta://cloud-changed";
/** Mirrors `cloud_save::service::CLOUD_LINKED_EVENT`; broadcast to every window. */
const CLOUD_LINKED_EVENT = "vanta://cloud-linked";

/** Mirrors `catalog::service::CATALOG_CHANGED_EVENT`; broadcast to every window. */
const CATALOG_CHANGED_EVENT = "vanta://catalog-changed";

/** Mirrors `catalog::service::CATALOG_REFRESH_EVENT`. */
const CATALOG_REFRESH_EVENT = "vanta://catalog-refresh-progress";

function isCatalogRefreshProgress(p: unknown): p is CatalogRefreshProgress {
  return isRecord(p) && typeof p.index === "number" && typeof p.total === "number" && typeof p.name === "string";
}

/** Mirrors `catalog::service::CATALOG_TOOL_EVENT`; `null` = it has ended. */
const CATALOG_TOOL_EVENT = "vanta://catalog-tool";

function isCatalogToolStep(p: unknown): p is CatalogToolStep {
  return isRecord(p) && (p.phase === "downloading" || p.phase === "reading" || p.phase === "storing") && typeof p.posts === "number" && (p.total === null || typeof p.total === "number") && (p.games === null || typeof p.games === "number");
}

/** Mirror the events of `watch_catalog::service`. */
const WATCH_CHANGED_EVENT = "vanta://watch-catalog-changed";
const WATCH_TOOL_EVENT = "vanta://watch-catalog-tool";
const WATCH_COVER_EVENT = "vanta://watch-catalog-cover";
const isWatchStep = (p: unknown): p is WatchStep => isRecord(p) && (p.phase === "downloading" || p.phase === "reading" || p.phase === "storing") && typeof p.read === "number" && (p.total === null || typeof p.total === "number");
const isWatchCover = (p: unknown): p is Pick<WatchEntry, "id" | "coverPath"> => isRecord(p) && typeof p.id === "string" && (p.coverPath === null || typeof p.coverPath === "string");

/** Mirrors `media::player::STATE_EVENT`. */
const MEDIA_CHANGED_EVENT = "vanta://media-changed";
/** Mirrors `media::library::SCAN_EVENT`. */
const MEDIA_SCAN_EVENT = "vanta://media-scan";
const isScanSeen = (p: unknown): p is ScanSeen => isRecord(p) && typeof p.files === "number" && typeof p.videos === "number";
const PLAYER_STATE_EVENT = "vanta://player-state";

/** Its settings and what it is at; the rest is Rust's own type, sent whole. */
function isPlayerState(p: unknown): p is PlayerState {
  return isRecord(p) && typeof p.available === "boolean" && typeof p.ready === "boolean" && (p.step === null || isRecord(p.step)) && (p.playing === null || isRecord(p.playing)) && isRecord(p.settings) && Array.isArray(p.settings.audio) && Array.isArray(p.settings.subtitles);
}

/** Mirrors `player::NOTE_EVENT`. */
const PLAYER_NOTE_EVENT = "vanta://player-note";

function isPlayerNote(p: unknown): p is PlayerNote {
  return isRecord(p) && typeof p.infoHash === "string" && typeof p.id === "string" && typeof p.title === "string" && (p.kind === "ready" || (p.kind === "failed" && isRecord(p.problem) && typeof p.problem.message === "string"));
}

/** Mirrors `catalog::covers::COVERS_UPDATED_EVENT`. */
const CATALOG_COVERS_UPDATED_EVENT = "vanta://catalog-covers-updated";

function isCatalogCover(p: unknown): p is CatalogCover {
  return isRecord(p) && typeof p.key === "string" && (p.imagePath === null || typeof p.imagePath === "string");
}

/** Mirrors `torrent::service::CONFIRM_EVENT`. */
const TORRENT_CONFIRM_EVENT = "vanta://torrent-confirm";
/** Mirrors `torrent::service::PROGRESS_EVENT`. */
const TORRENT_PROGRESS_EVENT = "vanta://torrent-progress";
/** Mirrors `torrent::service::COMPLETED_EVENT`. */
const TORRENT_COMPLETED_EVENT = "vanta://torrent-completed";
/** Mirrors `torrent::service::VERIFY_EVENT`. */
const INSTALL_VERIFY_EVENT = "vanta://install-verify";
/** Mirrors `torrent::service::INSTALL_EVENT`. */
const INSTALL_PROGRESS_EVENT = "vanta://install-progress";

/** Mirrors `storage::service::SCAN_PROGRESS_EVENT`. */
const STORAGE_SCAN_PROGRESS_EVENT = "vanta://storage-scan-progress";
/** Mirrors `automation::service::CHANGED_EVENT`. */
const AUTOMATION_CHANGED_EVENT = "vanta://automation-changed";
/** Mirrors `automation::service::NOTICE_EVENT`. */
const AUTOMATION_NOTICE_EVENT = "vanta://automation-notice";
/** Mirrors `automation::service::SLEEP_EVENT`. */
const SLEEP_COUNTDOWN_EVENT = "vanta://sleep-countdown";
/** Mirrors `automation::service::GAME_MODE_EVENT`. */
const GAME_MODE_EVENT = "vanta://game-mode";

/** Mirrors `library::service::ARTWORK_PROGRESS_EVENT`. */
const ARTWORK_PROGRESS_EVENT = "vanta://artwork-progress";
/** Mirrors `core::splash::SPLASH_OVER_EVENT`; to the splash and to `main`. */
const SPLASH_OVER_EVENT = "vanta://splash-over";
/** Mirrors `core::appearance::APPEARANCE_CHANGED_EVENT`. */
const APPEARANCE_CHANGED_EVENT = "vanta://appearance-changed";

function isArtworkProgress(p: unknown): p is ArtworkProgress {
  return (
    typeof p === "object" &&
    p !== null &&
    "done" in p &&
    typeof p.done === "number" &&
    "total" in p &&
    typeof p.total === "number" &&
    "title" in p &&
    typeof p.title === "string" &&
    "finished" in p &&
    typeof p.finished === "boolean"
  );
}

/**
 * A guard for one of Rust's closed sets of words. The `Record` makes the
 * compiler ask for every member: an event with a word missing here is dropped.
 */
function oneOf<T extends string>(words: Record<T, true>): (p: unknown) => p is T {
  return (p): p is T => typeof p === "string" && Object.hasOwn(words, p);
}

function isSyncProgress(p: unknown): p is SyncProgress {
  return (
    typeof p === "object" &&
    p !== null &&
    "gameId" in p &&
    typeof p.gameId === "string" &&
    "title" in p &&
    typeof p.title === "string" &&
    "phase" in p &&
    isSyncPhase(p.phase) &&
    "progress" in p &&
    (p.progress === null || typeof p.progress === "number") &&
    "message" in p &&
    (p.message === null || typeof p.message === "string")
  );
}

/** An event `core::away_log` kept while there was no `main`: the live events' payloads. */
export type MissedEvent =
  | { kind: "cloudSync"; payload: SyncProgress }
  | { kind: "cloudLinked"; payload: LinkedBackup[] }
  | { kind: "automationNotice"; payload: AutomationNotice }
  | { kind: "libraryPresence"; payload: LibraryPresence }
  | { kind: "torrentCompleted"; payload: CompletedUpdate }
  | { kind: "installProgress"; payload: InstallProgress }
  | { kind: "playerNote"; payload: PlayerNote };

function readMissed(entry: unknown): MissedEvent | null {
  if (!isRecord(entry)) return null;
  const p = entry.payload;
  switch (entry.event) {
    case CLOUD_SYNC_EVENT:
      return isSyncProgress(p) ? { kind: "cloudSync", payload: p } : null;
    case CLOUD_LINKED_EVENT:
      return Array.isArray(p) && p.every(isLinkedBackup) ? { kind: "cloudLinked", payload: p } : null;
    case AUTOMATION_NOTICE_EVENT:
      return isRecord(p) && typeof p.title === "string" && typeof p.message === "string"
        ? { kind: "automationNotice", payload: { title: p.title, message: p.message } }
        : null;
    case LIBRARY_PRESENCE_EVENT:
      return isLibraryPresence(p) ? { kind: "libraryPresence", payload: p } : null;
    case TORRENT_COMPLETED_EVENT:
      return isCompletedUpdate(p) ? { kind: "torrentCompleted", payload: p } : null;
    case INSTALL_PROGRESS_EVENT:
      return isInstallProgress(p) ? { kind: "installProgress", payload: p } : null;
    case PLAYER_NOTE_EVENT:
      return isPlayerNote(p) ? { kind: "playerNote", payload: p } : null;
    default:
      return null;
  }
}

function isRecord(p: unknown): p is Record<string, unknown> {
  return typeof p === "object" && p !== null;
}

const isGameModePart = oneOf<GameModePart>({ downloads: true, power: true, fans: true, dpi: true });
const isGameModeOutcome = oneOf<GameModeOutcome>({ applied: true, shared: true, overruled: true, skipped: true, failed: true, untouched: true });
const isGameModeFan = oneOf<GameModeFan>({ silent: true, balanced: true, gaming: true, max: true });
const isGameModeDpi = oneOf<GameModeDpi>({ leave: true, stop: true, light: true });

function isGameModeView(p: unknown): p is GameModeView {
  if (!isRecord(p) || !isRecord(p.settings) || !Array.isArray(p.parts)) return false;
  const s = p.settings;
  return (
    typeof p.on === "boolean" &&
    (p.source === null || p.source === "manual" || p.source === "auto") &&
    (p.since === null || typeof p.since === "number") &&
    typeof p.highPerformanceAvailable === "boolean" &&
    typeof s.autoOnLaunch === "boolean" &&
    typeof s.pauseDownloads === "boolean" &&
    typeof s.highPerformance === "boolean" &&
    (s.fanProfile === null || isGameModeFan(s.fanProfile)) &&
    isGameModeDpi(s.dpi) &&
    p.parts.every((x) => isRecord(x) && isGameModePart(x.part) && isGameModeOutcome(x.outcome))
  );
}

function isLinkedBackup(p: unknown): p is LinkedBackup {
  return isRecord(p) && typeof p.gameId === "string" && typeof p.title === "string";
}

const isPlayState = oneOf<PlayState>({ playing: true, finished: true, dropped: true });
const isStore = oneOf<Store>({ steam: true, epic: true, gog: true, ubisoft: true, xbox: true });
const isOrigin = oneOf<Origin>({ fitgirl: true, dodi: true, elamigos: true, kaos: true });
const isSource = (v: unknown): v is Source => v === "other" || isStore(v) || isOrigin(v);

function isGameCopies(p: unknown): p is GameCopies {
  const texts = (list: unknown) => Array.isArray(list) && list.every((v) => typeof v === "string");
  const part = (v: unknown) => isRecord(v) && isSource(v.source) && typeof v.removed === "boolean" && typeof v.secs === "number";
  return (
    isRecord(p) &&
    typeof p.group === "string" &&
    typeof p.twin === "boolean" &&
    Array.isArray(p.parts) &&
    p.parts.every(part) &&
    texts(p.joined) &&
    Array.isArray(p.offered) &&
    p.offered.every((o) => part(o) && isRecord(o) && typeof o.node === "string" && typeof o.title === "string") &&
    texts(p.apart)
  );
}

function isGame(p: unknown): p is Game {
  const text = (v: unknown) => typeof v === "string";
  const textOrNull = (v: unknown) => v === null || typeof v === "string";
  const num = (v: unknown) => typeof v === "number";
  const numOrNull = (v: unknown) => v === null || typeof v === "number";
  const bool = (v: unknown) => typeof v === "boolean";
  return (
    isRecord(p) &&
    text(p.id) &&
    text(p.title) &&
    text(p.exePath) &&
    text(p.installDir) &&
    text(p.launchArgs) &&
    textOrNull(p.coverPath) &&
    textOrNull(p.heroPath) &&
    textOrNull(p.logoPath) &&
    textOrNull(p.accentColor) &&
    numOrNull(p.steamgriddbId) &&
    bool(p.artLooked) &&
    num(p.totalPlaytimeSecs) &&
    numOrNull(p.lastPlayedAt) &&
    bool(p.isFavorite) &&
    (p.playState === null || isPlayState(p.playState)) &&
    numOrNull(p.playStateAt) &&
    num(p.addedAt) &&
    num(p.updatedAt) &&
    numOrNull(p.steamAppId) &&
    bool(p.launchViaSteam) &&
    (p.store === null || isStore(p.store)) &&
    textOrNull(p.storeId) &&
    bool(p.launchViaStore) &&
    (p.origin === null || isOrigin(p.origin)) &&
    (p.copies === null || isGameCopies(p.copies)) &&
    bool(p.runAsAdmin) &&
    text(p.notes)
  );
}

const isMovePhase = oneOf<GameMovePhase>({ scanning: true, copying: true, verifying: true, finalizing: true });

function isLibraryPresence(p: unknown): p is LibraryPresence {
  const names = (list: unknown) => Array.isArray(list) && list.every((g) => isRecord(g) && typeof g.id === "string" && typeof g.title === "string");
  return isRecord(p) && names(p.gone) && names(p.back);
}

function isGameMoveProgress(p: unknown): p is GameMoveProgress {
  return (
    isRecord(p) &&
    typeof p.gameId === "string" &&
    isMovePhase(p.phase) &&
    typeof p.copiedBytes === "number" &&
    typeof p.totalBytes === "number" &&
    typeof p.copiedFiles === "number" &&
    typeof p.totalFiles === "number" &&
    (p.bytesPerSec === null || typeof p.bytesPerSec === "number")
  );
}

const isFilmContent = oneOf<FilmContent>({ video: true, disc: true });

function isPreview(p: unknown): p is TorrentPreview {
  return (
    isRecord(p) &&
    (p.content === null || isFilmContent(p.content)) &&
    typeof p.name === "string" &&
    typeof p.totalBytes === "number" &&
    typeof p.fileCount === "number" &&
    typeof p.destination === "string" &&
    Array.isArray(p.files) &&
    p.files.every((f: unknown) => isRecord(f) && typeof f.path === "string" && typeof f.bytes === "number")
  );
}

function isInspectUpdate(p: unknown): p is TorrentInspectUpdate {
  if (!isRecord(p) || typeof p.id !== "number" || typeof p.title !== "string") return false;
  switch (p.state) {
    case "resolving":
      return true;
    case "ready":
      return isPreview(p.preview);
    case "failed":
      return typeof p.message === "string" && (p.code === undefined || typeof p.code === "string");
    default:
      return false;
  }
}

const isBusyKind = oneOf<BusyKind>({
  game: true,
  install: true,
  setupWizard: true,
  gameMove: true,
  gameRemoval: true,
  saveRestore: true,
  saveBackup: true,
  uninstaller: true,
  download: true,
  watching: true,
  watchingDownload: true,
});

function isBusyItem(p: unknown): p is BusyItem {
  return isRecord(p) && isBusyKind(p.kind) && typeof p.title === "string";
}

const isUpdateFailedStep = oneOf<UpdateFailedStep>({ download: true, signature: true, install: true });

function isUpdatePhase(p: unknown): p is UpdatePhase {
  if (!isRecord(p)) return false;
  if (p.state === "idle") return true;
  if (typeof p.version !== "string") return false;
  switch (p.state) {
    case "available":
    case "installing":
      return true;
    case "downloading":
      return typeof p.done === "number" && (p.total === null || typeof p.total === "number");
    case "ready":
      return Array.isArray(p.waiting) && p.waiting.every(isBusyItem);
    case "failed":
      return isUpdateFailedStep(p.step);
    default:
      return false;
  }
}

function isUpdateStatus(p: unknown): p is UpdateStatus {
  return (
    isRecord(p) &&
    typeof p.current === "string" &&
    typeof p.autoCheck === "boolean" &&
    typeof p.checking === "boolean" &&
    (p.checkedAt === null || typeof p.checkedAt === "number") &&
    typeof p.checkFailed === "boolean" &&
    isUpdatePhase(p.phase)
  );
}

const isDownloadFailure = oneOf<DownloadFailure>({ diskFull: true, driveMissing: true, notLoaded: true, other: true });

const isWaiting = oneOf<Waiting>({ nobody: true, incomplete: true, noData: true, film: true });

const isTorrentStatus = oneOf<TorrentStatus>({
  checking: true,
  downloading: true,
  seeding: true,
  paused: true,
  completed: true,
  error: true,
});

function isTorrentRow(p: unknown): p is TorrentRow {
  return (
    isRecord(p) &&
    typeof p.id === "number" &&
    typeof p.name === "string" &&
    typeof p.folder === "string" &&
    isTorrentStatus(p.status) &&
    typeof p.progressBytes === "number" &&
    typeof p.totalBytes === "number" &&
    typeof p.progressKnown === "boolean" &&
    typeof p.downloadSpeed === "number" &&
    typeof p.uploadSpeed === "number" &&
    typeof p.uploadedBytes === "number" &&
    (p.etaSecs === null || typeof p.etaSecs === "number") &&
    (p.waiting === null || isWaiting(p.waiting)) &&
    (p.error === null || isDownloadFailure(p.error)) &&
    Array.isArray(p.pieces) &&
    p.pieces.every((b: unknown) => typeof b === "number") &&
    typeof p.pieceCount === "number" &&
    (p.content === null || isFilmContent(p.content)) &&
    (p.installPlan === null ||
      (isRecord(p.installPlan) &&
        typeof p.installPlan.target === "string" &&
        typeof p.installPlan.wipeSetup === "boolean" &&
        typeof p.installPlan.shortcut === "boolean" &&
        typeof p.installPlan.sleepAfter === "boolean"))
  );
}

function isSpeedSample(p: unknown): p is SpeedSample {
  return isRecord(p) && typeof p.down === "number" && typeof p.up === "number";
}

function isTorrentProgress(p: unknown): p is TorrentProgress {
  return (
    isRecord(p) &&
    Array.isArray(p.rows) &&
    p.rows.every(isTorrentRow) &&
    Array.isArray(p.history) &&
    p.history.every(isSpeedSample) &&
    typeof p.sessionBytes === "number"
  );
}

function isSetupInfo(p: unknown): p is SetupInfo {
  return (
    isRecord(p) &&
    typeof p.relativePath === "string" &&
    typeof p.hasMd5 === "boolean" &&
    typeof p.inno === "boolean" &&
    typeof p.bytes === "number"
  );
}

const isPayloadKind = oneOf<PayloadKind>({ repack: true, installer: true, ready: true, archive: true, video: true, disc: true, unknown: true });

const AUTO_INSTALL_STAGES: readonly AutoInstallStage[] = [
  "queued",
  "waitingGame",
  "permission",
  "installing",
  "verifying",
  "library",
  "cleaning",
  "done",
  "needsWizard",
  "stopped",
];
const AUTO_INSTALL_STOPS: readonly AutoInstallStop[] = [
  "permissionDenied",
  "installFailed",
  "verifyFailed",
  "noTarget",
  "notEmpty",
  "noSpace",
  "ownSetup",
  "missingFiles",
  "unsupported",
];
const PLAN_DROPS: Record<PlanDrop, true> = { archive: true, ready: true, video: true, unknown: true };
const isPlanDrop = oneOf<PlanDrop>(PLAN_DROPS);
const isAfterDownload = oneOf<JustFinished["after"]>({ user: true, install: true, ownSetup: true, ...PLAN_DROPS });

function isAutoInstallView(p: unknown): p is AutoInstallView {
  return (
    isRecord(p) &&
    AUTO_INSTALL_STAGES.some((stage) => stage === p.stage) &&
    (p.stop === null || AUTO_INSTALL_STOPS.some((stop) => stop === p.stop)) &&
    (p.neededBytes === null || typeof p.neededBytes === "number") &&
    typeof p.target === "string" &&
    typeof p.setupBytes === "number" &&
    typeof p.wipeSetup === "boolean" &&
    typeof p.sleepAfter === "boolean" &&
    (p.waitingFor === null || typeof p.waitingFor === "string") &&
    (p.problems === null || typeof p.problems === "number") &&
    (p.library === null || p.library === "added" || p.library === "already" || p.library === "pick") &&
    (p.gameId === null || typeof p.gameId === "string") &&
    typeof p.wiped === "boolean" &&
    typeof p.unchecked === "boolean"
  );
}

function isCompletedDownload(p: unknown): p is CompletedDownload {
  return (
    isRecord(p) &&
    typeof p.id === "number" &&
    typeof p.name === "string" &&
    typeof p.totalBytes === "number" &&
    typeof p.folder === "string" &&
    typeof p.fileCount === "number" &&
    typeof p.completedAt === "number" &&
    typeof p.present === "boolean" &&
    isPayloadKind(p.kind) &&
    typeof p.packed === "boolean" &&
    Array.isArray(p.setups) &&
    p.setups.every(isSetupInfo) &&
    typeof p.suggestedName === "string" &&
    typeof p.inPlace === "boolean" &&
    typeof p.holdsGame === "boolean" &&
    (p.installed === null || (isRecord(p.installed) && typeof p.installed.at === "number" && typeof p.installed.folder === "string")) &&
    (p.autoInstall === null || isAutoInstallView(p.autoInstall)) &&
    typeof p.setupWiped === "boolean"
  );
}

const isJustFinished = (p: unknown): p is JustFinished =>
  isRecord(p) && typeof p.id === "number" && typeof p.name === "string" && isAfterDownload(p.after);

const isPlanDropped = (p: unknown): p is CompletedUpdate["plansDropped"][number] =>
  isRecord(p) && typeof p.name === "string" && isPlanDrop(p.why);

function isCompletedUpdate(p: unknown): p is CompletedUpdate {
  return (
    isRecord(p) &&
    Array.isArray(p.items) &&
    p.items.every(isCompletedDownload) &&
    Array.isArray(p.justFinished) &&
    p.justFinished.every(isJustFinished) &&
    Array.isArray(p.plansDropped) &&
    p.plansDropped.every(isPlanDropped)
  );
}

function isVerifyUpdate(p: unknown): p is VerifyUpdate {
  return (
    isRecord(p) &&
    typeof p.completedId === "number" &&
    typeof p.filesDone === "number" &&
    typeof p.filesTotal === "number" &&
    typeof p.bytesDone === "number" &&
    typeof p.bytesTotal === "number" &&
    typeof p.current === "string"
  );
}

const noopUnlisten: UnlistenFn = () => {};

function isGameStatus(p: unknown): p is GameStatus {
  return (
    typeof p === "object" &&
    p !== null &&
    "gameId" in p &&
    typeof p.gameId === "string" &&
    "running" in p &&
    typeof p.running === "boolean" &&
    "awaiting" in p &&
    typeof p.awaiting === "boolean"
  );
}

export const events = {
  onArtworkProgress: (handler: (progress: ArtworkProgress) => void): Promise<UnlistenFn> =>
    isTauri()
      ? listen<unknown>(ARTWORK_PROGRESS_EVENT, (e) => {
          if (isArtworkProgress(e.payload)) handler(e.payload);
        })
      : Promise.resolve(noopUnlisten),
  /** The payload is unchecked: narrow it with `parseAppearance`. */
  onAppearanceChanged: (handler: (payload: unknown) => void): Promise<UnlistenFn> =>
    isTauri() ? listen<unknown>(APPEARANCE_CHANGED_EVENT, (e) => handler(e.payload)) : Promise.resolve(noopUnlisten),
  /** The opening animation makes way: it fades out, `main` fades in. */
  onSplashOver: (handler: () => void): Promise<UnlistenFn> => (isTauri() ? listen(SPLASH_OVER_EVENT, () => handler()) : Promise.resolve(noopUnlisten)),
  onOpenCommandPalette: (handler: () => void): Promise<UnlistenFn> =>
    isTauri() ? getCurrentWindow().listen(OPEN_PALETTE_EVENT, () => handler()) : Promise.resolve(noopUnlisten),
  onNavigate: (handler: (page: LinkedPage) => void): Promise<UnlistenFn> =>
    isTauri()
      ? getCurrentWindow().listen<unknown>(NAVIGATE_EVENT, (e) => {
          const page = LINKED_PAGES.find((p) => p === e.payload);
          if (page) handler(page);
        })
      : Promise.resolve(noopUnlisten),
  /** Rust asks whether `main` may go to deep sleep; answer with `ipc.mainSleepAnswer`. */
  onMaySleep: (handler: () => void): Promise<UnlistenFn> =>
    isTauri() ? getCurrentWindow().listen(MAY_SLEEP_EVENT, () => handler()) : Promise.resolve(noopUnlisten),
  /** Ask about the update now: the user clicked its Windows notification. */
  onUpdateAsk: (handler: () => void): Promise<UnlistenFn> =>
    isTauri() ? getCurrentWindow().listen(UPDATE_ASK_EVENT, () => handler()) : Promise.resolve(noopUnlisten),
  /** There is a newer ClawdStage; ask `ipc.clawdstage.updateNotice`. */
  onClawdstageUpdate: (handler: () => void): Promise<UnlistenFn> =>
    isTauri() ? getCurrentWindow().listen(CLAWDSTAGE_UPDATE_EVENT, () => handler()) : Promise.resolve(noopUnlisten),
  onUpdateStatus: (handler: (status: UpdateStatus) => void): Promise<UnlistenFn> =>
    isTauri()
      ? getCurrentWindow().listen<unknown>(UPDATE_STATUS_EVENT, (e) => {
          if (isUpdateStatus(e.payload)) handler(e.payload);
        })
      : Promise.resolve(noopUnlisten),
  /** Quitting needs the user's yes: it would cut these short. */
  onQuitBlocked: (handler: (items: BusyItem[]) => void): Promise<UnlistenFn> =>
    isTauri()
      ? getCurrentWindow().listen<unknown>(QUIT_BLOCKED_EVENT, (e) => {
          const items: unknown = e.payload;
          if (Array.isArray(items) && items.every(isBusyItem)) handler(items);
        })
      : Promise.resolve(noopUnlisten),
  onGameStatus: (handler: (status: GameStatus) => void): Promise<UnlistenFn> =>
    isTauri()
      ? listen<unknown>(GAME_STATUS_EVENT, (e) => {
          if (isGameStatus(e.payload)) handler(e.payload);
        })
      : Promise.resolve(noopUnlisten),
  onLibraryChanged: (handler: () => void): Promise<UnlistenFn> =>
    isTauri() ? listen(LIBRARY_CHANGED_EVENT, () => handler()) : Promise.resolve(noopUnlisten),
  /** One game's new row (favourite, play state); the rest of the list is unchanged. */
  onLibraryGameChanged: (handler: (game: Game) => void): Promise<UnlistenFn> =>
    isTauri()
      ? listen<unknown>(LIBRARY_GAME_CHANGED_EVENT, (e) => {
          if (isGame(e.payload)) handler(e.payload);
        })
      : Promise.resolve(noopUnlisten),
  onLibraryPresence: (handler: (change: LibraryPresence) => void): Promise<UnlistenFn> =>
    isTauri()
      ? listen<unknown>(LIBRARY_PRESENCE_EVENT, (e) => {
          if (isLibraryPresence(e.payload)) handler(e.payload);
        })
      : Promise.resolve(noopUnlisten),
  onGameMove: (handler: (progress: GameMoveProgress) => void): Promise<UnlistenFn> =>
    isTauri()
      ? listen<unknown>(GAME_MOVE_EVENT, (e) => {
          if (isGameMoveProgress(e.payload)) handler(e.payload);
        })
      : Promise.resolve(noopUnlisten),
  onDownloadMove: (handler: (progress: GameMoveProgress) => void): Promise<UnlistenFn> =>
    isTauri()
      ? listen<unknown>(DOWNLOAD_MOVE_EVENT, (e) => {
          if (isGameMoveProgress(e.payload)) handler(e.payload);
        })
      : Promise.resolve(noopUnlisten),
  onFilmMove: (handler: (progress: GameMoveProgress) => void): Promise<UnlistenFn> =>
    isTauri()
      ? listen<unknown>(FILM_MOVE_EVENT, (e) => {
          if (isGameMoveProgress(e.payload)) handler(e.payload);
        })
      : Promise.resolve(noopUnlisten),
  onCloudSync: (handler: (progress: SyncProgress) => void): Promise<UnlistenFn> =>
    isTauri()
      ? listen<unknown>(CLOUD_SYNC_EVENT, (e) => {
          if (isSyncProgress(e.payload)) handler(e.payload);
        })
      : Promise.resolve(noopUnlisten),
  onCloudChanged: (handler: () => void): Promise<UnlistenFn> =>
    isTauri() ? listen(CLOUD_CHANGED_EVENT, () => handler()) : Promise.resolve(noopUnlisten),
  /** Earlier backups linked themselves to these games (after a Drive scan, at start-up, or a game was added). */
  onCloudLinked: (handler: (linked: LinkedBackup[]) => void): Promise<UnlistenFn> =>
    isTauri()
      ? listen<unknown>(CLOUD_LINKED_EVENT, (e) => {
          if (Array.isArray(e.payload) && e.payload.every(isLinkedBackup)) handler(e.payload);
        })
      : Promise.resolve(noopUnlisten),
  onCatalogChanged: (handler: () => void): Promise<UnlistenFn> =>
    isTauri() ? listen(CATALOG_CHANGED_EVENT, () => handler()) : Promise.resolve(noopUnlisten),
  onCatalogRefresh: (handler: (progress: CatalogRefreshProgress) => void): Promise<UnlistenFn> =>
    isTauri()
      ? listen<unknown>(CATALOG_REFRESH_EVENT, (e) => {
          if (isCatalogRefreshProgress(e.payload)) handler(e.payload);
        })
      : Promise.resolve(noopUnlisten),
  onCatalogTool: (handler: (step: CatalogToolStep | null) => void): Promise<UnlistenFn> =>
    isTauri()
      ? listen<unknown>(CATALOG_TOOL_EVENT, (e) => {
          if (e.payload === null || isCatalogToolStep(e.payload)) handler(e.payload);
        })
      : Promise.resolve(noopUnlisten),
  onWatchCatalogChanged: (handler: () => void): Promise<UnlistenFn> => (isTauri() ? listen<unknown>(WATCH_CHANGED_EVENT, () => handler()) : Promise.resolve(noopUnlisten)),
  /** `null` = it has ended. */
  onWatchCatalogTool: (handler: (step: WatchStep | null) => void): Promise<UnlistenFn> =>
    isTauri() ? listen<unknown>(WATCH_TOOL_EVENT, (e) => (e.payload === null || isWatchStep(e.payload)) && handler(e.payload)) : Promise.resolve(noopUnlisten),
  onWatchCatalogCover: (handler: (cover: Pick<WatchEntry, "id" | "coverPath">) => void): Promise<UnlistenFn> =>
    isTauri() ? listen<unknown>(WATCH_COVER_EVENT, (e) => isWatchCover(e.payload) && handler(e.payload)) : Promise.resolve(noopUnlisten),
  /** Films or series came, went or changed: ask again. */
  /** How far the look through a folder is (`ipc.media.scan`). */
  onMediaScan: (handler: (seen: ScanSeen) => void): Promise<UnlistenFn> => (isTauri() ? listen<unknown>(MEDIA_SCAN_EVENT, (e) => isScanSeen(e.payload) && handler(e.payload)) : Promise.resolve(noopUnlisten)),
  onMediaChanged: (handler: () => void): Promise<UnlistenFn> => (isTauri() ? listen<unknown>(MEDIA_CHANGED_EVENT, () => handler()) : Promise.resolve(noopUnlisten)),
  onPlayerState: (handler: (state: PlayerState) => void): Promise<UnlistenFn> =>
    isTauri()
      ? listen<unknown>(PLAYER_STATE_EVENT, (e) => {
          if (isPlayerState(e.payload)) handler(e.payload);
        })
      : Promise.resolve(noopUnlisten),
  onPlayerNote: (handler: (note: PlayerNote) => void): Promise<UnlistenFn> =>
    isTauri()
      ? listen<unknown>(PLAYER_NOTE_EVENT, (e) => {
          if (isPlayerNote(e.payload)) handler(e.payload);
        })
      : Promise.resolve(noopUnlisten),
  onCatalogCoversUpdated: (handler: (cover: CatalogCover) => void): Promise<UnlistenFn> =>
    isTauri()
      ? listen<unknown>(CATALOG_COVERS_UPDATED_EVENT, (e) => {
          if (isCatalogCover(e.payload)) handler(e.payload);
        })
      : Promise.resolve(noopUnlisten),
  onTorrentConfirm: (handler: (update: TorrentInspectUpdate) => void): Promise<UnlistenFn> =>
    isTauri()
      ? listen<unknown>(TORRENT_CONFIRM_EVENT, (e) => {
          if (isInspectUpdate(e.payload)) handler(e.payload);
        })
      : Promise.resolve(noopUnlisten),
  onStorageScanProgress: (handler: (progress: StorageScanProgress) => void): Promise<UnlistenFn> =>
    isTauri()
      ? listen<unknown>(STORAGE_SCAN_PROGRESS_EVENT, (e) => {
          const p = e.payload;
          if (isRecord(p) && typeof p.done === "number" && typeof p.total === "number" && typeof p.current === "string") {
            handler({ done: p.done, total: p.total, current: p.current });
          }
        })
      : Promise.resolve(noopUnlisten),
  /** Game mode came on, went off or its settings changed (every window). */
  onGameMode: (handler: (view: GameModeView) => void): Promise<UnlistenFn> =>
    isTauri()
      ? listen<unknown>(GAME_MODE_EVENT, (e) => {
          if (isGameModeView(e.payload)) handler(e.payload);
        })
      : Promise.resolve(noopUnlisten),
  onAutomationChanged: (handler: () => void): Promise<UnlistenFn> =>
    isTauri() ? listen(AUTOMATION_CHANGED_EVENT, () => handler()) : Promise.resolve(noopUnlisten),
  onAutomationNotice: (handler: (notice: AutomationNotice) => void): Promise<UnlistenFn> =>
    isTauri()
      ? listen<unknown>(AUTOMATION_NOTICE_EVENT, (e) => {
          const p = e.payload;
          if (isRecord(p) && typeof p.title === "string" && typeof p.message === "string") handler({ title: p.title, message: p.message });
        })
      : Promise.resolve(noopUnlisten),
  onSleepCountdown: (handler: (notice: SleepNotice) => void): Promise<UnlistenFn> =>
    isTauri()
      ? listen<unknown>(SLEEP_COUNTDOWN_EVENT, (e) => {
          const p = e.payload;
          if (
            isRecord(p) &&
            typeof p.active === "boolean" &&
            typeof p.deadlineAt === "number" &&
            typeof p.totalSecs === "number" &&
            typeof p.ruleName === "string"
          ) {
            const origin = p.origin === "installs" ? "installs" : "rule";
            handler({ active: p.active, deadlineAt: p.deadlineAt, totalSecs: p.totalSecs, ruleName: p.ruleName, origin });
          }
        })
      : Promise.resolve(noopUnlisten),
  /**
   * Files dropped on the window (full local paths). `hover` is true while a
   * drag is over the window. The paths are re-checked in Rust before use.
   */
  onFileDrop: (handler: (event: { kind: "hover" } | { kind: "leave" } | { kind: "drop"; paths: string[] }) => void): Promise<UnlistenFn> =>
    isTauri()
      ? getCurrentWebview().onDragDropEvent((e) => {
          const p = e.payload;
          if (p.type === "over" || p.type === "enter") handler({ kind: "hover" });
          else if (p.type === "leave") handler({ kind: "leave" });
          else if (p.type === "drop") handler({ kind: "drop", paths: p.paths });
        })
      : Promise.resolve(noopUnlisten),
  onTorrentProgress: (handler: (progress: TorrentProgress) => void): Promise<UnlistenFn> =>
    isTauri()
      ? listen<unknown>(TORRENT_PROGRESS_EVENT, (e) => {
          if (isTorrentProgress(e.payload)) handler(e.payload);
        })
      : Promise.resolve(noopUnlisten),
  /** Finished downloads changed (one left the engine, was removed…). */
  onTorrentCompleted: (handler: (update: CompletedUpdate) => void): Promise<UnlistenFn> =>
    isTauri()
      ? listen<unknown>(TORRENT_COMPLETED_EVENT, (e) => {
          if (isCompletedUpdate(e.payload)) handler(e.payload);
        })
      : Promise.resolve(noopUnlisten),
  onInstallVerify: (handler: (update: VerifyUpdate) => void): Promise<UnlistenFn> =>
    isTauri()
      ? listen<unknown>(INSTALL_VERIFY_EVENT, (e) => {
          if (isVerifyUpdate(e.payload)) handler(e.payload);
        })
      : Promise.resolve(noopUnlisten),
  onInstallProgress: (handler: (progress: InstallProgress) => void): Promise<UnlistenFn> =>
    isTauri()
      ? listen<unknown>(INSTALL_PROGRESS_EVENT, (e) => {
          if (isInstallProgress(e.payload)) handler(e.payload);
        })
      : Promise.resolve(noopUnlisten),
} as const;

/** Native pickers (main window only — `dialog:allow-open`). `null` = cancelled. */
export const dialogs = {
  pickFolder: async (title: string): Promise<string | null> => {
    if (!isTauri()) return null;
    const picked = await open({ directory: true, multiple: false, title });
    return typeof picked === "string" ? picked : null;
  },
  pickExe: async (title: string): Promise<string | null> => {
    if (!isTauri()) return null;
    const picked = await open({ multiple: false, title, filters: [{ name: "Uygulama", extensions: ["exe"] }] });
    return typeof picked === "string" ? picked : null;
  },
  /** Any single file (a save file); the path is re-validated in Rust. */
  pickFile: async (title: string): Promise<string | null> => {
    if (!isTauri()) return null;
    const picked = await open({ multiple: false, directory: false, title });
    return typeof picked === "string" ? picked : null;
  },
  /** A `.torrent` file; Rust reads and checks it. */
  pickTorrent: async (title: string): Promise<string | null> => {
    if (!isTauri()) return null;
    const picked = await open({ multiple: false, title, filters: [{ name: "Torrent", extensions: ["torrent"] }] });
    return typeof picked === "string" ? picked : null;
  },
  /** `filterName` labels the image filter in the dialog (localized by the caller). */
  pickImage: async (title: string, filterName: string): Promise<string | null> => {
    if (!isTauri()) return null;
    const picked = await open({
      multiple: false,
      title,
      filters: [{ name: filterName, extensions: ["png", "jpg", "jpeg", "webp"] }],
    });
    return typeof picked === "string" ? picked : null;
  },
} as const;

/**
 * Webview URL for a cached artwork file. Only paths under `$APPDATA/covers`
 * resolve (asset-protocol scope); anything else fails to load.
 */
export function assetUrl(path: string | null): string | null {
  if (!path || !isTauri()) return null;
  return convertFileSrc(path);
}

/** Controls for the current (frameless) window. Resolve as no-ops outside Tauri. */
export const appWindow = {
  minimize: () => (isTauri() ? getCurrentWindow().minimize() : Promise.resolve()),
  toggleMaximize: () => (isTauri() ? getCurrentWindow().toggleMaximize() : Promise.resolve()),
  isMaximized: () => (isTauri() ? getCurrentWindow().isMaximized() : Promise.resolve(false)),
  onResized: (handler: () => void): Promise<UnlistenFn> =>
    isTauri() ? getCurrentWindow().onResized(() => handler()) : Promise.resolve(noopUnlisten),
} as const;

/**
 * Which window this webview renders. Outside Tauri, `?window=tray-widget`
 * previews the widget in a browser.
 */
export function currentWindowLabel(): WindowLabel {
  const label = isTauri()
    ? getCurrentWindow().label
    : new URLSearchParams(window.location.search).get("window");
  return label === "tray-widget" ? "tray-widget" : "main";
}
