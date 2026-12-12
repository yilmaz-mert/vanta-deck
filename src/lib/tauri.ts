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
import { invoke, isTauri } from "@tauri-apps/api/core";
import type { UnlistenFn } from "@tauri-apps/api/event";
import { getCurrentWindow } from "@tauri-apps/api/window";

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

/** `core::error::AppError::kind()` — extend in lockstep with Rust. */
export type IpcErrorKind = "io" | "tauri";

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
  return typeof e === "object" && e !== null && "kind" in e && "message" in e;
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
} as const;

/** Mirrors `core::shell::OPEN_PALETTE_EVENT`; emitted to `main` by `Alt+Shift+V`. */
const OPEN_PALETTE_EVENT = "vanta://open-command-palette";

const noopUnlisten: UnlistenFn = () => {};

export const events = {
  onOpenCommandPalette: (handler: () => void): Promise<UnlistenFn> =>
    isTauri() ? getCurrentWindow().listen(OPEN_PALETTE_EVENT, () => handler()) : Promise.resolve(noopUnlisten),
} as const;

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
