/**
 * Game catalog state shared by the shell: the JSON sources, the live
 * subscription to `vanta://catalog-changed` and the Repack Oyunlar view
 * mode. The entries themselves are queried by the catalog view. Read with
 * selectors.
 */
import { create } from "zustand";
import { getT } from "@/i18n";
import { type CatalogSource, errorMessage, events, ipc } from "@/lib/tauri";
import { notify } from "./notices";

export type RepackMode = "catalog" | "rss";

interface CatalogState {
  /** `null` until the first load. */
  sources: CatalogSource[] | null;
  /** Bumps on every `vanta://catalog-changed`: views that query on their own query again. */
  revision: number;
  refreshing: boolean;
  /** The Repack Oyunlar view the user picked this session; `null` = choose from the sources. */
  mode: RepackMode | null;
  setMode: (mode: RepackMode) => void;
  load: () => Promise<void>;
}

let latest = 0;

export const useCatalog = create<CatalogState>()((set) => ({
  sources: null,
  revision: 0,
  refreshing: false,
  mode: null,
  setMode: (mode) => set({ mode }),
  load: async () => {
    const request = ++latest;
    try {
      const sources = await ipc.catalog.sources();
      if (request === latest) set({ sources });
    } catch {
      if (request === latest) set((s) => ({ sources: s.sources ?? [] }));
    }
  },
}));

let initialized = false;
let timer: number | undefined;

/** Idempotent: loads the sources and follows the Rust events. */
export function ensureCatalog(): void {
  if (initialized) return;
  initialized = true;
  void useCatalog.getState().load();
  void events.onCatalogChanged(() => {
    window.clearTimeout(timer);
    timer = window.setTimeout(() => {
      void useCatalog.getState().load();
      useCatalog.setState((s) => ({ revision: s.revision + 1 }));
    }, 150);
  });
}

/** Asks Rust to refresh one source (or every enabled one) and says how it went. */
export async function refreshCatalog(sourceId: number | null = null): Promise<void> {
  if (useCatalog.getState().refreshing) return;
  useCatalog.setState({ refreshing: true });
  const t = getT().catalog.notices;
  try {
    const r = await ipc.catalog.refresh(sourceId);
    if (r.sources === 0) {
      notify({ tone: "info", title: t.noSources, message: t.noSourcesHint });
    } else if (r.failed > 0) {
      notify({ tone: "error", title: t.someFailed(r.failed), message: t.someFailedHint });
    } else {
      notify({ tone: "success", title: t.refreshed, message: t.refreshedDetail(r.updated, r.unchanged) });
    }
  } catch (e) {
    notify({ tone: "error", title: t.refreshFailed, message: errorMessage(e) });
  } finally {
    useCatalog.setState({ refreshing: false });
  }
}
