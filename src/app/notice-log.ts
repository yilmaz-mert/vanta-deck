/**
 * The notice history (Step 16.11): every notice a window showed, newest first,
 * at most `HISTORY_LIMIT`, in memory only (gone at quit). A notice that faded
 * by its timer stays unseen until the list is opened; one closed by hand or by
 * its button was read where it stood.
 *
 * No React, no Tauri: `scripts/notice-log.test.mjs` imports this file.
 */

export type NoticeTone = "success" | "error" | "info";

/** One button on a notice ("Göster"); pressing it also closes the notice. */
export interface NoticeAction {
  label: string;
  run: () => void;
}

export interface Notice {
  id: number;
  tone: NoticeTone;
  title: string;
  message?: string | undefined;
  action?: NoticeAction | undefined;
}

export interface PastNotice extends Notice {
  /** `Date.now()` when it was shown. */
  at: number;
  seen: boolean;
}

export const HISTORY_LIMIT = 50;

/** `notice` shown at `at`, put on top; the oldest falls off past the limit. */
export function remember(history: readonly PastNotice[], notice: Notice, at: number): PastNotice[] {
  return [{ ...notice, at, seen: false }, ...history].slice(0, HISTORY_LIMIT);
}

/** The notice `id` was read where it stood. */
export function seenOne(history: PastNotice[], id: number): PastNotice[] {
  return history.some((n) => n.id === id && !n.seen) ? history.map((n) => (n.id === id ? { ...n, seen: true } : n)) : history;
}

/** The list was opened: everything in it is read. The same array when nothing changes. */
export function seenAll(history: PastNotice[]): PastNotice[] {
  return history.some((n) => !n.seen) ? history.map((n) => (n.seen ? n : { ...n, seen: true })) : history;
}

/** Faded before anyone read it, and not on screen now. */
export function unseen(history: readonly PastNotice[], showing: readonly Pick<Notice, "id">[]): PastNotice[] {
  return history.filter((n) => !n.seen && !showing.some((v) => v.id === n.id));
}
