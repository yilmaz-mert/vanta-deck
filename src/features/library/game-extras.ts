/**
 * Pure rules of the game page's extra sections: which technical badges to
 * show and the viewer's order (what the launch/notes form has to save:
 * `app/extras-draft.ts`). No Tauri or React import, so `pnpm test` loads it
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

/** The viewer's next index, wrapping around. */
export function step(index: number, by: number, count: number): number {
  return count === 0 ? 0 : (index + by + count) % count;
}
