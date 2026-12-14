import { create } from "zustand";
import { notify } from "@/app/notices";
import { errorMessage, type IndexerCaps, type IndexerResult, type IndexerSettings, ipc } from "@/lib/tauri";

interface IndexerState {
  settings: IndexerSettings | null;
  keyStored: boolean | null;
  /** From the last successful "Bağlantıyı dene" (category names); not saved. */
  caps: IndexerCaps | null;
  query: string;
  /** `null` = the saved categories. */
  category: number | null;
  results: IndexerResult[] | null;
  searching: boolean;
  searchError: string | null;
  showHidden: boolean;

  /** Reads the settings and key status (once per mount of a section that needs them). */
  load: () => Promise<void>;
  saveSettings: (settings: IndexerSettings) => Promise<boolean>;
  refreshKey: () => Promise<void>;
  /** `t=caps` on the saved address; returns the error message, or null. */
  test: () => Promise<string | null>;
  setQuery: (query: string) => void;
  setCategory: (category: number | null) => void;
  setShowHidden: (show: boolean) => void;
  search: () => Promise<void>;
}

export const useIndexer = create<IndexerState>()((set, get) => ({
  settings: null,
  keyStored: null,
  caps: null,
  query: "",
  category: null,
  results: null,
  searching: false,
  searchError: null,
  showHidden: false,

  load: async () => {
    try {
      const [settings, keyStored] = await Promise.all([ipc.indexer.settings(), ipc.indexer.keyStatus()]);
      set({ settings, keyStored });
    } catch (e) {
      notify({ tone: "error", title: "İndeksleyici ayarları okunamadı", message: errorMessage(e) });
    }
  },

  saveSettings: async (input) => {
    try {
      const settings = await ipc.indexer.setSettings(input);
      const addressChanged = settings.baseUrl !== get().settings?.baseUrl;
      set(addressChanged ? { settings, caps: null, results: null, category: null } : { settings });
      return true;
    } catch (e) {
      notify({ tone: "error", title: "İndeksleyici ayarı kaydedilemedi", message: errorMessage(e) });
      return false;
    }
  },

  refreshKey: async () => {
    try {
      set({ keyStored: await ipc.indexer.keyStatus() });
    } catch (e) {
      notify({ tone: "error", title: "Anahtar durumu okunamadı", message: errorMessage(e) });
    }
  },

  test: async () => {
    try {
      set({ caps: await ipc.indexer.test() });
      return null;
    } catch (e) {
      return errorMessage(e);
    }
  },

  setQuery: (query) => set({ query }),
  setCategory: (category) => set({ category }),
  setShowHidden: (showHidden) => set({ showHidden }),

  search: async () => {
    const { query, category, searching } = get();
    if (searching || query.trim() === "") return;
    set({ searching: true, searchError: null });
    try {
      set({ results: await ipc.indexer.search(query.trim(), category), showHidden: false });
    } catch (e) {
      set({ searchError: errorMessage(e) });
    } finally {
      set({ searching: false });
    }
  },
}));

/** Address and key are both there. */
export function isConfigured(settings: IndexerSettings | null, keyStored: boolean | null): boolean {
  return settings?.baseUrl != null && keyStored === true;
}

export function categoryName(caps: IndexerCaps | null, id: number): string {
  return caps?.categories.find((c) => c.id === id)?.name ?? `Kategori ${id}`;
}
