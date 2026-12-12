/**
 * App-wide UI state for the main window: current page, sidebar, palette and
 * persisted preferences. Read with selectors (`useUiStore((s) => s.page)`).
 *
 * Only `prefs` is persisted (localStorage, versioned). The live
 * `sidebarCollapsed` starts from `prefs.sidebarStartsCollapsed` on launch.
 */
import { create } from "zustand";
import { createJSONStorage, persist } from "zustand/middleware";
import type { PageId } from "./navigation";

interface Prefs {
  sidebarStartsCollapsed: boolean;
}

interface UiState {
  page: PageId;
  /** Library detail view; `null` shows the grid. Cleared by `navigate`. */
  detailGameId: string | null;
  sidebarCollapsed: boolean;
  paletteOpen: boolean;
  prefs: Prefs;
  navigate: (page: PageId) => void;
  /** Opens a game's detail view in the library. */
  openGame: (id: string) => void;
  closeGame: () => void;
  toggleSidebar: () => void;
  setPaletteOpen: (open: boolean) => void;
  togglePalette: () => void;
  setSidebarStartsCollapsed: (value: boolean) => void;
}

const DEFAULT_PREFS: Prefs = { sidebarStartsCollapsed: false };

function readPrefs(persisted: unknown): Prefs {
  if (typeof persisted !== "object" || persisted === null || !("prefs" in persisted)) return DEFAULT_PREFS;
  const prefs: unknown = persisted.prefs;
  if (typeof prefs !== "object" || prefs === null) return DEFAULT_PREFS;
  return {
    sidebarStartsCollapsed:
      "sidebarStartsCollapsed" in prefs && typeof prefs.sidebarStartsCollapsed === "boolean"
        ? prefs.sidebarStartsCollapsed
        : DEFAULT_PREFS.sidebarStartsCollapsed,
  };
}

export const useUiStore = create<UiState>()(
  persist(
    (set) => ({
      page: "overview",
      detailGameId: null,
      sidebarCollapsed: DEFAULT_PREFS.sidebarStartsCollapsed,
      paletteOpen: false,
      prefs: DEFAULT_PREFS,
      navigate: (page) => set({ page, detailGameId: null }),
      openGame: (id) => set({ page: "library", detailGameId: id }),
      closeGame: () => set({ detailGameId: null }),
      toggleSidebar: () => set((s) => ({ sidebarCollapsed: !s.sidebarCollapsed })),
      setPaletteOpen: (paletteOpen) => set({ paletteOpen }),
      togglePalette: () => set((s) => ({ paletteOpen: !s.paletteOpen })),
      setSidebarStartsCollapsed: (value) => set((s) => ({ prefs: { ...s.prefs, sidebarStartsCollapsed: value } })),
    }),
    {
      name: "vanta-deck:ui",
      version: 1,
      storage: createJSONStorage(() => localStorage),
      partialize: (s) => ({ prefs: s.prefs }),
      merge: (persisted, current) => {
        const prefs = readPrefs(persisted);
        return { ...current, prefs, sidebarCollapsed: prefs.sidebarStartsCollapsed };
      },
    },
  ),
);
