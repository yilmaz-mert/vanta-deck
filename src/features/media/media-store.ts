/** The films' page: search, kind, time and order. Only the order and "without the seen ones" are kept. */
import { create } from "zustand";
import { createJSONStorage, persist } from "zustand/middleware";
import { type Filter, type MediaSort, SORTS } from "./media-view";

interface MediaViewState extends Filter {
  set: (patch: Partial<Filter>) => void;
  clear: () => void;
}

const OPEN = { query: "", kind: "all", time: 0, unseen: false } as const;
const isSort = (value: unknown): value is MediaSort => SORTS.some((s) => s === value);

export const useMediaView = create<MediaViewState>()(
  persist(
    (set) => ({
      ...OPEN,
      sort: "added",
      set: (patch) => set(patch),
      clear: () => set(OPEN),
    }),
    {
      name: "vanta-deck:media-view",
      version: 1,
      storage: createJSONStorage(() => localStorage),
      partialize: (s) => ({ sort: s.sort, unseen: s.unseen }),
      merge: (persisted, current) => {
        const kept = typeof persisted === "object" && persisted !== null ? persisted : {};
        const sort = "sort" in kept ? kept.sort : null;
        return { ...current, sort: isSort(sort) ? sort : current.sort, unseen: "unseen" in kept && kept.unseen === true };
      },
    },
  ),
);
