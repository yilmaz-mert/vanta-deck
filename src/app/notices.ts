/**
 * Transient notices (toasts) for one window. Any code may `notify(…)`; each
 * window root renders `useNotices` with `<NoticeStack />`. Every notice fades
 * on its own (errors last longest) or can be dismissed; at most three show.
 */
import { create } from "zustand";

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

interface NoticeState {
  notices: Notice[];
  dismiss: (id: number) => void;
}

const MAX_VISIBLE = 3;
const AUTO_DISMISS_MS: Record<NoticeTone, number> = { success: 3500, info: 4500, error: 9000 };
/** A notice with a button stays long enough to reach it. */
const WITH_ACTION_MS = 8000;

let nextId = 1;

export const useNotices = create<NoticeState>()((set) => ({
  notices: [],
  dismiss: (id) => set((s) => ({ notices: s.notices.filter((n) => n.id !== id) })),
}));

export function notify(notice: Omit<Notice, "id">): void {
  const id = nextId++;
  useNotices.setState((s) => ({ notices: [...s.notices, { ...notice, id }].slice(-MAX_VISIBLE) }));
  const ms = notice.action ? Math.max(WITH_ACTION_MS, AUTO_DISMISS_MS[notice.tone]) : AUTO_DISMISS_MS[notice.tone];
  window.setTimeout(() => useNotices.getState().dismiss(id), ms);
}
