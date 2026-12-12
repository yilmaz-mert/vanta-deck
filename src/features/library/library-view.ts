/**
 * Library page view state: search, sort (persisted) and the add dialog.
 * (The scan preview is app-wide — `requestScan` in `@/app/library` — because
 * other pages start scans.)
 */
import { create } from "zustand";
import { createJSONStorage, persist } from "zustand/middleware";
import { type LibrarySort, SORT_LABELS } from "@/app/library";

interface LibraryViewState {
  query: string;
  sort: LibrarySort;
  addOpen: boolean;
  setQuery: (query: string) => void;
  setSort: (sort: LibrarySort) => void;
  setAddOpen: (open: boolean) => void;
}

function isSort(value: unknown): value is LibrarySort {
  return typeof value === "string" && value in SORT_LABELS;
}

export const useLibraryView = create<LibraryViewState>()(
  persist(
    (set) => ({
      query: "",
      sort: "recent",
      addOpen: false,
      setQuery: (query) => set({ query }),
      setSort: (sort) => set({ sort }),
      setAddOpen: (addOpen) => set({ addOpen }),
    }),
    {
      name: "vanta-deck:library-view",
      version: 1,
      storage: createJSONStorage(() => localStorage),
      partialize: (s) => ({ sort: s.sort }),
      merge: (persisted, current) => {
        const sort = typeof persisted === "object" && persisted !== null && "sort" in persisted ? persisted.sort : null;
        return { ...current, sort: isSort(sort) ? sort : current.sort };
      },
    },
  ),
);
