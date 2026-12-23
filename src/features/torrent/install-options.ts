/**
 * Pure rules of the install dialog (no Tauri/React import, so `pnpm test`
 * runs them under Node).
 * - `chooseEngine`: the probe decides the starting engine; a probe that
 *   fails or says `supported: false` means the repack's own wizard, and so
 *   does a download this engine could not unpack before.
 * - `wizardStep`: whether the wizard is the way on after an engine run.
 * - `initialSelection` / `toggleComponent`: base components are locked,
 *   `exclusive` ones behave like radios, a component whose archive was not
 *   downloaded can never be chosen.
 * - `buildOptions`: everything handed to Rust; the priority mode goes along
 *   for both ways of installing.
 *   Only the engine's install is followed by a check, so only it may delete
 *   the downloaded files; the shortcut goes with both.
 * - `defaultInstallRoot`: the folder games go into, never one game's own.
 * - `isTight`: whether the drive is too full for the unpacked game.
 * - `runButtons`: a running engine only offers "cancel"; a running wizard
 *   only offers "stop following".
 */
import type { ComponentOption, InstallEngine, InstallOptionsInput, InstallPriority, InstallProgress, ProbeReport } from "../../lib/tauri.ts";

export type ProbeState =
  /** No repack: only its own wizard can install it, nothing to ask the engine. */
  | { state: "none" }
  | { state: "loading" }
  | { state: "ready"; report: ProbeReport }
  | { state: "error"; message: string };

/** Why the wizard is used instead of the engine (`null` = the engine is available). */
export type FallbackReason = "unsupported" | "failed" | null;

export function fallbackReason(probe: ProbeState): FallbackReason {
  if (probe.state === "error") return "failed";
  if (probe.state === "ready" && !probe.report.supported) return "unsupported";
  return null;
}

/** The engine a dialog starts with once the probe answered. */
export function chooseEngine(probe: ProbeState, engineFailed = false): InstallEngine {
  return probe.state === "ready" && probe.report.supported && !engineFailed ? "arc" : "wizard";
}

/** Not selectable: its archive was not downloaded. */
export const isMissing = (c: ComponentOption, missingArchives: readonly string[]): boolean =>
  !c.archivePresent || missingArchives.includes(c.name);

/** Locked on: part of the base game. */
export const isLocked = (c: ComponentOption): boolean => c.base;

/** Names selected at the start: base + defaults that exist; one pick per exclusive group. */
export function initialSelection(report: ProbeReport): Set<string> {
  const picked = new Set<string>();
  let exclusiveTaken = false;
  for (const c of report.components) {
    if (isMissing(c, report.missingArchives)) continue;
    if (c.base) picked.add(c.name);
    else if (c.defaultOn) {
      if (c.exclusive) {
        if (exclusiveTaken) continue;
        exclusiveTaken = true;
      }
      picked.add(c.name);
    }
  }
  return picked;
}

/**
 * The selection after the user clicked `name`. Locked and missing ones never
 * change; ticking an exclusive one unticks the other exclusive ones, and
 * an exclusive one cannot be unticked (exactly one stays chosen).
 */
export function toggleComponent(report: ProbeReport, selected: ReadonlySet<string>, name: string): Set<string> {
  const target = report.components.find((c) => c.name === name);
  const next = new Set(selected);
  if (!target || isLocked(target) || isMissing(target, report.missingArchives)) return next;
  if (target.exclusive) {
    for (const c of report.components) if (c.exclusive) next.delete(c.name);
    next.add(name);
    return next;
  }
  if (next.has(name)) next.delete(name);
  else next.add(name);
  return next;
}

/** True when the selection is the engine's own default (then `components` is omitted). */
export function isDefaultSelection(report: ProbeReport, selected: ReadonlySet<string>): boolean {
  const base = initialSelection(report);
  return base.size === selected.size && [...base].every((n) => selected.has(n));
}

/** What the engine leaves free on the drive (`service::ENGINE_MARGIN`). */
const ENGINE_MARGIN = 1024 ** 3;

/**
 * Too little room: for the unpacked game (`outputBytes`) when the probe knows
 * its size, else for as much as was downloaded, which an install rarely stays
 * under. An unknown free space warns of nothing.
 */
export function isTight(freeBytes: number | null, totalBytes: number, outputBytes: number | null): boolean {
  if (freeBytes === null) return false;
  return outputBytes === null ? freeBytes < totalBytes : freeBytes <= outputBytes + ENGINE_MARGIN;
}

// ── Where the next game goes ──────────────────────────────────────────────

const trimEnd = (path: string) => path.replace(/[\\/]+$/, "");

/** `D:\Games` + `Hades II` → `D:\Games\Hades II`. */
export const joinPath = (base: string, name: string): string => `${trimEnd(base)}\\${name}`;

/** `D:\Games\Hades` → `D:\Games`; `D:\Hades` → `D:\`. */
export function parentFolder(path: string): string {
  const own = trimEnd(path);
  const parent = trimEnd(own.slice(0, Math.max(own.lastIndexOf("\\"), own.lastIndexOf("/")) + 1));
  if (parent === "") return path;
  return /^[a-z]:$/i.test(parent) ? `${parent}\\` : parent;
}

const STEAM_GAMES = /[\\/]steamapps[\\/]common([\\/]|$)/i;

/**
 * The folder to propose the next game in: the one the last install went into,
 * else the library folder scanned last. Adding an installed game to the
 * library scans that game's own folder, so a root that is one game's folder
 * (`gameFolders`) stands for the folder around it. Steam's own games folder
 * is passed over: Rust refuses it (`installer::check_new_target`).
 */
export function defaultInstallRoot(
  remembered: string | null,
  roots: readonly { path: string; addedAt: number }[],
  gameFolders: readonly string[],
): string | null {
  if (remembered !== null && !STEAM_GAMES.test(remembered)) return remembered;
  const latest = [...roots].sort((a, b) => b.addedAt - a.addedAt).find((root) => !STEAM_GAMES.test(root.path));
  if (!latest) return null;
  const key = (path: string) => trimEnd(path).replaceAll("/", "\\").toLowerCase();
  return gameFolders.some((folder) => key(folder) === key(latest.path)) ? parentFolder(latest.path) : latest.path;
}

export type MemoryMode = "auto" | "custom";

/** The computer stays usable during an install unless the user asks for full power. */
export const DEFAULT_PRIORITY: InstallPriority = "balanced";

/** The setup page's two boxes. */
export interface AfterInstall {
  wipeSetup: boolean;
  shortcut: boolean;
}

/** Everything the dialog hands to `torrent_install_start`. */
export function buildOptions(
  engine: InstallEngine,
  report: ProbeReport | null,
  selected: ReadonlySet<string>,
  memory: { mode: MemoryMode; limitGb: number },
  priorityMode: InstallPriority = DEFAULT_PRIORITY,
  after: AfterInstall = { wipeSetup: false, shortcut: false },
): InstallOptionsInput {
  const { shortcut } = after;
  if (engine === "wizard" || report === null) return { engine: "wizard", priorityMode, shortcut };
  return {
    engine: "arc",
    components: isDefaultSelection(report, selected) ? null : [...selected],
    memoryLimitGb: memory.mode === "custom" ? Math.max(1, Math.floor(memory.limitGb)) : null,
    priorityMode,
    wipeSetup: after.wipeSetup,
    shortcut,
  };
}

/** Runtimes the repack would install that this computer lacks. */
export const missingRuntimes = (report: ProbeReport) => report.runtimes.filter((r) => !r.installed);

export interface RunButtons {
  /** "İptal Et" (`torrent_install_cancel`). */
  cancel: boolean;
  /** Disabled and shown as "Durduruluyor…". */
  cancelDisabled: boolean;
  /** "İzlemeyi Kapat" (`torrent_install_dismiss`). */
  dismiss: boolean;
}

/** The 4.6c contract: an engine run is cancelled, a wizard run is only dismissed. */
export function runButtons(install: Pick<InstallProgress, "engine" | "cancelRequested">): RunButtons {
  if (install.engine === "arc") return { cancel: true, cancelDisabled: install.cancelRequested, dismiss: false };
  return { cancel: false, cancelDisabled: false, dismiss: true };
}

export type EndKind = "completed" | "cancelled" | "failed" | "uncertain" | "interrupted";

/** How the finished view names a run; an `interrupted` run is its own state, unless it had ended well before the app closed. */
export function endKind(install: Pick<InstallProgress, "phase" | "interrupted">): EndKind {
  if (install.interrupted && install.phase !== "completed") return "interrupted";
  return install.phase === "running" ? "uncertain" : install.phase;
}

/**
 * The wizard after an engine run that did not finish: `recommended` once the
 * engine failed on its own, `offered` when the run was only cut off.
 */
export function wizardStep(install: Pick<InstallProgress, "engine" | "phase" | "interrupted">): "recommended" | "offered" | null {
  if (install.engine !== "arc" || install.phase === "completed") return null;
  if (install.interrupted) return "offered";
  return install.phase === "failed" ? "recommended" : null;
}

export const canCleanPartial = (install: Pick<InstallProgress, "partialCleanable" | "phase">): boolean =>
  install.partialCleanable && install.phase !== "running";
