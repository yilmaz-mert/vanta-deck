/**
 * The storage tab's folder analysis: which drive is selected, what is shown
 * and a per-folder memory cache, so reopening the tab or going back to a
 * drive shows its folders at once. Lives outside the tab: a scan that
 * finishes after the user left still lands. Read with selectors.
 */
import { create } from "zustand";
import { useGameMove } from "@/app/game-move";
import { notify } from "@/app/notices";
import { useUninstall } from "@/app/uninstall";
import { getT } from "@/i18n";
import { errorMessage, events, type FolderScan, ipc, type StorageScanProgress } from "@/lib/tauri";
import { defaultDrive, driveKey } from "./folders";
import { loadDrives, loadGameStorage, useSystem } from "./system-store";

/** Analyses kept in memory (oldest forgotten first). */
const CACHE_LIMIT = 24;

interface FolderState {
  /** Mount (`C:\`) of the highlighted drive card. */
  selected: string | null;
  /** The analysis on screen. */
  scan: FolderScan | null;
  busy: boolean;
  progress: StorageScanProgress | null;
  /** Finished analyses by lower-cased path. */
  cache: Record<string, FolderScan>;
  /** Map or list (Step 16): kept while the app runs, the map first. */
  view: "map" | "list";
}

export const useFolders = create<FolderState>()(() => ({ selected: null, scan: null, busy: false, progress: null, cache: {}, view: "map" }));

const cacheKey = (path: string) => path.trim().replace(/\\+$/, "").toLowerCase();

let request = 0;
let listening = false;

function listen(): void {
  if (listening) return;
  listening = true;
  void events.onStorageScanProgress((progress) => useFolders.setState({ progress }));
}

/** The drive (mount) a path is on, among the known drives. */
function driveOf(path: string): string | null {
  const drives = useSystem.getState().drives ?? [];
  return drives.find((d) => driveKey(d.mount) === driveKey(path))?.mount ?? null;
}

/**
 * Shows the analysis of `path`: from memory when there is one (unless
 * `fresh`), else by scanning. A newer request replaces an older one.
 */
export function analyseFolder(path: string, { fresh = false }: { fresh?: boolean } = {}): void {
  listen();
  const id = ++request;
  const selected = driveOf(path) ?? useFolders.getState().selected;
  const cached = fresh ? undefined : useFolders.getState().cache[cacheKey(path)];
  if (cached) {
    void ipc.storage.cancelScan().catch(() => {});
    useFolders.setState({ selected, scan: cached, busy: false, progress: null });
    return;
  }
  useFolders.setState({ selected, busy: true, progress: null });
  ipc.storage
    .scanFolder(path)
    .then((result) => {
      if (id !== request) return;
      useFolders.setState((s) => {
        if (result.cancelled) return { scan: result, busy: false };
        const cache = { ...s.cache, [cacheKey(result.path)]: result };
        const keys = Object.keys(cache);
        for (const old of keys.slice(0, Math.max(0, keys.length - CACHE_LIMIT))) delete cache[old];
        return { scan: result, busy: false, cache };
      });
    })
    .catch((e: unknown) => {
      if (id !== request) return;
      useFolders.setState({ busy: false });
      notify({ tone: "error", title: getT().maintenance.notices.folderAnalyseFailed, message: errorMessage(e) });
    });
}

/** Highlights a drive card and lists its folders. */
export function selectDrive(mount: string): void {
  useFolders.setState({ selected: mount });
  analyseFolder(mount);
}

/** Stops the running analysis (the page shows what it had, marked incomplete). */
export function cancelFolderScan(): void {
  void ipc.storage.cancelScan().catch(() => {});
}

/**
 * The tab opens on a drive: the one with the most library games (else the
 * system drive). Waits for the games' sizes, or `waitedForGames` once the
 * wait is over; never overrides a choice already made.
 */
export function ensureDefaultDrive(waitedForGames = false): void {
  const { selected } = useFolders.getState();
  const { drives, games } = useSystem.getState();
  if (selected !== null || drives === null || drives.length === 0) return;
  if (games === null && !waitedForGames) return;
  const drive = defaultDrive(drives, games);
  if (drive) selectDrive(drive.mount);
}

// A moved game changes two drives: measure again what is already on screen
// (only the moved folder is new to Rust's size cache).
useGameMove.subscribe((now, before) => {
  if (now.finished === before.finished) return;
  const { drives, games } = useSystem.getState();
  if (drives !== null) loadDrives({ detailed: true });
  if (games !== null) loadGameStorage();
  const { scan, selected } = useFolders.getState();
  const path = scan?.path ?? selected;
  useFolders.setState({ cache: {} });
  if (path) analyseFolder(path, { fresh: true });
});

/** "Yeniden ölç": drives and game sizes again, the cache dropped, the folders on screen scanned again. */
export function remeasureStorage(): void {
  loadDrives({ detailed: true, refresh: true });
  loadGameStorage(true);
  const path = useFolders.getState().scan?.path ?? useFolders.getState().selected;
  useFolders.setState({ cache: {} });
  if (path) analyseFolder(path, { fresh: true });
}

// A removed game: Rust's size cache still has its folder (which may be there, smaller).
useUninstall.subscribe((now, before) => {
  if (now.finished === before.finished) return;
  const { drives, games } = useSystem.getState();
  if (drives !== null || games !== null) remeasureStorage();
});
