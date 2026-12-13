/**
 * News feeds state shared by the shell: the sources (with unread counts) and
 * the live subscription to `vanta://feeds-changed`. The item list itself lives
 * in the Haberler page. Read with selectors.
 */
import { create } from "zustand";
import { errorMessage, events, type Feed, ipc } from "@/lib/tauri";
import { notify } from "./notices";

interface FeedsState {
  /** `null` until the first load. */
  feeds: Feed[] | null;
  /** Bumps on every `vanta://feeds-changed`: views that fetch on their own refetch on it. */
  revision: number;
  refreshing: boolean;
  load: () => Promise<void>;
}

let latest = 0;

export const useFeeds = create<FeedsState>()((set) => ({
  feeds: null,
  revision: 0,
  refreshing: false,
  load: async () => {
    const request = ++latest;
    try {
      const feeds = await ipc.feeds.list();
      if (request === latest) set({ feeds });
    } catch {
      if (request === latest) set((s) => ({ feeds: s.feeds ?? [] }));
    }
  },
}));

/** Unread items over all sources. */
export function totalUnread(feeds: readonly Feed[] | null): number {
  return feeds?.reduce((sum, f) => sum + f.unreadCount, 0) ?? 0;
}

let initialized = false;
let timer: number | undefined;

/** Idempotent: loads the sources and follows the Rust events. */
export function ensureFeeds(): void {
  if (initialized) return;
  initialized = true;
  void useFeeds.getState().load();
  void events.onFeedsChanged(() => {
    window.clearTimeout(timer);
    timer = window.setTimeout(() => {
      void useFeeds.getState().load();
      useFeeds.setState((s) => ({ revision: s.revision + 1 }));
    }, 150);
  });
}

/** Asks Rust to refresh every source and says how it went. */
export async function refreshFeeds(): Promise<void> {
  if (useFeeds.getState().refreshing) return;
  useFeeds.setState({ refreshing: true });
  try {
    const r = await ipc.feeds.refresh();
    if (r.feeds === 0) {
      notify({ tone: "info", title: "Henüz haber kaynağı yok", message: "Ayarlar > Haber Akışı'ndan bir adres ekle." });
    } else if (r.failed > 0) {
      notify({ tone: "error", title: `${r.failed} kaynak yenilenemedi`, message: "Ayrıntı Ayarlar > Haber Akışı'nda." });
    } else {
      notify({ tone: "success", title: "Haberler yenilendi", message: r.newItems > 0 ? `${r.newItems} yeni haber.` : "Yeni haber yok." });
    }
  } catch (e) {
    notify({ tone: "error", title: "Haberler yenilenemedi", message: errorMessage(e) });
  } finally {
    useFeeds.setState({ refreshing: false });
  }
}
