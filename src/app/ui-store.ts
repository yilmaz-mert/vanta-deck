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

export type SettingsTab = "appearance" | "library" | "cloud" | "feeds" | "downloads" | "system";
export type CardDensity = "comfortable" | "compact";

export const CARD_DENSITY_LABELS: Record<CardDensity, string> = {
  comfortable: "Rahat",
  compact: "Kompakt",
};

interface Prefs {
  sidebarStartsCollapsed: boolean;
  cardDensity: CardDensity;
}

interface UiState {
  page: PageId;
  /** Library detail view; `null` shows the grid. Cleared by `navigate`. */
  detailGameId: string | null;
  sidebarCollapsed: boolean;
  paletteOpen: boolean;
  /** Not persisted: Settings reopens on the tab last used this session. */
  settingsTab: SettingsTab;
  prefs: Prefs;
  navigate: (page: PageId) => void;
  /** Opens a game's detail view in the library. */
  openGame: (id: string) => void;
  closeGame: () => void;
  /** Goes to Settings on the given tab. */
  openSettings: (tab: SettingsTab) => void;
  setSettingsTab: (tab: SettingsTab) => void;
  toggleSidebar: () => void;
  setPaletteOpen: (open: boolean) => void;
  togglePalette: () => void;
  setSidebarStartsCollapsed: (value: boolean) => void;
  setCardDensity: (density: CardDensity) => void;
}

const DEFAULT_PREFS: Prefs = { sidebarStartsCollapsed: false, cardDensity: "comfortable" };

function readPrefs(persisted: unknown): Prefs {
  if (typeof persisted !== "object" || persisted === null || !("prefs" in persisted)) return DEFAULT_PREFS;
  const prefs: unknown = persisted.prefs;
  if (typeof prefs !== "object" || prefs === null) return DEFAULT_PREFS;
  const rawDensity = "cardDensity" in prefs ? prefs.cardDensity : null;
  const cardDensity: CardDensity = rawDensity === "compact" || rawDensity === "comfortable" ? rawDensity : DEFAULT_PREFS.cardDensity;
  return {
    sidebarStartsCollapsed:
      "sidebarStartsCollapsed" in prefs && typeof prefs.sidebarStartsCollapsed === "boolean"
        ? prefs.sidebarStartsCollapsed
        : DEFAULT_PREFS.sidebarStartsCollapsed,
    cardDensity,
  };
}

export const useUiStore = create<UiState>()(
  persist(
    (set) => ({
      page: "overview",
      detailGameId: null,
      sidebarCollapsed: DEFAULT_PREFS.sidebarStartsCollapsed,
      paletteOpen: false,
      settingsTab: "appearance",
      prefs: DEFAULT_PREFS,
      navigate: (page) => set({ page, detailGameId: null }),
      openGame: (id) => set({ page: "library", detailGameId: id }),
      closeGame: () => set({ detailGameId: null }),
      openSettings: (settingsTab) => set({ page: "settings", detailGameId: null, settingsTab }),
      setSettingsTab: (settingsTab) => set({ settingsTab }),
      toggleSidebar: () => set((s) => ({ sidebarCollapsed: !s.sidebarCollapsed })),
      setPaletteOpen: (paletteOpen) => set({ paletteOpen }),
      togglePalette: () => set((s) => ({ paletteOpen: !s.paletteOpen })),
      setSidebarStartsCollapsed: (value) => set((s) => ({ prefs: { ...s.prefs, sidebarStartsCollapsed: value } })),
      setCardDensity: (cardDensity) => set((s) => ({ prefs: { ...s.prefs, cardDensity } })),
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
