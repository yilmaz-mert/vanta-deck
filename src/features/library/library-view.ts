/**
 * Library page view state: search, sort (persisted), the store menu (not
 * persisted: a new session shows every game) and the add dialog.
 * (The scan preview is app-wide — `requestScan` in `@/app/library` — because
 * other pages start scans.)
 */
import { create } from "zustand";
import { createJSONStorage, persist } from "zustand/middleware";
import { LIBRARY_SORTS, type LibrarySort } from "@/app/library";
import { useUiStore } from "@/app/ui-store";
import type { StoreFilter } from "@/lib/stores";

interface LibraryViewState {
  query: string;
  sort: LibrarySort;
  store: StoreFilter;
  addOpen: boolean;
  setQuery: (query: string) => void;
  setSort: (sort: LibrarySort) => void;
  setStore: (store: StoreFilter) => void;
  setAddOpen: (open: boolean) => void;
}

function isSort(value: unknown): value is LibrarySort {
  return LIBRARY_SORTS.some((s) => s === value);
}

export const useLibraryView = create<LibraryViewState>()(
  persist(
    (set) => ({
      query: "",
      sort: "recent",
      store: "all",
      addOpen: false,
      setQuery: (query) => set({ query }),
      setSort: (sort) => set({ sort }),
      setStore: (store) => set({ store }),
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

/** Goes to the library and opens its "add a game" dialog. */
export function openAddGame(): void {
  useUiStore.getState().navigate("library");
  useLibraryView.getState().setAddOpen(true);
}
