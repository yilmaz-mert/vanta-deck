/**
 * What `main`'s page leaves when it goes to deep sleep, and how the next page
 * reads it back (`window.__VANTA_WOKE__`, handed over by Rust unread).
 *
 * Only plain data: a notice's button is a function, so it does not survive;
 * the notice comes back without it.
 *
 * No React, no Tauri: `scripts/woke.test.mjs` imports this file.
 */
import { type ExtrasDrafts, readDrafts } from "./extras-draft.ts";
import type { PastNotice } from "./notice-log";

export interface Woke {
  page: string;
  /** The game whose page was open; `null`: the library's grid (or another page). */
  detailGameId: string | null;
  /** The same for a film or a series. */
  detailTitleId: string | null;
  history: PastNotice[];
  /** Launch arguments (and a note that could not be saved) typed and not stored. */
  drafts: ExtrasDrafts;
}

const TONES = new Set(["success", "error", "info"]);
const KINDS = new Set(["download", "install", "backup", "rule", "other"]);

/** What to leave: the history without the buttons (functions do not cross). */
export function leave({ page, detailGameId, detailTitleId }: Pick<Woke, "page" | "detailGameId" | "detailTitleId">, history: readonly PastNotice[], drafts: ExtrasDrafts): Woke {
  return { page, detailGameId, detailTitleId, history: history.map(({ action: _action, ...rest }) => rest), drafts };
}

const text = (v: unknown): v is string => typeof v === "string";
const optionalText = (v: unknown): boolean => v === undefined || text(v);

function readNotice(value: unknown): PastNotice | null {
  if (typeof value !== "object" || value === null) return null;
  const n = value as Record<string, unknown>;
  const ok =
    typeof n.id === "number" &&
    Number.isFinite(n.id) &&
    text(n.tone) &&
    TONES.has(n.tone) &&
    text(n.title) &&
    optionalText(n.message) &&
    (n.kind === undefined || (text(n.kind) && KINDS.has(n.kind))) &&
    optionalText(n.subject) &&
    optionalText(n.aside) &&
    (n.lines === undefined || (Array.isArray(n.lines) && n.lines.every(text))) &&
    typeof n.at === "number" &&
    typeof n.seen === "boolean";
  if (!ok) return null;
  return {
    id: n.id as number,
    tone: n.tone as PastNotice["tone"],
    title: n.title as string,
    message: n.message as string | undefined,
    kind: n.kind as PastNotice["kind"],
    subject: n.subject as string | undefined,
    aside: n.aside as string | undefined,
    lines: n.lines as string[] | undefined,
    at: n.at as number,
    seen: n.seen as boolean,
  };
}

/**
 * What the page before left, or `null` (none slept, or it is not readable).
 * `pages`: the page ids there are; an unknown one is dropped, a notice that
 * does not read is left out.
 */
export function readWoke(value: unknown, pages: readonly string[]): Woke | null {
  if (typeof value !== "object" || value === null) return null;
  const w = value as Record<string, unknown>;
  if (!text(w.page) || !pages.includes(w.page)) return null;
  const detailGameId = text(w.detailGameId) ? w.detailGameId : null;
  const detailTitleId = text(w.detailTitleId) ? w.detailTitleId : null;
  const history = Array.isArray(w.history) ? w.history.map(readNotice).filter((n): n is PastNotice => n !== null) : [];
  return { page: w.page, detailGameId, detailTitleId, history, drafts: readDrafts(w.drafts) };
}
