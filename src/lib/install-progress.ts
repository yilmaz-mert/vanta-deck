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
 * - `wizardFailure` words Inno Setup's exit code of a failed wizard run.
 */
import type { Messages } from "@/i18n";
import type { EngineReport, EngineStage, EngineStep, InstallPhase, InstallProgress, StepKind } from "./tauri";

const PHASES: readonly InstallPhase[] = ["running", "completed", "cancelled", "failed", "uncertain"];
const STAGES: readonly EngineStage[] = ["scanning", "preparing", "verifying", "installing", "checking", "other"];
const STEP_KINDS: readonly StepKind[] = ["extract", "run", "other"];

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
    typeof p.interrupted === "boolean"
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
