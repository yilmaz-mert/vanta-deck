/**
 * What was typed into a game's launch arguments and notes and is not stored
 * yet, per game. No React, no Tauri: `scripts/game-extras.test.mjs` and
 * `scripts/woke.test.mjs` import this file. The store: `extras-drafts.ts`.
 */

/** Unsaved edits of the form; `null` = untouched, so the stored value shows. */
export interface ExtrasDraft {
  launchArgs: string | null;
  notes: string | null;
}

export interface Extras {
  launchArgs: string;
  notes: string;
}

/** gameId → its draft; a game without one has nothing typed. */
export type ExtrasDrafts = Readonly<Record<string, ExtrasDraft>>;

export const NO_DRAFT: ExtrasDraft = { launchArgs: null, notes: null };

/** The drafts with this game's changed; one with nothing typed is not kept. */
export function withDraft(drafts: ExtrasDrafts, gameId: string, draft: ExtrasDraft): ExtrasDrafts {
  const { [gameId]: _before, ...rest } = drafts;
  return draft.launchArgs === null && draft.notes === null ? rest : { ...rest, [gameId]: draft };
}

/** The values on screen and whether they differ from what is stored. */
export function readDraft(draft: ExtrasDraft, stored: Extras): Extras & { dirty: boolean } {
  const launchArgs = draft.launchArgs ?? stored.launchArgs;
  const notes = draft.notes ?? stored.notes;
  // Rust trims the arguments: outer spaces are no change.
  return { launchArgs, notes, dirty: launchArgs.trim() !== stored.launchArgs || notes !== stored.notes };
}

/** The draft without what was typed back to the stored value. */
export function unsaved(draft: ExtrasDraft, stored: Extras): ExtrasDraft {
  return {
    launchArgs: draft.launchArgs?.trim() === stored.launchArgs ? null : draft.launchArgs,
    notes: draft.notes === stored.notes ? null : draft.notes,
  };
}

/** After a save: what was sent is stored now (`null` = not sent), anything typed meanwhile stays. */
export function afterSave(draft: ExtrasDraft, sent: ExtrasDraft): ExtrasDraft {
  return {
    launchArgs: draft.launchArgs === sent.launchArgs ? null : draft.launchArgs,
    notes: draft.notes === sent.notes ? null : draft.notes,
  };
}

/** Drafts left by a page that went to sleep; what does not read is dropped. */
export function readDrafts(value: unknown): ExtrasDrafts {
  if (typeof value !== "object" || value === null) return {};
  const typed = (v: unknown): v is string | null => v === null || typeof v === "string";
  let drafts: ExtrasDrafts = {};
  for (const [gameId, draft] of Object.entries(value)) {
    if (typeof draft !== "object" || draft === null) continue;
    const { launchArgs, notes } = draft as Record<string, unknown>;
    if (typed(launchArgs) && typed(notes)) drafts = withDraft(drafts, gameId, { launchArgs, notes });
  }
  return drafts;
}
