/**
 * Pure rules for `vanta://install-progress` snapshots (no Tauri import, so
 * `pnpm test` runs them under Node):
 * - `isInstallProgress` narrows the untrusted payload. Every phase Rust
 *   sends must pass: the 4.5.1 guard still expected the removed `finished`
 *   phase and dropped every end-of-run snapshot, leaving the card on
 *   "Installing · 0 B" after a cancel (Step 4.6a).
 * - `mergeInstall` keeps the newest snapshot: a larger `runId` is a later
 *   run, a larger `seq` a later snapshot of the same run. A run that ended
 *   never goes back to `running`.
 */
import type { InstallPhase, InstallProgress } from "./tauri";

const PHASES: readonly InstallPhase[] = ["running", "completed", "cancelled", "failed", "uncertain"];

const isRecord = (v: unknown): v is Record<string, unknown> => typeof v === "object" && v !== null;
const isCount = (v: unknown): v is number => typeof v === "number" && Number.isFinite(v) && v >= 0;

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
    typeof p.hasInstalledManifest === "boolean"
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

/** A run that was running in `prev` and ended in `next` (the moment to announce it). */
export function justEnded(prev: InstallProgress | null, next: InstallProgress): boolean {
  return prev !== null && prev.runId === next.runId && prev.phase === "running" && next.phase !== "running";
}
