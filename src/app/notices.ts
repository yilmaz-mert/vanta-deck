/**
 * Transient notices (toasts) for one window. Any code may `notify(…)`; each
 * window root renders `useNotices` with `<NoticeStack />`. Every notice fades
 * on its own (errors last longest) or can be dismissed; at most three show.
 *
 * Every notice also lands in `history` (`notice-log.ts`): the main window's
 * title bar lists the ones that faded unread (`features/shell/NoticeHistory`).
 */
import { create } from "zustand";
import { type Notice, type PastNotice, remember, seenAll, seenOne } from "./notice-log";

export type { Notice, NoticeAction, NoticeTone, PastNotice } from "./notice-log";
export { HISTORY_LIMIT } from "./notice-log";

interface NoticeState {
  notices: Notice[];
  history: PastNotice[];
  /** Closed by hand or by its button: read where it stood. */
  dismiss: (id: number) => void;
  markAllSeen: () => void;
  clearHistory: () => void;
}

const MAX_VISIBLE = 3;
const AUTO_DISMISS_MS: Record<Notice["tone"], number> = { success: 3500, info: 4500, error: 9000 };
/** A notice with a button stays long enough to reach it. */
const WITH_ACTION_MS = 8000;

let nextId = 1;

export const useNotices = create<NoticeState>()((set) => ({
  notices: [],
  history: [],
  dismiss: (id) => set((s) => ({ notices: s.notices.filter((n) => n.id !== id), history: seenOne(s.history, id) })),
  markAllSeen: () => set((s) => ({ history: seenAll(s.history) })),
  clearHistory: () => set({ history: [] }),
}));

/** Faded by its timer: stays unseen in the history. */
function expire(id: number): void {
  useNotices.setState((s) => ({ notices: s.notices.filter((n) => n.id !== id) }));
}

export function notify(notice: Omit<Notice, "id">): void {
  const id = nextId++;
  useNotices.setState((s) => ({
    notices: [...s.notices, { ...notice, id }].slice(-MAX_VISIBLE),
    history: remember(s.history, { ...notice, id }, Date.now()),
  }));
  const ms = notice.action ? Math.max(WITH_ACTION_MS, AUTO_DISMISS_MS[notice.tone]) : AUTO_DISMISS_MS[notice.tone];
  window.setTimeout(() => expire(id), ms);
}
