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

/** `core::error::AppError::kind()` — extend in lockstep with Rust. */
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
  | "remote";

/** Window labels from `tauri.conf.json`. */
export type WindowLabel = "main" | "tray-widget";

// ── Command table ─────────────────────────────────────────────────────────

type NoArgs = Record<string, never>;

interface Commands {
  app_info: { args: NoArgs; result: AppInfo };
  core_status: { args: NoArgs; result: CoreStatus };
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
  },

  artwork: {
    searchGames: (term: string) => call("search_artwork_games", { term }),
    list: (sgdbGameId: number, kind: ArtworkKind) => call("list_artwork", { sgdbGameId, kind }),
    apply: (gameId: string, kind: ArtworkKind, url: string, sgdbGameId: number | null) =>
      call("apply_artwork", { gameId, kind, url, sgdbGameId }),
    setLocal: (gameId: string, kind: ArtworkKind, path: string) =>
      call("set_local_artwork", { gameId, kind, path }),
    clear: (gameId: string, kind: ArtworkKind) => call("clear_artwork", { gameId, kind }),
  },

  /** The key itself never reaches the frontend — only whether one is stored. */
  steamGridDb: {
    keyStatus: () => call("steamgriddb_key_status", {}),
    setKey: (key: string) => call("set_steamgriddb_key", { key }),
    deleteKey: () => call("delete_steamgriddb_key", {}),
  },
} as const;

/** Mirrors `core::shell::OPEN_PALETTE_EVENT`; emitted to `main` by `Alt+Shift+V`. */
const OPEN_PALETTE_EVENT = "vanta://open-command-palette";
/** Mirrors `library::service::GAME_STATUS_EVENT`; broadcast to every window. */
const GAME_STATUS_EVENT = "vanta://game-status";
/** Mirrors `library::service::LIBRARY_CHANGED_EVENT`; broadcast to every window. */
const LIBRARY_CHANGED_EVENT = "vanta://library-changed";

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
