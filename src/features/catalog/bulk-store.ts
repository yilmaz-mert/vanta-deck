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
  /** The suggested catalogs given, in turn; those the list marks off are added turned off. */
  addSuggested: (items: readonly { name: string; url: string; enabled: boolean }[]) => Promise<void>;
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
    // Added, but the switch-off failed: the address is in, so it is not "failed" and leaves the field.
    const stillOn: string[] = [];
    const add = async (url: string, first: boolean) => {
      const source = await ipc.catalog.addSource(url);
      if (!onlyFirstOn || first) return;
      try {
        await ipc.catalog.toggleSource(source.id, false);
      } catch {
        stillOn.push(source.name);
      }
    };
    const result = await addAll(urls, add, errorMessage, (i) => set({ running: { index: i + 1, total: urls.length } }));
    // What failed stays in the field, ready to be corrected or tried again.
    set({ running: null, result, text: result.failed.map((f) => f.url).join("\n") });
    const s = getT().catalog.settings;
    notify({ tone: result.added > 0 ? "success" : "error", title: s.bulkDone(result.added, result.failed.length) });
    if (stillOn.length > 0) notify({ tone: "error", title: s.bulkStillOn(stillOn.length), message: stillOn.join(", ") });
  },
  addSuggested: async (items) => {
    if (get().running || items.length === 0) return;
    const total = items.length;
    set({ running: { index: 1, total } });
    const of = new Map(items.map((i) => [i.url, i]));
    const stillOn: string[] = [];
    const add = async (url: string) => {
      const source = await ipc.catalog.addSource(url);
      if (of.get(url)?.enabled !== false) return;
      try {
        await ipc.catalog.toggleSource(source.id, false);
      } catch {
        stillOn.push(source.name);
      }
    };
    const result = await addAll([...of.keys()], add, errorMessage, (i) => set({ running: { index: i + 1, total } }));
    set({ running: null });
    const s = getT().catalog.settings;
    const failed = result.failed.map((f) => `${of.get(f.url)?.name ?? f.url}: ${f.message}`).join("\n");
    notify({ tone: result.added > 0 ? "success" : "error", title: s.bulkDone(result.added, result.failed.length), ...(failed ? { message: failed } : {}) });
    if (stillOn.length > 0) notify({ tone: "error", title: s.bulkStillOn(stillOn.length), message: stillOn.join(", ") });
  },
}));

// Told to the shell: the window does not go to sleep in the middle of it.
useBulkAdd.subscribe(({ running }, before) => {
  if ((running !== null) !== (before.running !== null)) useCatalog.setState({ adding: running !== null });
});
