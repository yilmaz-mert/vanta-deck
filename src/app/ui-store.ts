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

export type SettingsTab = "appearance" | "library" | "cloud" | "catalog" | "downloads" | "services" | "system";

interface Prefs {
  sidebarStartsCollapsed: boolean;
  /** The folder the last install put its game's folder in; proposed for the next one. */
  installRoot: string | null;
  /** The hardware page's cards show every value they have. */
  hardwareDetails: boolean;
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
  setInstallRoot: (folder: string) => void;
  setHardwareDetails: (on: boolean) => void;
}

const DEFAULT_PREFS: Prefs = { sidebarStartsCollapsed: false, installRoot: null, hardwareDetails: false };

/** Takes what it knows; a preference that no longer exists is left behind with the next save. */
function readPrefs(persisted: unknown): Prefs {
  if (typeof persisted !== "object" || persisted === null || !("prefs" in persisted)) return DEFAULT_PREFS;
  const prefs: unknown = persisted.prefs;
  if (typeof prefs !== "object" || prefs === null) return DEFAULT_PREFS;
  return {
    sidebarStartsCollapsed:
      "sidebarStartsCollapsed" in prefs && typeof prefs.sidebarStartsCollapsed === "boolean"
        ? prefs.sidebarStartsCollapsed
        : DEFAULT_PREFS.sidebarStartsCollapsed,
    installRoot: "installRoot" in prefs && typeof prefs.installRoot === "string" && prefs.installRoot !== "" ? prefs.installRoot : null,
    hardwareDetails: "hardwareDetails" in prefs && prefs.hardwareDetails === true,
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
      setInstallRoot: (installRoot) => set((s) => ({ prefs: { ...s.prefs, installRoot } })),
      setHardwareDetails: (hardwareDetails) => set((s) => ({ prefs: { ...s.prefs, hardwareDetails } })),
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
