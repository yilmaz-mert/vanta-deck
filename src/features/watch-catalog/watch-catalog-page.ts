/** The watch catalog's page: its tab, search, filters and order. Only the tab and the order are kept for the next start. */
import { create } from "zustand";
import { createJSONStorage, persist } from "zustand/middleware";
import { type MediaTab, TABS } from "@/lib/media-tabs";
import { ANY, type Narrow, SORTS, type WatchSort } from "./watch-catalog-view";

interface WatchCatalogPageState {
  tab: MediaTab;
  query: string;
  /** Each tab has its own: the genres of one are not those of another. */
  narrow: Partial<Record<MediaTab, Narrow>>;
  sort: WatchSort;
  setTab: (tab: MediaTab) => void;
  setQuery: (query: string) => void;
  setNarrow: (patch: Partial<Narrow>) => void;
  setSort: (sort: WatchSort) => void;
  /** The tab stays: it is where somebody is. */
  clear: () => void;
}

const isSort = (value: unknown): value is WatchSort => SORTS.some((s) => s === value);
const isTab = (value: unknown): value is MediaTab => TABS.some((t) => t === value);

export const useWatchCatalogPage = create<WatchCatalogPageState>()(
  persist(
    (set) => ({
      tab: "all",
      query: "",
      narrow: {},
      sort: "added",
      setTab: (tab) => set({ tab }),
      setQuery: (query) => set({ query }),
      setNarrow: (patch) => set((s) => ({ narrow: { ...s.narrow, [s.tab]: { ...(s.narrow[s.tab] ?? ANY), ...patch } } })),
      setSort: (sort) => set({ sort }),
      clear: () => set((s) => ({ query: "", narrow: { ...s.narrow, [s.tab]: ANY } })),
    }),
    {
      name: "vanta-deck:watch-catalog",
      version: 1,
      storage: createJSONStorage(() => localStorage),
      partialize: (s) => ({ tab: s.tab, sort: s.sort }),
      merge: (persisted, current) => {
        const kept = typeof persisted === "object" && persisted !== null ? persisted : {};
        const sort = "sort" in kept ? kept.sort : null;
        const tab = "tab" in kept ? kept.tab : null;
        return { ...current, tab: isTab(tab) ? tab : current.tab, sort: isSort(sort) ? sort : current.sort };
      },
    },
  ),
);
