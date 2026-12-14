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
 * `kind` mirrors `AppError::kind()` in `src-tauri/src/core/error.rs`.
 * Outside Tauri (plain `vite` in a browser) commands reject with kind
 * `"unknown"`, subscriptions are no-ops and window controls resolve.
 */
import { convertFileSrc, invoke, isTauri } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { open } from "@tauri-apps/plugin-dialog";

export type { UnlistenFn };

// ── Shared types (mirror Rust) ────────────────────────────────────────────

/** `core::app_info::AppInfo` */
export interface AppInfo {
  name: string;
  version: string;
  dataDir: string;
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
  totalPlaytimeSecs: number;
  lastPlayedAt: number | null;
  isFavorite: boolean;
  addedAt: number;
  updatedAt: number;
  /** From the Steam library's manifest; `null` for other games. */
  steamAppId: number | null;
  launchViaSteam: boolean;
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

/** `model::ArtworkKind` */
export type ArtworkKind = "cover" | "hero" | "logo";

/** `model::GameStatus` — payload of `vanta://game-status`. */
export interface GameStatus {
  gameId: string;
  running: boolean;
  startedAt: number | null;
}

/** `scanner::ExeOption` */
export interface ExeOption {
  path: string;
  relative: string;
  sizeBytes: number;
  score: number;
}

/** `scanner::ScanCandidate` — `exeOptions` is best-first and never empty. */
export interface ScanCandidate {
  title: string;
  installDir: string;
  exeOptions: ExeOption[];
  /** One of the exe options is already in the library. */
  alreadyAdded: boolean;
}

/** `scanner::ScanReport` — the counters explain an empty result. */
export interface ScanReport {
  candidates: ScanCandidate[];
  foldersChecked: number;
  exesIgnored: number;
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
  failed: number;
}

// ── Appearance (mirror `core::appearance`) ─────────────────────────────────

export type ThemeMode = "system" | "dark" | "light";
export type DarkPalette = "obsidian" | "tokyo-night" | "catppuccin-mocha" | "nord";
export type LightPalette = "slate-light" | "catppuccin-latte";
export type UiFont = "geist" | "inter" | "system";
export type UiScale = "compact" | "default" | "comfortable";

export interface Appearance {
  mode: ThemeMode;
  darkPalette: DarkPalette;
  lightPalette: LightPalette;
  /** `#rrggbb`; `null` = the palette's own accent. */
  accent: string | null;
  font: UiFont;
  scale: UiScale;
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
  lastError: string | null;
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

/** `model::CloudStatus` — OAuth values never reach the frontend, only `clientConfigured`. */
export interface CloudStatus {
  connected: boolean;
  connecting: boolean;
  clientConfigured: boolean;
  accountEmail: string | null;
  lastSyncAt: number | null;
  activeJobs: string[];
  settings: CloudSettings;
  manifest: ManifestStatus;
}

/** `model::BackupResult` — `uploaded: false` = unchanged, nothing sent. */
export interface BackupResult {
  uploaded: boolean;
  snapshot: Snapshot | null;
  pruned: number;
}

/** `model::BackupAllReport` */
export interface BackupAllReport {
  uploaded: number;
  unchanged: number;
  failed: number;
  skipped: number;
}

/** `model::UnmatchedBackup` — backups on Drive whose game is not in this library. */
export interface UnmatchedBackup {
  gameId: string;
  title: string;
  snapshotCount: number;
  latestSnapshotId: string;
  latestAt: number;
  latestSizeBytes: number;
  suggestedGameId: string | null;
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
  | "downloading"
  | "restoring"
  | "restored";

/** `model::SyncProgress` — payload of `vanta://cloud-sync`. */
export interface SyncProgress {
  gameId: string;
  title: string;
  phase: SyncPhase;
  progress: number | null;
  message: string | null;
}

/** `core::error::AppError::kind()` — extend in lockstep with Rust. */
/** `modules::feeds::model` — a subscribed RSS / Atom / JSON Feed source. */
export interface Feed {
  id: number;
  url: string;
  title: string;
  lastError: string | null;
  lastFetchedAt: number | null;
  itemCount: number;
  unreadCount: number;
  /** `https://site/?s={query}&feed=rss2` — searches the source's own site. */
  searchUrlTemplate: string | null;
}

/** One `Label: value` detail of an item (Tür, Boyut, Sürüm, Dil…). */
export interface FeedMeta {
  key: string;
  value: string;
}

/** What an item can send to the torrent client; the address itself stays in Rust. */
export type FeedDownload = "magnet" | "torrentFile";

/** One news entry; the page link stays in Rust (open it with `ipc.feeds.openItem`). */
export interface FeedItem {
  id: number;
  feedId: number;
  feedTitle: string;
  title: string;
  summary: string;
  hasLink: boolean;
  meta: FeedMeta[];
  download: FeedDownload | null;
  /** Size the source announced for the download, in bytes. */
  downloadBytes: number | null;
  /** Local copy served by the asset protocol; never a remote address. */
  imagePath: string | null;
  publishedAt: number | null;
  read: boolean;
  /** Library games and keywords this item mentions. */
  matches: string[];
}

export type FeedScope = "all" | "library" | "keywords";

export interface FeedItemFilter {
  scope: FeedScope;
  unreadOnly: boolean;
  feedId: number | null;
  /** Words the item must all contain (title, summary, details, source name). */
  query: string;
  downloadableOnly: boolean;
  /** Also list items the hidden-title rules cover. */
  showHidden: boolean;
  offset: number;
  limit: number;
}

export interface FeedItemPage {
  items: FeedItem[];
  total: number;
  /** Items (otherwise matching) the hidden-title rules cover. */
  hidden: number;
}

export interface FeedSettings {
  /** Minutes between refreshes: 0 (only on request), 15, 30, 60 or 360. */
  intervalMins: number;
  keywords: string[];
  /** Titles that mention any of these are hidden. */
  blocked: string[];
}

export interface FeedRefreshReport {
  feeds: number;
  newItems: number;
  failed: number;
}

// ── Torrent (Step 3.6) ────────────────────────────────────────────────────

/** `model::InspectSource` — what to preview: a pasted magnet or a picked `.torrent`. */
export type TorrentInspectSource = { kind: "magnet"; value: string } | { kind: "file"; path: string };

export interface TorrentPreviewFile {
  /** Path inside the torrent, parts joined with `/`. */
  path: string;
  bytes: number;
}

/** `model::Preview` — what a torrent holds, before anything is downloaded. */
export interface TorrentPreview {
  name: string;
  totalBytes: number;
  fileCount: number;
  /** The first 500 files. */
  files: TorrentPreviewFile[];
  /** Where it goes unless another folder is picked. */
  destination: string;
}

/** `model::InspectUpdate` — payload of `vanta://torrent-confirm`. Id `0` only reports a failure. */
export type TorrentInspectUpdate = { id: number; title: string } & (
  | { state: "resolving" }
  | { state: "ready"; preview: TorrentPreview }
  | { state: "failed"; message: string }
);

export type TorrentStatus = "checking" | "downloading" | "seeding" | "paused" | "completed" | "error";

/** `model::TorrentRow` — payload (as a list) of `vanta://torrent-progress`. */
export interface TorrentRow {
  id: number;
  name: string;
  status: TorrentStatus;
  progressBytes: number;
  totalBytes: number;
  /** Bytes per second. */
  downloadSpeed: number;
  uploadSpeed: number;
  uploadedBytes: number;
  etaSecs: number | null;
  error: string | null;
}

export interface TorrentSettings {
  /** The folder new downloads go into (resolved, also when default). */
  downloadDir: string;
  /** No folder chosen: `Downloads\Vanta Deck`. */
  isDefault: boolean;
  seedOnComplete: boolean;
}

export interface TorrentSettingsInput {
  /** `null` = back to the default folder. */
  downloadDir: string | null;
  seedOnComplete: boolean;
}

// ── Torznab indexer (Step 3.7) ───────────────────────────────────────────

/** `model::IndexerSettings` — the user's own Prowlarr / Jackett Torznab address. */
export interface IndexerSettings {
  /** Normalized to end in `/api`; `null` = not configured. */
  baseUrl: string | null;
  /** Categories searched when none is picked. */
  categories: number[];
}

export interface IndexerCategory {
  id: number;
  name: string;
}

/** `model::IndexerCaps` — what `indexer_test` learned from the indexer. */
export interface IndexerCaps {
  server: string | null;
  categories: IndexerCategory[];
}

/** `model::IndexerResult` — one search result. Its links stay in Rust: only the id comes here. */
export interface IndexerResult {
  id: number;
  title: string;
  size: number | null;
  seeders: number | null;
  peers: number | null;
  /** Unix seconds. */
  publishedAt: number | null;
  category: number | null;
  indexer: string | null;
  kind: "magnet" | "torrentFile";
  /** Matches one of the news page's hidden titles. */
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
  | "elevationRequired"
  | "remote"
  | "authRequired"
  | "integrity";

/** Window labels from `tauri.conf.json`. */
export type WindowLabel = "main" | "tray-widget";

// ── Command table ─────────────────────────────────────────────────────────

type NoArgs = Record<string, never>;

interface Commands {
  app_info: { args: NoArgs; result: AppInfo };
  core_status: { args: NoArgs; result: CoreStatus };
  open_data_dir: { args: NoArgs; result: void };
  get_appearance: { args: NoArgs; result: Appearance };
  set_appearance: { args: { appearance: Appearance }; result: Appearance };
  show_main_window: { args: NoArgs; result: void };
  hide_main_window: { args: NoArgs; result: void };
  toggle_tray_widget: { args: NoArgs; result: void };
  quit_app: { args: NoArgs; result: void };
  // library
  list_games: { args: NoArgs; result: Game[] };
  scan_folder: { args: { path: string }; result: ScanReport };
  import_games: { args: { games: NewGame[] }; result: ImportReport };
  add_game_manual: { args: { title: string; exePath: string }; result: Game };
  update_game: { args: { id: string; patch: GamePatch }; result: Game };
  set_favorite: { args: { id: string; favorite: boolean }; result: Game };
  remove_game: { args: { id: string }; result: void };
  launch_game: { args: { id: string }; result: GameStatus };
  running_games: { args: NoArgs; result: GameStatus[] };
  open_game_folder: { args: { id: string }; result: void };
  list_scan_roots: { args: NoArgs; result: ScanRoot[] };
  remove_scan_root: { args: { id: number }; result: void };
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
  fetch_missing_artwork: { args: NoArgs; result: ArtworkBatchReport };
  get_game_patch_notes: { args: { gameId: string; forceRefresh: boolean }; result: PatchNotes };
  open_patch_note: { args: { gameId: string; itemId: string }; result: null };
  open_patch_link: { args: { gameId: string; itemId: string; blockIndex: number }; result: null };
  // cloud save
  cloud_status: { args: NoArgs; result: CloudStatus };
  cloud_connect: { args: { clientId: string; clientSecret: string }; result: CloudStatus };
  cloud_cancel_connect: { args: NoArgs; result: void };
  cloud_disconnect: { args: { forgetClient: boolean }; result: CloudStatus };
  cloud_update_settings: { args: { settings: CloudSettings }; result: CloudStatus };
  cloud_refresh_manifest: { args: NoArgs; result: CloudStatus };
  cloud_search_manifest: { args: { query: string }; result: string[] };
  cloud_games: { args: NoArgs; result: CloudGame[] };
  cloud_game_detail: { args: { gameId: string }; result: CloudGameDetail };
  cloud_detect_paths: { args: { gameId: string; manifestName: string | null }; result: CloudGame };
  cloud_add_path: { args: { gameId: string; path: string }; result: CloudGame };
  cloud_remove_path: { args: { gameId: string; template: string }; result: CloudGame };
  cloud_set_game_auto: { args: { gameId: string; enabled: boolean }; result: CloudGame };
  cloud_backup_game: { args: { gameId: string; force: boolean }; result: BackupResult };
  cloud_backup_all: { args: NoArgs; result: BackupAllReport };
  cloud_scan_remote: { args: NoArgs; result: RemoteScanReport };
  cloud_unmatched: { args: NoArgs; result: UnmatchedBackup[] };
  cloud_restore: { args: { gameId: string; snapshotId: string }; result: RestoreReport };
  cloud_set_game_ignored: { args: { gameId: string; ignored: boolean }; result: CloudGame };
  cloud_scan_disk: { args: NoArgs; result: CloudGame[] };
  cloud_archives: { args: NoArgs; result: CloudGame[] };
  list_feeds: { args: NoArgs; result: Feed[] };
  add_feed: { args: { url: string; searchUrlTemplate: string | null }; result: Feed };
  set_feed_search_template: { args: { id: number; template: string }; result: Feed };
  search_remote_feeds: { args: { query: string; feedId: number | null }; result: FeedItem[] };
  remove_feed: { args: { id: number }; result: null };
  list_feed_items: { args: { filter: FeedItemFilter }; result: FeedItemPage };
  refresh_feeds: { args: NoArgs; result: FeedRefreshReport };
  mark_feed_items_read: { args: { ids: number[] }; result: null };
  mark_all_feed_items_read: { args: { feedId: number | null }; result: null };
  get_feed_settings: { args: NoArgs; result: FeedSettings };
  set_feed_settings: { args: { settings: FeedSettings }; result: FeedSettings };
  open_feed_item: { args: { id: number }; result: null };
  download_feed_item: { args: { id: number }; result: null };
  torrent_inspect: { args: { source: TorrentInspectSource }; result: number };
  torrent_cancel_inspect: { args: { id: number }; result: null };
  torrent_add: { args: { id: number; destination: string | null }; result: null };
  torrent_list: { args: NoArgs; result: TorrentRow[] };
  torrent_pause: { args: { id: number }; result: null };
  torrent_resume: { args: { id: number }; result: null };
  torrent_remove: { args: { id: number; deleteFiles: boolean }; result: null };
  torrent_open_folder: { args: { id: number }; result: null };
  torrent_settings: { args: NoArgs; result: TorrentSettings };
  set_torrent_settings: { args: { settings: TorrentSettingsInput }; result: TorrentSettings };
  indexer_settings: { args: NoArgs; result: IndexerSettings };
  set_indexer_settings: { args: { settings: IndexerSettings }; result: IndexerSettings };
  indexer_key_status: { args: NoArgs; result: boolean };
  set_indexer_key: { args: { key: string }; result: null };
  delete_indexer_key: { args: NoArgs; result: null };
  indexer_test: { args: NoArgs; result: IndexerCaps };
  indexer_search: { args: { query: string; category: number | null }; result: IndexerResult[] };
  download_indexer_result: { args: { id: number }; result: null };
}

export class IpcCallError extends Error {
  readonly command: string;
  /** `"unknown"` when the failure didn't come from `AppError` (e.g. not running in Tauri). */
  readonly kind: IpcErrorKind | "unknown";

  constructor(command: string, kind: IpcErrorKind | "unknown", message: string) {
    super(message);
    this.name = "IpcCallError";
    this.command = command;
    this.kind = kind;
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

/** A user-facing message for any rejection from `ipc.*`. */
export function errorMessage(e: unknown): string {
  if (e instanceof IpcCallError) return e.message;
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
    if (isAppError(e)) throw new IpcCallError(command, e.kind, e.message);
    throw new IpcCallError(command, "unknown", String(e));
  }
}

// ── Public surface ────────────────────────────────────────────────────────

export const ipc = {
  appInfo: () => call("app_info", {}),
  coreStatus: () => call("core_status", {}),
  showMainWindow: () => call("show_main_window", {}),
  /** Hides `main` to the tray; the app keeps running. */
  hideMainWindow: () => call("hide_main_window", {}),
  /** Hides the widget if open, otherwise opens it bottom-right on the primary monitor. */
  toggleTrayWidget: () => call("toggle_tray_widget", {}),
  quitApp: () => call("quit_app", {}),
  openDataDir: () => call("open_data_dir", {}),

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
    /** Forgets the record and cached artwork; never deletes game files. */
    remove: (id: string) => call("remove_game", { id }),
    launch: (id: string) => call("launch_game", { id }),
    running: () => call("running_games", {}),
    openFolder: (id: string) => call("open_game_folder", { id }),
    scanRoots: () => call("list_scan_roots", {}),
    removeScanRoot: (id: number) => call("remove_scan_root", { id }),
    patchNotes: (gameId: string, forceRefresh: boolean) => call("get_game_patch_notes", { gameId, forceRefresh }),
    /** Opens a cached item's page; Rust picks the URL. */
    openPatchNote: (gameId: string, itemId: string) => call("open_patch_note", { gameId, itemId }),
    /** Opens the video or link at `blockIndex` of an item. */
    openPatchLink: (gameId: string, itemId: string, blockIndex: number) =>
      call("open_patch_link", { gameId, itemId, blockIndex }),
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
  },

  /** Google Drive cloud save. Tokens and the client secret never come back from Rust. */
  cloud: {
    /** The only cloud command the tray widget may call. */
    status: () => call("cloud_status", {}),
    /** Opens Google's consent page and resolves when the browser flow ends (≤ 5 min). Empty strings reuse the stored client. */
    connect: (clientId: string, clientSecret: string) => call("cloud_connect", { clientId, clientSecret }),
    cancelConnect: () => call("cloud_cancel_connect", {}),
    disconnect: (forgetClient: boolean) => call("cloud_disconnect", { forgetClient }),
    updateSettings: (settings: CloudSettings) => call("cloud_update_settings", { settings }),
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
    scanRemote: () => call("cloud_scan_remote", {}),
    unmatched: () => call("cloud_unmatched", {}),
    /** Overwrites (never deletes) after a local safety backup of every overwritten file. */
    restore: (gameId: string, snapshotId: string) => call("cloud_restore", { gameId, snapshotId }),
    setGameIgnored: (gameId: string, ignored: boolean) => call("cloud_set_game_ignored", { gameId, ignored }),
    /** Looks for save folders of games that are not in the library. */
    scanDisk: () => call("cloud_scan_disk", {}),
    archives: () => call("cloud_archives", {}),
  },

  /** News sources. Addresses are fetched by Rust (https, public hosts only). */
  feeds: {
    list: () => call("list_feeds", {}),
    add: (url: string, searchUrlTemplate: string | null = null) => call("add_feed", { url, searchUrlTemplate }),
    /** Blank clears. Must be https, contain {query} and stay on the source's own host. */
    setSearchTemplate: (id: number, template: string) => call("set_feed_search_template", { id, template }),
    /** Searches the source's own site (never stored). Cards carry negative ids; addresses stay in Rust. */
    searchRemote: (query: string, feedId: number | null) => call("search_remote_feeds", { query, feedId }),
    remove: (id: number) => call("remove_feed", { id }),
    items: (filter: FeedItemFilter) => call("list_feed_items", { filter }),
    refresh: () => call("refresh_feeds", {}),
    markRead: (ids: number[]) => call("mark_feed_items_read", { ids }),
    markAllRead: (feedId: number | null) => call("mark_all_feed_items_read", { feedId }),
    settings: () => call("get_feed_settings", {}),
    setSettings: (settings: FeedSettings) => call("set_feed_settings", { settings }),
    /** Opens the item's page in the browser (Rust picks the address) and marks it read. */
    openItem: (id: number) => call("open_feed_item", { id }),
    /** Sends the item's magnet / .torrent to the torrent confirmation dialog (Rust reads the address). */
    download: (id: number) => call("download_feed_item", { id }),
  },
  /** Embedded torrent client. Nothing downloads without a confirmed preview. */
  torrents: {
    /** Starts a preview; its steps arrive through `events.onTorrentConfirm`. */
    inspect: (source: TorrentInspectSource) => call("torrent_inspect", { source }),
    cancelInspect: (id: number) => call("torrent_cancel_inspect", { id }),
    /** Adds a confirmed preview; `destination` null = the settings' folder. */
    add: (id: number, destination: string | null) => call("torrent_add", { id, destination }),
    list: () => call("torrent_list", {}),
    pause: (id: number) => call("torrent_pause", { id }),
    resume: (id: number) => call("torrent_resume", { id }),
    remove: (id: number, deleteFiles: boolean) => call("torrent_remove", { id, deleteFiles }),
    openFolder: (id: number) => call("torrent_open_folder", { id }),
    settings: () => call("torrent_settings", {}),
    setSettings: (settings: TorrentSettingsInput) => call("set_torrent_settings", { settings }),
  },
  /** The user's own Torznab indexer. The API key goes in once and never comes back. */
  indexer: {
    settings: () => call("indexer_settings", {}),
    setSettings: (settings: IndexerSettings) => call("set_indexer_settings", { settings }),
    keyStatus: () => call("indexer_key_status", {}),
    setKey: (key: string) => call("set_indexer_key", { key }),
    deleteKey: () => call("delete_indexer_key", {}),
    /** Asks the saved address for its name and categories. */
    test: () => call("indexer_test", {}),
    /** `category` null = the saved categories. Results are kept in Rust for 30 min. */
    search: (query: string, category: number | null) => call("indexer_search", { query, category }),
    /** Sends a result to the torrent confirmation dialog (Rust fetches its link). */
    download: (id: number) => call("download_indexer_result", { id }),
  },
} as const;

/** Mirrors `core::shell::OPEN_PALETTE_EVENT`; emitted to `main` by `Alt+Shift+V`. */
const OPEN_PALETTE_EVENT = "vanta://open-command-palette";
/** Mirrors `library::service::GAME_STATUS_EVENT`; broadcast to every window. */
const GAME_STATUS_EVENT = "vanta://game-status";
/** Mirrors `library::service::LIBRARY_CHANGED_EVENT`; broadcast to every window. */
const LIBRARY_CHANGED_EVENT = "vanta://library-changed";
/** Mirrors `cloud_save::service::CLOUD_SYNC_EVENT`; broadcast to every window. */
const CLOUD_SYNC_EVENT = "vanta://cloud-sync";
/** Mirrors `cloud_save::service::CLOUD_CHANGED_EVENT`; broadcast to every window. */
const CLOUD_CHANGED_EVENT = "vanta://cloud-changed";

/** Mirrors `feeds::service::FEEDS_CHANGED_EVENT`; broadcast to every window. */
const FEEDS_CHANGED_EVENT = "vanta://feeds-changed";

/** Mirrors `torrent::service::CONFIRM_EVENT`. */
const TORRENT_CONFIRM_EVENT = "vanta://torrent-confirm";
/** Mirrors `torrent::service::PROGRESS_EVENT`. */
const TORRENT_PROGRESS_EVENT = "vanta://torrent-progress";

/** Mirrors `library::service::ARTWORK_PROGRESS_EVENT`. */
const ARTWORK_PROGRESS_EVENT = "vanta://artwork-progress";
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

const SYNC_PHASES: readonly string[] = [
  "queued",
  "scanning",
  "packing",
  "uploading",
  "unchanged",
  "done",
  "failed",
  "downloading",
  "restoring",
  "restored",
];

function isSyncProgress(p: unknown): p is SyncProgress {
  return (
    typeof p === "object" &&
    p !== null &&
    "gameId" in p &&
    typeof p.gameId === "string" &&
    "title" in p &&
    typeof p.title === "string" &&
    "phase" in p &&
    typeof p.phase === "string" &&
    SYNC_PHASES.includes(p.phase) &&
    "progress" in p &&
    (p.progress === null || typeof p.progress === "number") &&
    "message" in p &&
    (p.message === null || typeof p.message === "string")
  );
}

function isRecord(p: unknown): p is Record<string, unknown> {
  return typeof p === "object" && p !== null;
}

function isPreview(p: unknown): p is TorrentPreview {
  return (
    isRecord(p) &&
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
      return typeof p.message === "string";
    default:
      return false;
  }
}

const TORRENT_STATUSES: readonly string[] = ["checking", "downloading", "seeding", "paused", "completed", "error"];

function isTorrentRow(p: unknown): p is TorrentRow {
  return (
    isRecord(p) &&
    typeof p.id === "number" &&
    typeof p.name === "string" &&
    typeof p.status === "string" &&
    TORRENT_STATUSES.includes(p.status) &&
    typeof p.progressBytes === "number" &&
    typeof p.totalBytes === "number" &&
    typeof p.downloadSpeed === "number" &&
    typeof p.uploadSpeed === "number" &&
    typeof p.uploadedBytes === "number" &&
    (p.etaSecs === null || typeof p.etaSecs === "number") &&
    (p.error === null || typeof p.error === "string")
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
    typeof p.running === "boolean"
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
  onOpenCommandPalette: (handler: () => void): Promise<UnlistenFn> =>
    isTauri() ? getCurrentWindow().listen(OPEN_PALETTE_EVENT, () => handler()) : Promise.resolve(noopUnlisten),
  onGameStatus: (handler: (status: GameStatus) => void): Promise<UnlistenFn> =>
    isTauri()
      ? listen<unknown>(GAME_STATUS_EVENT, (e) => {
          if (isGameStatus(e.payload)) handler(e.payload);
        })
      : Promise.resolve(noopUnlisten),
  onLibraryChanged: (handler: () => void): Promise<UnlistenFn> =>
    isTauri() ? listen(LIBRARY_CHANGED_EVENT, () => handler()) : Promise.resolve(noopUnlisten),
  onCloudSync: (handler: (progress: SyncProgress) => void): Promise<UnlistenFn> =>
    isTauri()
      ? listen<unknown>(CLOUD_SYNC_EVENT, (e) => {
          if (isSyncProgress(e.payload)) handler(e.payload);
        })
      : Promise.resolve(noopUnlisten),
  onCloudChanged: (handler: () => void): Promise<UnlistenFn> =>
    isTauri() ? listen(CLOUD_CHANGED_EVENT, () => handler()) : Promise.resolve(noopUnlisten),
  onFeedsChanged: (handler: () => void): Promise<UnlistenFn> =>
    isTauri() ? listen(FEEDS_CHANGED_EVENT, () => handler()) : Promise.resolve(noopUnlisten),
  onTorrentConfirm: (handler: (update: TorrentInspectUpdate) => void): Promise<UnlistenFn> =>
    isTauri()
      ? listen<unknown>(TORRENT_CONFIRM_EVENT, (e) => {
          if (isInspectUpdate(e.payload)) handler(e.payload);
        })
      : Promise.resolve(noopUnlisten),
  onTorrentProgress: (handler: (rows: TorrentRow[]) => void): Promise<UnlistenFn> =>
    isTauri()
      ? listen<unknown>(TORRENT_PROGRESS_EVENT, (e) => {
          const rows: unknown = e.payload;
          if (Array.isArray(rows) && rows.every(isTorrentRow)) handler(rows);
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
  pickImage: async (title: string): Promise<string | null> => {
    if (!isTauri()) return null;
    const picked = await open({
      multiple: false,
      title,
      filters: [{ name: "Görsel", extensions: ["png", "jpg", "jpeg", "webp"] }],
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
