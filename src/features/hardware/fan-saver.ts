/**
 * Saving fans without waiting for it, and taking it back. What the user set is
 * on the page at once; it goes to Rust one request at a time, and while one is
 * under way only the newest wish for each fan is kept for the next. No Tauri or
 * React import, so `pnpm test` loads it (`scripts/fan-saver.test.mjs`).
 */
import type { FanChanges, FanProfile, FanSettings, HardwareState } from "@/lib/tauri";

/** Both sides come from the same object, so their keys have the same order. */
export const sameSettings = (a: FanSettings | null, b: FanSettings | null): boolean => JSON.stringify(a) === JSON.stringify(b);

// ── Saving ────────────────────────────────────────────────────────────────

/** What the user wants and Rust has not confirmed yet. */
export interface Unsaved {
  /** The profile they picked. */
  profile: string | null;
  /** By profile. */
  changes: Partial<Record<string, FanChanges>>;
}

export const NOTHING_UNSAVED: Unsaved = { profile: null, changes: {} };

export type SaveJob = { what: "profile"; profile: string } | { what: "fans"; profile: string; changes: FanChanges };

export interface SaverPort {
  send: (job: SaveJob) => Promise<HardwareState>;
  /** The state after a job, followed at once by `show`. */
  saved: (state: HardwareState) => void;
  /** Dropped: the page goes back to what Rust has. */
  failed: (job: SaveJob, error: unknown) => void;
  show: (unsaved: Unsaved) => void;
}

export interface Saver {
  setProfile: (profile: string) => void;
  setFans: (profile: string, changes: FanChanges) => void;
}

export function createSaver(port: SaverPort): Saver {
  let sending: SaveJob | null = null;
  let waiting: SaveJob[] = [];
  let draining = false;

  const unsaved = (): Unsaved => {
    const jobs = sending === null ? waiting : [sending, ...waiting];
    return jobs.reduce<Unsaved>(
      (all, job) => (job.what === "profile" ? { ...all, profile: job.profile } : { ...all, changes: { ...all.changes, [job.profile]: { ...all.changes[job.profile], ...job.changes } } }),
      NOTHING_UNSAVED,
    );
  };

  const drain = async () => {
    if (draining) return;
    draining = true;
    for (let job = waiting.shift(); job !== undefined; job = waiting.shift()) {
      sending = job;
      try {
        const state = await port.send(job);
        sending = null;
        port.saved(state);
      } catch (error) {
        sending = null;
        port.failed(job, error);
      }
      port.show(unsaved());
    }
    draining = false;
  };

  const add = (job: SaveJob) => {
    const same = waiting.find((other) => other.what === job.what && (job.what === "profile" || other.profile === job.profile));
    const merged: SaveJob = same?.what === "fans" && job.what === "fans" ? { ...job, changes: { ...same.changes, ...job.changes } } : job;
    waiting = same === undefined ? [...waiting, merged] : waiting.map((other) => (other === same ? merged : other));
    port.show(unsaved());
    void drain();
  };

  return {
    setProfile: (profile) => add({ what: "profile", profile }),
    setFans: (profile, changes) => {
      if (Object.keys(changes).length > 0) add({ what: "fans", profile, changes });
    },
  };
}

/** A profile with changes on it, as Rust will have it (`hardware::repo::set_fans`). */
export function withChanges(profile: FanProfile, changes: FanChanges | undefined): FanProfile {
  if (changes === undefined) return profile;
  const [fans, curves] = [{ ...profile.fans }, { ...profile.curves }];
  for (const [fan, settings] of Object.entries(changes)) {
    const before = fans[fan]?.mode;
    if (settings === null || settings.mode.kind === "curve") delete curves[fan];
    else if (before?.kind === "curve") curves[fan] = before.points;
    if (settings === null) delete fans[fan];
    else fans[fan] = settings;
  }
  return { ...profile, fans, curves };
}

/** What the page shows: Rust's state with the user's newest wishes on it. */
export function withUnsaved(state: HardwareState, { profile, changes }: Unsaved): HardwareState {
  return {
    ...state,
    activeProfile: profile ?? state.activeProfile,
    // Picking a profile ends a rule's.
    heldProfile: profile === null ? state.heldProfile : null,
    profiles: state.profiles.map((p) => withChanges(p, changes[p.id])),
  };
}

// ── Taking it back ────────────────────────────────────────────────────────

/** What one fan was before a change; fans changed together share the number. */
interface Step {
  change: number;
  before: FanSettings | null;
}

/** The changes of this session in one profile, by fan, the newest last. */
export type FanHistory = Partial<Record<string, Step[]>>;

const MAX_STEPS = 20;

const settingsOf = (profile: FanProfile, fan: string): FanSettings | null => profile.fans[fan] ?? null;

/** `profile` as it was before `changes`. */
export function remembered(history: FanHistory, profile: FanProfile, changes: FanChanges, change: number): FanHistory {
  const steps = Object.keys(changes).map((fan) => [fan, [...(history[fan] ?? []), { change, before: settingsOf(profile, fan) }].slice(-MAX_STEPS)]);
  return { ...history, ...Object.fromEntries(steps) };
}

/** The newest step that would change something: one that never got saved would not. */
function lastStep(history: FanHistory, profile: FanProfile, fan: string): { at: number; step: Step } | null {
  const steps = history[fan] ?? [];
  const at = steps.findLastIndex((step) => !sameSettings(step.before, settingsOf(profile, fan)));
  const step = steps[at];
  return step === undefined ? null : { at, step };
}

/**
 * Takes back the newest change of `fan`, and with it what the same change did
 * to other fans, unless those were changed again since. `null`: nothing to
 * take back.
 */
export function takeBack(history: FanHistory, profile: FanProfile, fan: string): { changes: FanChanges; history: FanHistory } | null {
  const newest = lastStep(history, profile, fan);
  if (newest === null) return null;
  const changes: FanChanges = {};
  const left: FanHistory = { ...history };
  for (const [id, steps] of Object.entries(history)) {
    const last = lastStep(history, profile, id);
    if (steps === undefined || last === null || last.step.change !== newest.step.change) continue;
    changes[id] = last.step.before;
    left[id] = steps.slice(0, last.at);
  }
  return { changes, history: left };
}
