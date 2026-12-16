/** The bulk add in progress: outlives the settings page, so leaving it loses neither the run nor its summary. */
import { create } from "zustand";
import { notify } from "@/app/notices";
import { getT } from "@/i18n";
import { errorMessage, ipc } from "@/lib/tauri";
import { addAll, type BulkResult, parseAddresses } from "./bulk-add";

interface BulkState {
  text: string;
  /** Which address is being added (from 1). */
  running: { index: number; total: number } | null;
  result: BulkResult | null;
  /** Typing starts something new: the last run's summary goes. */
  setText: (text: string) => void;
  dismiss: () => void;
  start: () => Promise<void>;
}

export const useBulkAdd = create<BulkState>()((set, get) => ({
  text: "",
  running: null,
  result: null,
  setText: (text) => set({ text, result: null }),
  dismiss: () => set({ result: null }),
  start: async () => {
    const urls = parseAddresses(get().text);
    if (get().running || urls.length === 0) return;
    set({ running: { index: 1, total: urls.length }, result: null });
    const result = await addAll(urls, ipc.catalog.addSource, errorMessage, (i) => set({ running: { index: i + 1, total: urls.length } }));
    // What failed stays in the field, ready to be corrected or tried again.
    set({ running: null, result, text: result.failed.map((f) => f.url).join("\n") });
    const s = getT().catalog.settings;
    notify({ tone: result.added > 0 ? "success" : "error", title: s.bulkDone(result.added, result.failed.length) });
  },
}));
