/**
 * Typed IPC seam — the ONLY file that imports from `@tauri-apps/api`.
 *
 * Features call `ipc.*` / `appWindow.*`; they never call `invoke` with a
 * string. Every Rust command registered in `src-tauri/src/lib.rs`
 * (`generate_handler!`) has exactly one entry in `Commands` below, and its
 * arg/result types mirror the Rust structs (serde `camelCase`).
 *
 * Failure mode: every `ipc.*` promise rejects with `IpcCallError`, whose
 * `kind` mirrors `AppError::kind()` in `src-tauri/src/core/error.rs`.
 */
import { invoke, isTauri } from "@tauri-apps/api/core";
import { getCurrentWindow } from "@tauri-apps/api/window";

// ── Shared types (mirror Rust) ────────────────────────────────────────────

/** `core::app_info::AppInfo` */
export interface AppInfo {
  name: string;
  version: string;
  dataDir: string;
}

/** `core::error::AppError::kind()` — extend in lockstep with Rust. */
export type IpcErrorKind = "io" | "tauri";

// ── Command table ─────────────────────────────────────────────────────────

interface Commands {
  app_info: { args: Record<string, never>; result: AppInfo };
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
} as const;

/** Custom title bar controls (window has `decorations: false`). No-ops outside Tauri. */
export const appWindow = {
  minimize: () => (isTauri() ? getCurrentWindow().minimize() : Promise.resolve()),
  toggleMaximize: () => (isTauri() ? getCurrentWindow().toggleMaximize() : Promise.resolve()),
  close: () => (isTauri() ? getCurrentWindow().close() : Promise.resolve()),
} as const;
