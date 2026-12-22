/**
 * What the catalog page shows: the words in the search field, the sources
 * picked, the order and the page. Kept here and not in the page, so coming
 * back finds it as it was left; not saved: after deep sleep, and in the next
 * run, it starts anew, like the library's search.
 *
 * No Tauri and no React import: `scripts/catalog-view.test.mjs` imports this file.
 */
import { create } from "zustand";
import { type CatalogFilter, changeFilter, DEFAULT_FILTER } from "./catalog-view.ts";

interface CatalogPageState {
  /** As typed; `filter.text` follows once the typing pauses. */
  text: string;
  filter: CatalogFilter;
  setText: (text: string) => void;
  /** Any change but the page itself: starts again at page 1. */
  change: (change: Partial<Omit<CatalogFilter, "page">>) => void;
  /** The typing paused: searches for it, if it is not what is shown already. */
  search: () => void;
  goTo: (page: number) => void;
}

const FRESH = { text: "", filter: DEFAULT_FILTER };

export const useCatalogPage = create<CatalogPageState>()((set) => ({
  ...FRESH,
  setText: (text) => set({ text }),
  change: (change) => set((s) => ({ filter: changeFilter(s.filter, change) })),
  search: () => set((s) => (s.filter.text === s.text.trim() ? s : { filter: changeFilter(s.filter, { text: s.text.trim() }) })),
  goTo: (page) => set((s) => ({ filter: { ...s.filter, page } })),
}));

/** Every source, nothing searched, the newest first: what a list of the newest leads to. */
export function startAtNewest(): void {
  useCatalogPage.setState(FRESH);
}
