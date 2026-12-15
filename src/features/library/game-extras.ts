/**
 * Pure rules of the game page's extra sections: which technical badges to
 * show, whether the launch/notes form has something to save, and the
 * viewer's order. No Tauri or React import, so `pnpm test` loads it
 * (`scripts/game-extras.test.mjs`).
 */
import type { PcgwInfo } from "@/lib/tauri";

export const MAX_NOTES_CHARS = 10_000;
export const MAX_LAUNCH_ARGS_CHARS = 2_000;
/** Cards shown before "show all": full rows at 2, 3 and 4 columns. */
export const SHOTS_PREVIEW = 12;

export type BadgeState = "supported" | "partial" | "patch" | "unsupported";
export interface TechBadge {
  feature: "ultrawide" | "highFps" | "hdr" | "controller";
  state: BadgeState;
}

const STATES: Record<string, BadgeState | undefined> = {
  true: "supported",
  full: "supported",
  partial: "partial",
  hackable: "patch",
  false: "unsupported",
};

/** The features the wiki says something about; unknown ones make no noise. */
export function techBadges(info: Pick<PcgwInfo, TechBadge["feature"]>): TechBadge[] {
  return (["ultrawide", "highFps", "hdr", "controller"] as const).flatMap((feature) => {
    const state = STATES[info[feature]];
    return state ? [{ feature, state }] : [];
  });
}

/** Unsaved edits of the form; `null` = untouched, so the stored value shows. */
export interface ExtrasDraft {
  launchArgs: string | null;
  notes: string | null;
}

export interface Extras {
  launchArgs: string;
  notes: string;
}

/** The values on screen and whether they differ from what is stored. */
export function readDraft(draft: ExtrasDraft, stored: Extras): Extras & { dirty: boolean } {
  const launchArgs = draft.launchArgs ?? stored.launchArgs;
  const notes = draft.notes ?? stored.notes;
  // Rust trims the arguments: outer spaces are no change.
  return { launchArgs, notes, dirty: launchArgs.trim() !== stored.launchArgs || notes !== stored.notes };
}

/** After a save: what was sent is stored now, anything typed meanwhile stays. */
export function afterSave(draft: ExtrasDraft, sent: Extras): ExtrasDraft {
  return {
    launchArgs: draft.launchArgs === sent.launchArgs ? null : draft.launchArgs,
    notes: draft.notes === sent.notes ? null : draft.notes,
  };
}

/** The viewer's next index, wrapping around. */
export function step(index: number, by: number, count: number): number {
  return count === 0 ? 0 : (index + by + count) % count;
}
