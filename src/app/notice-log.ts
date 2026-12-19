/**
 * The notice history (Step 16.11): every notice a window showed, newest first,
 * at most `HISTORY_LIMIT`, in memory only (gone at quit). A notice that faded
 * by its timer stays unseen until the list is opened; one closed by hand or by
 * its button was read where it stood.
 *
 * While a game runs (Step 16.15) a background notice (one with a `kind`) is
 * not shown: it goes to the history unread and, when the last game closes,
 * into one "while you played" summary. An error is never held.
 *
 * No React, no Tauri: `scripts/notice-log.test.mjs` imports this file.
 */

export type NoticeTone = "success" | "error" | "info";

/** What a background notice reports. Only notices with a kind wait while a game runs. */
export type NoticeKind = "download" | "install" | "backup" | "rule" | "other";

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
  /** Set by background notices only (downloads, installs, backups, rules…). */
  kind?: NoticeKind | undefined;
  /** The game or rule it is about, for the summary's line. */
  subject?: string | undefined;
  /** Short points under the title (the summary). */
  lines?: readonly string[] | undefined;
  /** A number-ish tail after the message, set in the numeric face ("1 sa 12 dk"). */
  aside?: string | undefined;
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

/** Waits instead of showing: a game runs, it is a background notice, and not an error. */
export function holds(notice: Pick<Notice, "tone" | "kind">, playing: boolean): boolean {
  return playing && notice.kind !== undefined && notice.tone !== "error";
}

/** What waits for the summary: all it reads of a notice. */
export type HeldNotice = Pick<Notice, "kind" | "subject">;

/** At most this many notices wait; a quiet spell of days must not grow without end. */
export const HELD_LIMIT = 200;

/**
 * `notice` put after what waits. A subject already waiting under the same
 * kind adds nothing to the summary and is not kept again; past `limit` the
 * oldest falls off.
 */
export function hold(held: readonly HeldNotice[], notice: HeldNotice, limit = HELD_LIMIT): HeldNotice[] {
  const kind = notice.kind ?? "other";
  const known = notice.subject !== undefined && held.some((n) => (n.kind ?? "other") === kind && n.subject === notice.subject);
  if (known) return [...held];
  return [...held, { kind: notice.kind, subject: notice.subject }].slice(-limit);
}

export interface HeldGroup {
  kind: NoticeKind;
  count: number;
  /** Distinct, in the order they came. */
  subjects: string[];
}

const ORDER: readonly NoticeKind[] = ["download", "install", "backup", "rule", "other"];

/**
 * The summary's points: one per kind, in a fixed order, at most `max`. When
 * there are more kinds, the last point counts everything that did not fit.
 */
export function summarize(held: readonly Pick<Notice, "kind" | "subject">[], max = 3): HeldGroup[] {
  const groups: HeldGroup[] = [];
  for (const kind of ORDER) {
    const of = held.filter((n) => (n.kind ?? "other") === kind);
    if (of.length === 0) continue;
    const subjects = [...new Set(of.flatMap((n) => (n.subject ? [n.subject] : [])))];
    // The same game announced twice (seeding done, then left the engine) counts once.
    groups.push({ kind, count: subjects.length + of.filter((n) => !n.subject).length, subjects });
  }
  if (groups.length <= max) return groups;
  const rest = groups.slice(max - 1);
  return [...groups.slice(0, max - 1), { kind: "other", count: rest.reduce((sum, g) => sum + g.count, 0), subjects: [] }];
}
