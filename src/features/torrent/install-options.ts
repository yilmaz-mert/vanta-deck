/**
 * Pure rules of the install dialog (no Tauri/React import, so `pnpm test`
 * runs them under Node).
 * - `ownOnly` / `chooseEngine`: the probe decides what installs it; a probe
 *   that fails or says `supported: false` means the game's own setup window,
 *   and so does, at first, a download this engine could not unpack before.
 * - `startSelection`: what is chosen at first: the defaults, in the app's own
 *   language when the download has it. `languagesOf` / `extrasOf`: what there
 *   is to choose; `leftOut`: what would be installed but was not downloaded.
 * - `initialSelection` / `toggleComponent`: base components are locked,
 *   `exclusive` ones behave like radios, a component whose archive was not
 *   downloaded can never be chosen.
 * - `buildOptions`: everything handed to Rust; the priority mode goes along
 *   for both ways of installing.
 *   Only the engine's install is followed by a check, so only it may delete
 *   the downloaded files; the shortcut goes with both.
 * - `defaultInstallRoot`: the folder games go into, never one game's own.
 * - `isTight`: whether the drive is too full for the unpacked game;
 *   `isRefused`: whether the engine would then not even begin.
 * - `sameFolderOn`: the game's folder on another drive.
 * - `languageName`: a language as the user calls it, not as the installer does.
 * What the window shows is decided in `install-view.ts`.
 */
import type { ComponentOption, InstallEngine, InstallOptionsInput, InstallPriority, ProbeReport } from "../../lib/tauri.ts";

export type ProbeState =
  /** No repack: only its own wizard can install it, nothing to ask the engine. */
  | { state: "none" }
  | { state: "loading" }
  | { state: "ready"; report: ProbeReport }
  | { state: "error"; message: string };

/** Only the game's own setup window can install it. */
export const ownOnly = (probe: ProbeState): boolean => probe.state === "none" || probe.state === "error" || (probe.state === "ready" && !probe.report.supported);

/** What installs it unless the user says otherwise. While the probe runs the engine is expected, so the window does not turn twice. */
export const chooseEngine = (probe: ProbeState, engineFailed = false): InstallEngine => (ownOnly(probe) || engineFailed ? "wizard" : "arc");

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

/** The languages there are to choose from; one is no choice. */
export const languagesOf = (report: ProbeReport): ComponentOption[] => {
  const there = report.components.filter((c) => c.exclusive && !isMissing(c, report.missingArchives));
  return there.length > 1 ? there : [];
};

/** What can be left out or added besides the language; without its files it cannot be added. */
export const extrasOf = (report: ProbeReport): ComponentOption[] => report.components.filter((c) => !c.exclusive && !isLocked(c));

/** Would be installed by itself, but its files were not downloaded. */
export const leftOut = (report: ProbeReport): ComponentOption[] => report.components.filter((c) => (c.defaultOn || isLocked(c)) && !c.exclusive && isMissing(c, report.missingArchives));

/** `initialSelection`, in the language `tag` when the download has it. */
export function startSelection(report: ProbeReport, tag: string): Set<string> {
  const spoken = languagesOf(report).find((c) => languageTag(c.description || c.name) === tag);
  const first = initialSelection(report);
  return spoken ? toggleComponent(report, first, spoken.name) : first;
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

/**
 * The engine asks Windows first and then refuses to begin on such a drive, so
 * "install anyway" would only cost a prompt. Not said of less than the default
 * selection, nor of a folder that is there: what is in it is written over.
 */
export function isRefused(report: ProbeReport, selected: ReadonlySet<string>, freeBytes: number | null, folderExists: boolean): boolean {
  if (report.outputBytes === null || folderExists || !isTight(freeBytes, 0, report.outputBytes)) return false;
  return extrasOf(report).every((c) => !c.defaultOn || isMissing(c, report.missingArchives) || selected.has(c.name));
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

/** The same folder on another drive: `D:\Oyunlar\X` on `E:\` → `E:\Oyunlar\X`. A folder on no drive (a network share) keeps only its last part. */
export function sameFolderOn(mount: string, path: string): string {
  const drive = mount.slice(0, 2);
  return /^[a-z]:/i.test(path) ? `${drive}${path.slice(2)}` : joinPath(drive, trimEnd(path).split(/[\\/]/).pop() ?? "");
}

/** The game's folder inside `picked`; the folder picked itself when it is already called that. */
export const gameFolderIn = (picked: string, name: string): string => (trimEnd(picked).toLowerCase().endsWith(`\\${name.toLowerCase()}`) ? trimEnd(picked) : joinPath(picked, name));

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

const GB = 1024 ** 3;

/** Limits worth offering on a computer with this much memory (`0` = not known). */
export const memoryChoices = (totalBytes: number): number[] => [2, 4, 8, 16, 32].filter((gb) => gb * GB <= (totalBytes || 16 * GB));

/** The computer stays usable during an install unless the user asks for full power. */
export const DEFAULT_PRIORITY: InstallPriority = "balanced";

/** The two boxes of the window. */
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

// ── Languages ─────────────────────────────────────────────────────────────

/** Languages as installers name them. */
const TAGS: Record<string, string> = {
  turkish: "tr", english: "en", german: "de", french: "fr", spanish: "es", italian: "it", russian: "ru", polish: "pl", japanese: "ja", korean: "ko", portuguese: "pt",
};

/** `English`, `English language pack` → `en`; anything else is not taken for a language. */
export function languageTag(name: string): string | null {
  const word = name.trim().toLowerCase().replace(/\s+(language|text|files|pack)(\s+(files|pack))?$/, "");
  return TAGS[word] ?? null;
}

export function languageName(name: string, locale: string): string {
  const tag = languageTag(name);
  if (tag === null) return name;
  const text = new Intl.DisplayNames([locale], { type: "language" }).of(tag) ?? name;
  return text.charAt(0).toLocaleUpperCase(locale) + text.slice(1);
}
