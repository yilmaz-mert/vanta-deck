/**
 * What the watch catalog lists, and how its one source stands: the user's own
 * program, which Rust fetches and runs (`docs/watch-source.md`). Until that is
 * connected the list is empty and its page says so. Nothing is asked before
 * the page is opened for the first time.
 */
import { create } from "zustand";
import { getT } from "@/i18n";
import { errorMessage, events, ipc, type WatchEntry, type WatchSourceState } from "@/lib/tauri";
import { notify } from "./notices";

interface WatchCatalogStore {
  /** `null`: not asked yet. */
  entries: readonly WatchEntry[] | null;
  source: WatchSourceState | null;
  /** Why the list could not be read, while there is none. */
  failure: string | null;
  /** Bumps when the list may be another one: an entry's page asks again. */
  revision: number;
  refreshing: boolean;
}

export const useWatchCatalog = create<WatchCatalogStore>()(() => ({ entries: null, source: null, failure: null, revision: 0, refreshing: false }));

let asked = 0;
async function read(state: () => Promise<WatchSourceState>): Promise<void> {
  const mine = ++asked;
  try {
    const [source, entries] = await Promise.all([state(), ipc.watchCatalog.list()]);
    if (mine === asked) useWatchCatalog.setState((s) => ({ source, entries, failure: null, revision: s.revision + 1 }));
  } catch (e) {
    // A list that was read stays when it cannot be read again.
    if (mine === asked) useWatchCatalog.setState((s) => ({ failure: s.entries === null ? errorMessage(e) : null }));
  }
}

let listening = false;

/** The page is open: reads the list, and the first reading of the source may begin. */
export function openWatchCatalog(): void {
  if (!listening) {
    listening = true;
    void events.onWatchCatalogChanged(() => void read(ipc.watchCatalog.state));
    void events.onWatchCatalogTool((step) => {
      // Its end comes with the whole state (`watch-catalog-changed`).
      if (step !== null) useWatchCatalog.setState((s) => (s.source === null ? s : { source: { ...s.source, step } }));
    });
    void events.onWatchCatalogCover(({ id, coverPath }) =>
      useWatchCatalog.setState((s) => (s.entries === null ? s : { entries: s.entries.map((e) => (e.id === id ? { ...e, coverPath, coverWaits: false } : e)) })),
    );
  }
  void read(ipc.watchCatalog.open);
}

/** Reads the source now and says how it went. A failure stands on the page (`lastError`). */
export async function refreshWatchCatalog(): Promise<void> {
  if (useWatchCatalog.getState().refreshing) return;
  useWatchCatalog.setState({ refreshing: true });
  const n = getT().watchCatalog.notices;
  try {
    const { failed, added } = await ipc.watchCatalog.refresh();
    await read(ipc.watchCatalog.state);
    if (!failed) notify({ tone: "success", title: n.refreshed, message: added > 0 ? n.added(added) : n.nothingNew });
  } catch (e) {
    notify({ tone: "error", title: n.refreshFailed, message: errorMessage(e) });
  } finally {
    useWatchCatalog.setState({ refreshing: false });
  }
}

/** Opens the download window for an entry, a season or an episode of it. */
export function downloadEntry(id: string, season: number | null = null, episode: number | null = null): void {
  ipc.watchCatalog.download(id, season, episode).catch((e: unknown) => notify({ tone: "error", title: getT().watchCatalog.notices.sendFailed, message: errorMessage(e) }));
}

/** Rust takes at most so many at once. */
const MAX_COVERS = 60;
const onScreen = new Set<string>();
let timer: number | undefined;

/** A card without its cover is on screen; the returned function says that it is not any more. */
export function wantCover(id: string): () => void {
  onScreen.add(id);
  window.clearTimeout(timer);
  // The cards of one screen ask together.
  timer = window.setTimeout(() => {
    // One that does not come leaves the plate; the next visit asks again.
    if (onScreen.size > 0) ipc.watchCatalog.covers([...onScreen].slice(-MAX_COVERS)).catch(() => {});
  }, 60);
  return () => void onScreen.delete(id);
}
