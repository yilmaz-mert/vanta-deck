/**
 * The watch catalog's page: its tab, search, filters, order and view. The tab, the order, the view of
 * each tab and when the page was last opened are kept for the next start.
 */
import { create } from "zustand";
import { createJSONStorage, persist } from "zustand/middleware";
import { type MediaTab, TABS } from "@/lib/media-tabs";
import { ANY, type Narrow, SORTS, VIEWS, type WatchSort, type WatchView } from "./watch-catalog-view";

interface WatchCatalogPageState {
  tab: MediaTab;
  query: string;
  /** Each tab has its own: the genres of one are not those of another. */
  narrow: Partial<Record<MediaTab, Narrow>>;
  sort: WatchSort;
  /** The list unless the tab was shown as a grid. */
  views: Partial<Record<MediaTab, WatchView>>;
  /** Unix seconds: when the page was opened before this visit. What came after it is new. */
  since: number | null;
  /** Unix seconds: the start of this visit, kept for the next one. */
  visited: number | null;
  setTab: (tab: MediaTab) => void;
  setQuery: (query: string) => void;
  setNarrow: (patch: Partial<Narrow>) => void;
  setSort: (sort: WatchSort) => void;
  setView: (view: WatchView) => void;
  /** The page was opened: the last visit becomes the line of what is new. */
  visit: (now: number) => void;
  /** The tab stays: it is where somebody is. */
  clear: () => void;
}

const isSort = (value: unknown): value is WatchSort => SORTS.some((s) => s === value);
const isTab = (value: unknown): value is MediaTab => TABS.some((t) => t === value);
const isView = (value: unknown): value is WatchView => VIEWS.some((v) => v === value);

/** A new visit begins when the page was left for longer than this; coming back from an entry's page is the same visit. */
const SAME_VISIT = 30 * 60;

export const useWatchCatalogPage = create<WatchCatalogPageState>()(
  persist(
    (set) => ({
      tab: "all",
      query: "",
      narrow: {},
      sort: "added",
      views: {},
      since: null,
      visited: null,
      setTab: (tab) => set({ tab }),
      setQuery: (query) => set({ query }),
      setNarrow: (patch) => set((s) => ({ narrow: { ...s.narrow, [s.tab]: { ...(s.narrow[s.tab] ?? ANY), ...patch } } })),
      setSort: (sort) => set({ sort }),
      setView: (view) => set((s) => ({ views: { ...s.views, [s.tab]: view } })),
      visit: (now) => set((s) => (s.visited !== null && now - s.visited < SAME_VISIT ? { visited: now } : { since: s.visited, visited: now })),
      clear: () => set((s) => ({ query: "", narrow: { ...s.narrow, [s.tab]: ANY } })),
    }),
    {
      name: "vanta-deck:watch-catalog",
      version: 2,
      storage: createJSONStorage(() => localStorage),
      partialize: (s) => ({ tab: s.tab, sort: s.sort, views: s.views, since: s.since, visited: s.visited }),
      merge: (persisted, current) => {
        const kept: Record<string, unknown> = typeof persisted === "object" && persisted !== null ? { ...persisted } : {};
        const views: Partial<Record<MediaTab, WatchView>> = {};
        if (typeof kept.views === "object" && kept.views !== null) {
          for (const [tab, view] of Object.entries(kept.views)) if (isTab(tab) && isView(view)) views[tab] = view;
        }
        const time = (v: unknown): number | null => (typeof v === "number" && Number.isFinite(v) ? v : null);
        return {
          ...current,
          tab: isTab(kept.tab) ? kept.tab : current.tab,
          sort: isSort(kept.sort) ? kept.sort : current.sort,
          views,
          since: time(kept.since),
          visited: time(kept.visited),
        };
      },
    },
  ),
);
