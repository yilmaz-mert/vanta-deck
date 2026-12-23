/**
 * What a cloud-save job's phase means, and which jobs on screen are really
 * over. Pure (no Tauri or React import): `pnpm test` runs it under Node.
 */
import type { CloudGame, CloudStatus, SyncPhase, SyncProgress, UnmatchedBackup } from "./tauri";

/**
 * Every phase Rust can report. A `Record`, so that a phase missing here does
 * not compile: an event with an unknown phase is dropped, and the row it was
 * meant for would stay "at work" forever.
 */
const PHASES: Record<SyncPhase, "stoppable" | "running" | "over"> = {
  queued: "stoppable",
  scanning: "stoppable",
  packing: "stoppable",
  uploading: "stoppable",
  // Half restored saves would be worse than a restore that finishes.
  downloading: "running",
  restoring: "running",
  unchanged: "over",
  done: "over",
  failed: "over",
  cancelled: "over",
  restored: "over",
  restoreCut: "over",
};

export function isSyncPhase(phase: unknown): phase is SyncPhase {
  return typeof phase === "string" && Object.hasOwn(PHASES, phase);
}

export function isActivePhase(phase: SyncPhase): boolean {
  return PHASES[phase] !== "over";
}

/** A backup in such a phase can be stopped; a restore cannot. */
export function isCancellablePhase(phase: SyncPhase): boolean {
  return PHASES[phase] === "stoppable";
}

/** Where a game's versions are shown: on its own page, or by the row of this id on Cloud Save. */
export interface VersionsPlace {
  on: "game" | "cloudSave";
  id: string;
}

/**
 * The game page only for a game that is known to be in the library, and while
 * Drive can be read: Cloud Save has every other row, and the way to connect.
 * A cut-off restore of an unmatched backup leads to that backup: it is not
 * among the game's own versions as long as it is unmatched.
 */
export function versionsPlace(
  gameId: string,
  cloud: {
    connected: boolean;
    games: readonly Pick<CloudGame, "gameId" | "lastErrorFrom">[] | null;
    unmatched: readonly Pick<UnmatchedBackup, "gameId">[];
  },
): VersionsPlace {
  const game = cloud.games?.find((g) => g.gameId === gameId);
  const from = cloud.unmatched.find((u) => u.gameId === game?.lastErrorFrom);
  if (from) return { on: "cloudSave", id: from.gameId };
  return { on: game && cloud.connected ? "game" : "cloudSave", id: gameId };
}

export type SyncJobs = Record<string, SyncProgress>;

/**
 * The jobs without those Rust no longer knows: their last event never came.
 * `asked` are the jobs as they were when `status` was asked for; one that has
 * reported since then is newer than the answer and stays. Returns `now`
 * itself when nothing is dropped.
 */
export function withoutLostJobs(now: SyncJobs, asked: SyncJobs, status: Pick<CloudStatus, "activeJobs" | "waitingJobs">): SyncJobs {
  const known = new Set([...status.activeJobs, ...status.waitingJobs]);
  const kept = Object.entries(now).filter(([id, job]) => !isActivePhase(job.phase) || known.has(id) || asked[id] !== job);
  return kept.length === Object.keys(now).length ? now : Object.fromEntries(kept);
}
