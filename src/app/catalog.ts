/**
 * Game catalog state shared by the shell: the sources, the tool that reads
 * the main one, and the live subscription to `vanta://catalog-changed`. The entries themselves are
 * queried by the views that show them. Read with selectors.
 */
import { create } from "zustand";
import { getT } from "@/i18n";
import { type CatalogRefreshProgress, type CatalogSource, type CatalogToolState, errorMessage, events, ipc } from "@/lib/tauri";
import { notify } from "./notices";
import { useUiStore } from "./ui-store";

interface CatalogState {
  /** `null` until the first load that worked. */
  sources: CatalogSource[] | null;
  /** Loaded with the sources. */
  tool: CatalogToolState | null;
  /** Why the last load failed, while nothing is known about the sources. */
  loadError: string | null;
  /** Bumps on every `vanta://catalog-changed`: views that query on their own query again. */
  revision: number;
  refreshing: boolean;
  /** Which source the running refresh is at. */
  progress: CatalogRefreshProgress | null;
  /** New entries of a refresh that just ended well; the catalog page shows it for a moment. */
  added: number | null;
  /** Several catalogs are being added one after the other (`features/catalog/bulk-store.ts`). */
  adding: boolean;
  load: () => Promise<void>;
}

let latest = 0;

export const useCatalog = create<CatalogState>()((set) => ({
  sources: null,
  tool: null,
  loadError: null,
  revision: 0,
  refreshing: false,
  progress: null,
  added: null,
  adding: false,
  load: async () => {
    const request = ++latest;
    try {
      const [sources, tool] = await Promise.all([ipc.catalog.sources(), ipc.catalog.toolState()]);
      if (request === latest) set({ sources, tool, loadError: null });
    } catch (e) {
      // Not an empty list: that would read as "no sources added yet".
      if (request === latest) set((s) => ({ loadError: s.sources === null ? errorMessage(e) : null }));
    }
  },
}));

let initialized = false;
let timer: number | undefined;
let addedTimer: number | undefined;
/** How long the catalog page says how many games are new. */
const ADDED_SHOWN_MS = 2_800;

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
  void events.onCatalogTool((step) => {
    // It has ended: `catalog-changed` follows and brings the whole state at once. Alone, the end would
    // show the failure of the time before for a moment.
    if (step !== null) useCatalog.setState((s) => (s.tool === null ? s : { tool: { ...s.tool, step } }));
  });
  void events.onCatalogRefresh((progress) => {
    if (useCatalog.getState().refreshing) useCatalog.setState({ progress });
  });
}

/** The catalog's page is open: its first reading may begin. What comes of it arrives with the events. */
export async function openCatalogTool(): Promise<void> {
  try {
    await ipc.catalog.toolOpen();
  } catch (e) {
    // Nothing began; the page keeps what it knows.
    notify({ tone: "error", title: getT().catalog.notices.refreshFailed, message: errorMessage(e) });
  }
}

/** The user has seen that older catalogs were switched off. */
export async function dismissSwitchedOff(): Promise<void> {
  useCatalog.setState((s) => (s.tool === null ? s : { tool: { ...s.tool, switchedOff: 0 } }));
  try {
    await ipc.catalog.dismissSwitchedOff();
  } catch {
    // It is said once more the next time.
  }
}

/** The page says in place that its own source failed; only then is a notice too much. */
function saidOnPage(failed: number): boolean {
  const { sources, tool } = useCatalog.getState();
  const own = sources?.find((s) => s.id === tool?.sourceId);
  return failed === 1 && useUiStore.getState().page === "catalog" && own?.enabled === true && own.lastError !== null;
}

/** Asks Rust to refresh one source (or every enabled one) and says how it went. */
export async function refreshCatalog(sourceId: number | null = null): Promise<void> {
  if (useCatalog.getState().refreshing) return;
  window.clearTimeout(addedTimer);
  useCatalog.setState({ refreshing: true, progress: null, added: null });
  const t = getT().catalog.notices;
  try {
    const r = await ipc.catalog.refresh(sourceId);
    if (r.sources === 0) {
      notify({ tone: "info", title: t.noSources, message: t.noSourcesHint });
    } else if (r.failed > 0) {
      await useCatalog.getState().load();
      if (!saidOnPage(r.failed)) notify({ tone: "error", title: t.someFailed(r.failed), message: t.someFailedHint });
    } else {
      useCatalog.setState({ added: r.added });
      addedTimer = window.setTimeout(() => useCatalog.setState({ added: null }), ADDED_SHOWN_MS);
      // The catalog page says it in place.
      if (useUiStore.getState().page !== "catalog") {
        notify({ tone: "success", title: t.refreshed, message: t.refreshedDetail(r.updated, r.unchanged, r.added) });
      }
    }
  } catch (e) {
    notify({ tone: "error", title: t.refreshFailed, message: errorMessage(e) });
  } finally {
    useCatalog.setState({ refreshing: false, progress: null });
  }
}
