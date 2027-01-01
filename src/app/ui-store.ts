/**
 * App-wide UI state for the main window: current page, sidebar, palette,
 * the Settings window and persisted preferences. Read with selectors (`useUiStore((s) => s.page)`).
 *
 * Only `prefs` is persisted (localStorage, versioned). The live
 * `sidebarCollapsed` starts from `prefs.sidebarStartsCollapsed` on launch.
 */
import { create } from "zustand";
import { createJSONStorage, persist } from "zustand/middleware";
import type { PageId } from "./navigation";

export type SettingsTab = "appearance" | "library" | "cloud" | "catalog" | "downloads" | "player" | "services" | "dev" | "system";

interface Prefs {
  sidebarStartsCollapsed: boolean;
  /** The folder the last install put its game's folder in; proposed for the next one. */
  installRoot: string | null;
  /** The hardware page's cards show every value they have. */
  hardwareDetails: boolean;
  /** "Bitince kur" as last chosen in the download confirmation (Step 16.17); its boxes are the install window's too. */
  autoInstall: AutoInstallPrefs;
  /** "Bunu önerme": games the free-space card leaves out until brought back (Step 16.18). */
  freeSpaceHidden: string[];
  /** "Fırçalı menü" (Step 16.23): the selected row and the downloads' progress are brush strokes. Off: a flat pill. */
  brushMenu: boolean;
  /** How many Steam accounts Settings listed last, so that their place is kept until they are read. */
  steamAccountRows: number;
  /** The library's suggestion to complete the covers was closed: not made again. */
  coverLineClosed: boolean;
}

export interface AutoInstallPrefs {
  on: boolean;
  wipeSetup: boolean;
  sleepAfter: boolean;
  /** A desktop shortcut for the installed game. */
  shortcut: boolean;
}

interface UiState {
  page: PageId;
  /** Library detail view; `null` shows the grid. Cleared by `navigate`. */
  detailGameId: string | null;
  /** The film or series whose page is open; `null` shows the grid. Cleared by `navigate`. */
  detailTitleId: string | null;
  sidebarCollapsed: boolean;
  paletteOpen: boolean;
  /** Settings is a window over the current page, not a page. */
  settingsOpen: boolean;
  /** Not persisted: Settings reopens on the tab last used this session. */
  settingsTab: SettingsTab;
  /** The `data-setting` to scroll to when Settings opens; a new object each time. */
  settingsFocus: { id: string } | null;
  prefs: Prefs;
  /** Goes to a page; an open Settings window closes. */
  navigate: (page: PageId) => void;
  /** Opens a game's detail view in the library; an open Settings window closes. */
  openGame: (id: string) => void;
  closeGame: () => void;
  /** Opens the page of a film or a series; an open Settings window closes. */
  openTitle: (id: string) => void;
  closeTitle: () => void;
  /** Opens Settings over the current page, on the given tab or the last one used; `setting` scrolls to that `data-setting`. */
  openSettings: (tab?: SettingsTab, setting?: string) => void;
  closeSettings: () => void;
  setSettingsTab: (tab: SettingsTab) => void;
  toggleSidebar: () => void;
  setPaletteOpen: (open: boolean) => void;
  togglePalette: () => void;
  setSidebarStartsCollapsed: (value: boolean) => void;
  setInstallRoot: (folder: string) => void;
  setHardwareDetails: (on: boolean) => void;
  setAutoInstall: (patch: Partial<AutoInstallPrefs>) => void;
  hideFreeSpace: (gameId: string) => void;
  showFreeSpaceAgain: () => void;
  setBrushMenu: (on: boolean) => void;
  setSteamAccountRows: (rows: number) => void;
  closeCoverLine: () => void;
}

/** First time: off; when turned on, the setup files go once verified and the PC stays awake. */
const DEFAULT_AUTO_INSTALL: AutoInstallPrefs = { on: false, wipeSetup: true, sleepAfter: false, shortcut: false };

const DEFAULT_PREFS: Prefs = { sidebarStartsCollapsed: false, installRoot: null, hardwareDetails: false, autoInstall: DEFAULT_AUTO_INSTALL, freeSpaceHidden: [], brushMenu: true, steamAccountRows: 1, coverLineClosed: false };

function readAutoInstall(value: unknown): AutoInstallPrefs {
  if (typeof value !== "object" || value === null) return DEFAULT_AUTO_INSTALL;
  const flag = (v: unknown, fallback: boolean): boolean => (typeof v === "boolean" ? v : fallback);
  return {
    on: flag("on" in value ? value.on : null, DEFAULT_AUTO_INSTALL.on),
    wipeSetup: flag("wipeSetup" in value ? value.wipeSetup : null, DEFAULT_AUTO_INSTALL.wipeSetup),
    sleepAfter: flag("sleepAfter" in value ? value.sleepAfter : null, DEFAULT_AUTO_INSTALL.sleepAfter),
    shortcut: flag("shortcut" in value ? value.shortcut : null, DEFAULT_AUTO_INSTALL.shortcut),
  };
}

function readIds(value: unknown): string[] {
  return Array.isArray(value) ? value.filter((v): v is string => typeof v === "string" && v !== "") : [];
}

/** At least the one line that says there is none; far more than anyone has is a broken value. */
const readRows = (value: unknown): number => (typeof value === "number" && Number.isInteger(value) ? Math.min(Math.max(value, 1), 20) : DEFAULT_PREFS.steamAccountRows);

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
    autoInstall: readAutoInstall("autoInstall" in prefs ? prefs.autoInstall : null),
    freeSpaceHidden: readIds("freeSpaceHidden" in prefs ? prefs.freeSpaceHidden : null),
    brushMenu: !("brushMenu" in prefs && prefs.brushMenu === false),
    steamAccountRows: readRows("steamAccountRows" in prefs ? prefs.steamAccountRows : null),
    coverLineClosed: "coverLineClosed" in prefs && prefs.coverLineClosed === true,
  };
}

export const useUiStore = create<UiState>()(
  persist(
    (set) => ({
      page: "overview",
      detailGameId: null,
      detailTitleId: null,
      sidebarCollapsed: DEFAULT_PREFS.sidebarStartsCollapsed,
      paletteOpen: false,
      settingsOpen: false,
      settingsTab: "appearance",
      settingsFocus: null,
      prefs: DEFAULT_PREFS,
      navigate: (page) => set({ page, detailGameId: null, detailTitleId: null, settingsOpen: false }),
      openGame: (id) => set({ page: "library", detailGameId: id, detailTitleId: null, settingsOpen: false }),
      closeGame: () => set({ detailGameId: null }),
      openTitle: (id) => set({ page: "media", detailTitleId: id, detailGameId: null, settingsOpen: false }),
      closeTitle: () => set({ detailTitleId: null }),
      openSettings: (tab, setting) =>
        set((s) => ({ settingsOpen: true, settingsTab: tab ?? s.settingsTab, settingsFocus: setting === undefined ? null : { id: setting } })),
      closeSettings: () => set({ settingsOpen: false }),
      setSettingsTab: (settingsTab) => set({ settingsTab }),
      toggleSidebar: () => set((s) => ({ sidebarCollapsed: !s.sidebarCollapsed })),
      setPaletteOpen: (paletteOpen) => set({ paletteOpen }),
      togglePalette: () => set((s) => ({ paletteOpen: !s.paletteOpen })),
      setSidebarStartsCollapsed: (value) => set((s) => ({ prefs: { ...s.prefs, sidebarStartsCollapsed: value } })),
      setInstallRoot: (installRoot) => set((s) => ({ prefs: { ...s.prefs, installRoot } })),
      setHardwareDetails: (hardwareDetails) => set((s) => ({ prefs: { ...s.prefs, hardwareDetails } })),
      setAutoInstall: (patch) => set((s) => ({ prefs: { ...s.prefs, autoInstall: { ...s.prefs.autoInstall, ...patch } } })),
      hideFreeSpace: (gameId) =>
        set((s) => (s.prefs.freeSpaceHidden.includes(gameId) ? s : { prefs: { ...s.prefs, freeSpaceHidden: [...s.prefs.freeSpaceHidden, gameId] } })),
      showFreeSpaceAgain: () => set((s) => ({ prefs: { ...s.prefs, freeSpaceHidden: [] } })),
      setBrushMenu: (brushMenu) => set((s) => ({ prefs: { ...s.prefs, brushMenu } })),
      closeCoverLine: () => set((s) => ({ prefs: { ...s.prefs, coverLineClosed: true } })),
      setSteamAccountRows: (rows) => set((s) => (s.prefs.steamAccountRows === readRows(rows) ? s : { prefs: { ...s.prefs, steamAccountRows: readRows(rows) } })),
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
