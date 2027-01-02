/** The films' page: its tab, search, time and order. Only the tab, the order and "without the seen ones" are kept for the next start. */
import { create } from "zustand";
import { createJSONStorage, persist } from "zustand/middleware";
import { type Filter, type MediaSort, type MediaTab, SORTS, TABS, type TimeLimit } from "./media-view";

interface MediaViewState extends Omit<Filter, "time"> {
  tab: MediaTab;
  /** Each tab has its own: what fits into an evening is no question for an episode. */
  times: Partial<Record<MediaTab, TimeLimit>>;
  setTab: (tab: MediaTab) => void;
  setTime: (time: TimeLimit) => void;
  set: (patch: Partial<Pick<Filter, "query" | "sort" | "unseen">>) => void;
  /** The questions of every tab, shown on Hepsi; without them it is the tab from before again. */
  setAsks: (asks: boolean) => void;
  /** The tab stays: it is where somebody is, and hides nothing by surprise. */
  clear: () => void;
}

/** The tab that is seen. */
export const shownTab = ({ asks, tab }: Pick<MediaViewState, "asks" | "tab">): MediaTab => (asks ? "all" : tab);

const isSort = (value: unknown): value is MediaSort => SORTS.some((s) => s === value);
const isTab = (value: unknown): value is MediaTab => TABS.some((t) => t === value);

export const useMediaView = create<MediaViewState>()(
  persist(
    (set) => ({
      tab: "all",
      times: {},
      query: "",
      asks: false,
      unseen: false,
      sort: "added",
      setTab: (tab) => set({ tab, asks: false }),
      setTime: (time) => set((s) => ({ times: { ...s.times, [shownTab(s)]: time } })),
      set: (patch) => set(patch),
      setAsks: (asks) => set((s) => (asks ? { asks, query: "", times: { ...s.times, all: 0 } } : { asks })),
      clear: () => set((s) => ({ query: "", asks: false, unseen: false, times: { ...s.times, [shownTab(s)]: 0 } })),
    }),
    {
      name: "vanta-deck:media-view",
      version: 1,
      storage: createJSONStorage(() => localStorage),
      partialize: (s) => ({ tab: s.tab, sort: s.sort, unseen: s.unseen }),
      merge: (persisted, current) => {
        const kept = typeof persisted === "object" && persisted !== null ? persisted : {};
        const sort = "sort" in kept ? kept.sort : null;
        const tab = "tab" in kept ? kept.tab : null;
        return { ...current, tab: isTab(tab) ? tab : current.tab, sort: isSort(sort) ? sort : current.sort, unseen: "unseen" in kept && kept.unseen === true };
      },
    },
  ),
);
