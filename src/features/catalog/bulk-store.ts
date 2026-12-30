/** The bulk add in progress: outlives the settings page, so leaving it loses neither the run nor its summary. */
import { create } from "zustand";
import { useCatalog } from "@/app/catalog";
import { notify } from "@/app/notices";
import { getT } from "@/i18n";
import { errorMessage, ipc } from "@/lib/tauri";
import { addAll, type BulkResult, parseAddresses } from "./bulk-add";

interface BulkState {
  text: string;
  /** Only the first address that is added stays on; the rest are added turned off, for later. */
  onlyFirstOn: boolean;
  /** Which address is being added (from 1). */
  running: { index: number; total: number } | null;
  result: BulkResult | null;
  /** Typing starts something new: the last run's summary goes. */
  setText: (text: string) => void;
  setOnlyFirstOn: (on: boolean) => void;
  dismiss: () => void;
  start: () => Promise<void>;
  /** The suggested catalogs given, in turn, each turned off: the user turns on what they want. */
  addSuggested: (items: readonly { name: string; url: string }[]) => Promise<void>;
}

export const useBulkAdd = create<BulkState>()((set, get) => ({
  text: "",
  onlyFirstOn: false,
  running: null,
  result: null,
  setText: (text) => set({ text, result: null }),
  setOnlyFirstOn: (onlyFirstOn) => set({ onlyFirstOn }),
  dismiss: () => set({ result: null }),
  start: async () => {
    const urls = parseAddresses(get().text);
    if (get().running || urls.length === 0) return;
    set({ running: { index: 1, total: urls.length }, result: null });
    const onlyFirstOn = get().onlyFirstOn;
    const add = (url: string, first: boolean) => ipc.catalog.addSource(url, !onlyFirstOn || first);
    const result = await addAll(urls, add, errorMessage, (i) => set({ running: { index: i + 1, total: urls.length } }));
    // What failed stays in the field, ready to be corrected or tried again.
    set({ running: null, result, text: result.failed.map((f) => f.url).join("\n") });
    const s = getT().catalog.settings;
    notify({ tone: result.added > 0 ? "success" : "error", title: s.bulkDone(result.added, result.failed.length) });
  },
  addSuggested: async (items) => {
    if (get().running || items.length === 0) return;
    const total = items.length;
    set({ running: { index: 1, total } });
    const of = new Map(items.map((i) => [i.url, i]));
    const result = await addAll([...of.keys()], (url) => ipc.catalog.addSource(url, false), errorMessage, (i) => set({ running: { index: i + 1, total } }));
    set({ running: null });
    const s = getT().catalog.settings;
    const failed = result.failed.map((f) => `${of.get(f.url)?.name ?? f.url}: ${f.message}`).join("\n");
    notify({ tone: result.added > 0 ? "success" : "error", title: s.bulkDone(result.added, result.failed.length), ...(failed ? { message: failed } : {}) });
  },
}));

// Told to the shell: the window does not go to sleep in the middle of it.
useBulkAdd.subscribe(({ running }, before) => {
  if ((running !== null) !== (before.running !== null)) useCatalog.setState({ adding: running !== null });
});
