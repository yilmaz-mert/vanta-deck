/**
 * Transient notices (toasts) for one window. Any code may `notify(…)`; each
 * window root renders `useNotices` with `<NoticeStack />`. Every notice fades
 * on its own (errors last longest) or can be dismissed; at most three show.
 * Its time stands still while it is pointed at, focused or the window hidden.
 *
 * Every notice also lands in `history` (`notice-log.ts`): the main window's
 * title bar lists the ones that faded unread (`features/shell/NoticeHistory`).
 *
 * While a game runs (`app/play-quiet.ts` calls `holdNotices`), a background
 * notice is not shown; it waits in the history and `releaseNotices` turns
 * what waited into one summary.
 */
import { create } from "zustand";
import { hold, type HeldNotice, holds, type Notice, type PastNotice, remember, seenAll, seenOne } from "./notice-log";

export type { HeldGroup, HeldNotice, Notice, NoticeAction, NoticeKind, NoticeTone, PastNotice } from "./notice-log";
export { HISTORY_LIMIT, summarize } from "./notice-log";

interface NoticeState {
  notices: Notice[];
  history: PastNotice[];
  /** Closed by hand or by its button: read where it stood. */
  dismiss: (id: number) => void;
  markAllSeen: () => void;
  clearHistory: () => void;
  /** Bumped to ask the title bar to open the history (the summary's "See all"). */
  historyAsked: number;
  askHistory: () => void;
}

const MAX_VISIBLE = 3;
const AUTO_DISMISS_MS: Record<Notice["tone"], number> = { success: 3500, info: 4500, error: 9000 };
/** A notice with a button stays long enough to reach it. */
const WITH_ACTION_MS = 8000;
/** The "while you played" summary: read once after a session. */
const SUMMARY_MS = 12000;

let nextId = 1;
let holding = false;
/** Only what the summary reads, and a bounded amount of it (`hold`). */
let held: HeldNotice[] = [];

export const useNotices = create<NoticeState>()((set) => ({
  notices: [],
  history: [],
  dismiss: (id) => {
    stop(id);
    timers.delete(id);
    set((s) => ({ notices: s.notices.filter((n) => n.id !== id), history: seenOne(s.history, id) }));
  },
  markAllSeen: () => set((s) => ({ history: seenAll(s.history) })),
  clearHistory: () => set({ history: [] }),
  historyAsked: 0,
  askHistory: () => set((s) => ({ historyAsked: s.historyAsked + 1 })),
}));

/** Faded by its timer: stays unseen in the history. */
function expire(id: number): void {
  timers.delete(id);
  useNotices.setState((s) => ({ notices: s.notices.filter((n) => n.id !== id) }));
}

// ── Timers that wait while the notice is being read (WCAG 2.2.1) ──────────
// A notice's time does not run while the pointer is over it, while it holds
// the keyboard focus, or while the window is hidden; it goes on with what
// was left. `NoticeStack` marks each notice with `data-notice`.

interface Timer {
  /** Time still to run, as of `since`. */
  left: number;
  since: number;
  handle: number | undefined;
}

const timers = new Map<number, Timer>();
let pointed: number | null = null;
let focused: number | null = null;

const waits = (id: number) => document.hidden || pointed === id || focused === id;

function stop(id: number): void {
  const timer = timers.get(id);
  if (timer?.handle === undefined) return;
  window.clearTimeout(timer.handle);
  timer.handle = undefined;
  timer.left = Math.max(0, timer.left - (Date.now() - timer.since));
}

function sync(id: number): void {
  const timer = timers.get(id);
  if (!timer) return;
  if (waits(id)) stop(id);
  else if (timer.handle === undefined) {
    timer.since = Date.now();
    timer.handle = window.setTimeout(() => expire(id), timer.left);
  }
}

/** Which notice an event's element belongs to. */
function noticeOf(target: EventTarget | null): number | null {
  const el = target instanceof Element ? target.closest<HTMLElement>("[data-notice]") : null;
  return el ? Number(el.dataset.notice) : null;
}

function move(to: number | null, which: "pointed" | "focused"): void {
  const from = which === "pointed" ? pointed : focused;
  if (from === to) return;
  if (which === "pointed") pointed = to;
  else focused = to;
  if (from !== null) sync(from);
  if (to !== null) sync(to);
}

if (typeof document !== "undefined") {
  document.addEventListener("pointerover", (e) => move(noticeOf(e.target), "pointed"));
  document.addEventListener("pointerout", (e) => {
    if (e.relatedTarget === null) move(null, "pointed");
  });
  document.addEventListener("focusin", (e) => move(noticeOf(e.target), "focused"));
  document.addEventListener("focusout", (e) => move(noticeOf(e.relatedTarget), "focused"));
  document.addEventListener("visibilitychange", () => {
    for (const id of timers.keys()) sync(id);
  });
}

function show(notice: Notice, ms: number): void {
  useNotices.setState((s) => ({ notices: [...s.notices, notice].slice(-MAX_VISIBLE) }));
  timers.set(notice.id, { left: ms, since: Date.now(), handle: undefined });
  sync(notice.id);
}

export function notify(notice: Omit<Notice, "id">): void {
  const id = nextId++;
  useNotices.setState((s) => ({ history: remember(s.history, { ...notice, id }, Date.now()) }));
  if (holds(notice, holding)) {
    held = hold(held, notice);
    return;
  }
  show({ ...notice, id }, notice.action ? Math.max(WITH_ACTION_MS, AUTO_DISMISS_MS[notice.tone]) : AUTO_DISMISS_MS[notice.tone]);
}

/** A game started: background notices wait from now on. */
export function holdNotices(): void {
  holding = true;
}

/**
 * The last game closed: stop holding and hand back what waited (oldest
 * first). The caller turns it into the summary with `showSummary`.
 */
export function releaseNotices(): HeldNotice[] {
  holding = false;
  const out = held;
  held = [];
  return out;
}

/**
 * The history a page before this one had (deep sleep, `app/deep-sleep.ts`):
 * before anything is shown, so new notices go on top and never take its ids.
 */
export function restoreHistory(history: PastNotice[]): void {
  nextId = Math.max(nextId, ...history.map((n) => n.id + 1));
  useNotices.setState({ history });
}

/** Into the history, unread, without being shown: a summary says it (deep sleep's "while you were away"). */
export function keepUnseen(notice: Omit<Notice, "id">): void {
  const id = nextId++;
  useNotices.setState((s) => ({ history: remember(s.history, { ...notice, id }, Date.now()) }));
}

/** The summary is not kept in the history: what it sums up already is. */
export function showSummary(notice: Omit<Notice, "id">): void {
  show({ ...notice, id: nextId++ }, SUMMARY_MS);
}
