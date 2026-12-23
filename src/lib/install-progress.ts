/**
 * Pure rules for `vanta://install-progress` snapshots (no Tauri import, so
 * `pnpm test` runs them under Node):
 * - `isInstallProgress` narrows the untrusted payload. Every phase Rust
 *   sends must pass: the 4.5.1 guard still expected the removed `finished`
 *   phase and dropped every end-of-run snapshot, leaving the card on
 *   "Installing · 0 B" after a cancel (Step 4.6a). Step 4.6c adds the
 *   install engine's fields (stage, step, percent, speed, report…).
 * - `mergeInstall` keeps the newest snapshot: a larger `runId` is a later
 *   run, a larger `seq` a later snapshot of the same run. A run that ended
 *   never goes back to `running`.
 * - `announcesEnd` / `endedUnanswered` / `endedAway`: which snapshot tells the
 *   user how a run ended, once per run. A planned one is told by its chain.
 * - `setupNews`: the moment to tell what became of the downloaded files that
 *   were to go after the install.
 * - `keepsResult`: its result window stays although the setup files went.
 * - `isDamaged` / `installedAs`: a completed run whose files did not check out.
 * - `landedElsewhere`: a wizard that closed well with nothing in its folder.
 * - `wizardFailure` words Inno Setup's exit code of a failed wizard run.
 */
import type { Messages } from "@/i18n";
import type { CompletedDownload, EngineReport, EngineStage, EngineStep, InstallLibraryOutcome, InstallPhase, InstallProgress, SetupFate, StepKind } from "./tauri";

const PHASES: readonly InstallPhase[] = ["running", "completed", "cancelled", "failed", "uncertain"];
const STAGES: readonly EngineStage[] = ["scanning", "preparing", "verifying", "installing", "checking", "other"];
const STEP_KINDS: readonly StepKind[] = ["extract", "run", "other"];
const FATES: readonly SetupFate[] = ["waiting", "checking", "deleted", "damaged", "unchecked", "failed"];
const LIBRARY: readonly InstallLibraryOutcome[] = ["added", "already", "pick"];

const isRecord = (v: unknown): v is Record<string, unknown> => typeof v === "object" && v !== null;
const isCount = (v: unknown): v is number => typeof v === "number" && Number.isFinite(v) && v >= 0;
const isCountOrNull = (v: unknown): v is number | null => v === null || isCount(v);
const oneOf = <T extends string>(list: readonly T[], v: unknown): v is T =>
  typeof v === "string" && (list as readonly string[]).includes(v);

function isEngineStep(v: unknown): v is EngineStep {
  return (
    isRecord(v) &&
    isCount(v.index) &&
    isCount(v.total) &&
    oneOf(STEP_KINDS, v.kind) &&
    (v.file === null || typeof v.file === "string")
  );
}

function isEngineReport(v: unknown): v is EngineReport {
  return (
    isRecord(v) &&
    isCount(v.filesOk) &&
    isCount(v.filesMd5) &&
    isCount(v.filesUnverified) &&
    isCount(v.bytes) &&
    isCount(v.retries) &&
    Array.isArray(v.problems) &&
    v.problems.every((p) => typeof p === "string") &&
    isCount(v.problemCount) &&
    (v.unpackFailure === null ||
      (isRecord(v.unpackFailure) && typeof v.unpackFailure.archive === "string" && typeof v.unpackFailure.audio === "boolean")) &&
    (v.error === null || typeof v.error === "string") &&
    isCount(v.secs) &&
    Array.isArray(v.messages) &&
    v.messages.every((m) => isRecord(m) && (m.level === "warn" || m.level === "error") && typeof m.text === "string")
  );
}

export function isInstallPhase(v: unknown): v is InstallPhase {
  return typeof v === "string" && (PHASES as readonly string[]).includes(v);
}

export function isInstallProgress(p: unknown): p is InstallProgress {
  return (
    isRecord(p) &&
    isCount(p.runId) &&
    isCount(p.seq) &&
    typeof p.dismissed === "boolean" &&
    typeof p.completedId === "number" &&
    typeof p.name === "string" &&
    typeof p.target === "string" &&
    isInstallPhase(p.phase) &&
    isCount(p.writtenBytes) &&
    (p.pid === null || typeof p.pid === "number") &&
    typeof p.elevated === "boolean" &&
    typeof p.startedAt === "number" &&
    (p.exitCode === null || typeof p.exitCode === "number") &&
    typeof p.redistRunning === "boolean" &&
    typeof p.fileCheckOpen === "boolean" &&
    typeof p.hasInstalledManifest === "boolean" &&
    (p.engine === "arc" || p.engine === "wizard") &&
    (p.percent === null || (isCount(p.percent) && p.percent <= 100)) &&
    (p.stage === null || oneOf(STAGES, p.stage)) &&
    (p.step === null || isEngineStep(p.step)) &&
    isCountOrNull(p.bytesPerSec) &&
    isCountOrNull(p.etaSecs) &&
    typeof p.cancelRequested === "boolean" &&
    (p.report === null || isEngineReport(p.report)) &&
    typeof p.partialCleanable === "boolean" &&
    typeof p.interrupted === "boolean" &&
    typeof p.planned === "boolean" &&
    (p.library === null || oneOf(LIBRARY, p.library)) &&
    (p.gameId === null || typeof p.gameId === "string") &&
    (p.setupFate === null || oneOf(FATES, p.setupFate)) &&
    isCountOrNull(p.setupFreed)
  );
}

/** The snapshot to keep when `next` arrives while `prev` is on screen. */
export function mergeInstall(prev: InstallProgress | null, next: InstallProgress): InstallProgress {
  if (prev === null) return next;
  if (next.runId !== prev.runId) return next.runId > prev.runId ? next : prev;
  if (next.seq <= prev.seq) return prev;
  if (prev.phase !== "running" && next.phase === "running") return prev;
  return next;
}

/** Inno Setup's documented exit codes, for a failed run. */
export function wizardFailure(i: Messages["torrent"]["install"], code: number | null): string {
  switch (code) {
    case 1:
    case 3:
    case 4:
    case 7:
      return i.failure[code];
    case 8:
      return i.failure[7];
    default:
      return i.failure.other;
  }
}

/** A run that was running in `prev` and ended in `next` (the moment to announce it). */
export function justEnded(prev: InstallProgress | null, next: InstallProgress): boolean {
  return prev !== null && prev.runId === next.runId && prev.phase === "running" && next.phase !== "running";
}

/**
 * `next` is the moment to tell how the run ended. A completed one waits for
 * the library's answer, any other is told as soon as it ends. Never a planned
 * one, however it ended: its chain says it.
 */
export function announcesEnd(prev: InstallProgress | null, next: InstallProgress): boolean {
  if (next.planned) return false;
  if (next.phase !== "completed") return justEnded(prev, next);
  return prev !== null && prev.runId === next.runId && prev.library === null && next.library !== null;
}

/** `prev` completed, and another run took its place before the library answered: it is told now, without the answer. */
export function endedUnanswered(prev: InstallProgress | null, next: InstallProgress): boolean {
  return prev !== null && prev.runId !== next.runId && prev.phase === "completed" && !prev.planned && prev.library === null;
}

/** `p`, the last snapshot heard while there was no window, tells how a run ended (`announcesEnd`, with nothing known of before). */
export function endedAway(p: InstallProgress): boolean {
  if (p.phase === "running" || p.dismissed || p.planned) return false;
  return p.phase !== "completed" || p.library !== null;
}

/** The states the downloaded files stay in for good. */
export type SetupEnd = Exclude<SetupFate, "waiting" | "checking">;

const setupEnd = (fate: SetupFate | null): SetupEnd | null => (fate === null || fate === "waiting" || fate === "checking" ? null : fate);

/** `next` is the moment to tell what became of the downloaded files (`prev` = `null`: nothing was heard before); `null` = nothing new. */
export function setupNews(prev: InstallProgress | null, next: InstallProgress): SetupEnd | null {
  const end = setupEnd(next.setupFate);
  return prev !== null && (prev.runId !== next.runId || setupEnd(prev.setupFate) !== null) ? null : end;
}

/** The setup files are going, went, or went in part by themselves: the result says so until it is closed. */
export const keepsResult = (p: InstallProgress): boolean =>
  p.phase === "completed" && (p.setupFate === "checking" || p.setupFate === "deleted" || p.setupFate === "failed");

/**
 * The run still speaks for its download in `items`: not when that one was
 * downloaded once more after the run's setup files were deleted.
 */
export function runStillHolds(run: InstallProgress, items: readonly CompletedDownload[]): boolean {
  return run.setupFate !== "deleted" || !items.some((item) => item.id === run.completedId && item.completedAt > run.startedAt);
}

/** Files of the installed game failed the engine's own check (Rust: `autopilot::install_end`). */
export const isDamaged = (report: EngineReport | null): boolean => report !== null && (report.problemCount > 0 || report.filesOk < report.filesMd5);

/** How a completed run is told: by the library's answer, or as damaged. Rust answers `pick` for both a damaged game and one it cannot choose the program of. */
export const installedAs = ({ library, report }: Pick<InstallProgress, "library" | "report">): InstallLibraryOutcome | "damaged" | null =>
  library !== "added" && library !== "already" && isDamaged(report) ? "damaged" : library;

/** The wizard closed without an error and the folder it was given is empty: the game may be in another one. */
export const landedElsewhere = (p: Pick<InstallProgress, "engine" | "phase" | "exitCode" | "writtenBytes">): boolean =>
  p.engine === "wizard" && p.phase === "cancelled" && (p.exitCode === 0 || p.exitCode === null) && p.writtenBytes === 0;
