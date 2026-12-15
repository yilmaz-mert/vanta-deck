/**
 * What the maintenance hub and the overview share about this PC: drives,
 * the last system scan (runtimes + caches, kept in memory so reopening the
 * care tab shows it at once), game folder sizes and the lifetime
 * freed-space counter. Lives outside the tabs, so a scan or measurement
 * that finishes after the user left still lands. Read with selectors.
 */
import { create } from "zustand";
import { notify } from "@/app/notices";
import { getT } from "@/i18n";
import { type CacheTarget, type Drive, errorMessage, type GameStorage, ipc, type MaintenanceStats, type Readiness, type RuntimeStatus } from "@/lib/tauri";

export interface CareScan {
  runtimes: RuntimeStatus[];
  caches: CacheTarget[];
  /** Unix seconds. */
  scannedAt: number;
}

/** The three parts of a system scan, for the row states while it runs. */
export type ScanStep = "runtimes" | "caches" | "readiness";
export type ScanSteps = Record<ScanStep, "running" | "done">;

interface SystemState {
  /** `null` until the first read. */
  drives: Drive[] | null;
  /** Folders of the drives are being measured. */
  measuring: boolean;
  care: CareScan | null;
  scanning: boolean;
  /** Each part of the running scan; `null` when no scan runs. */
  scanSteps: ScanSteps | null;
  /** `null` until the first measurement. */
  games: GameStorage[] | null;
  stats: MaintenanceStats | null;
  /** Game Mode, HAGS, power plan, startup programs; `null` until read. */
  readiness: Readiness | null;
}

export const useSystem = create<SystemState>()(() => ({
  drives: null,
  measuring: false,
  care: null,
  scanning: false,
  scanSteps: null,
  games: null,
  stats: null,
  readiness: null,
}));

// ── Drives ────────────────────────────────────────────────────────────────

let drivesRequest = 0;

/** Totals at once, then (with `detailed`) what fills each drive once the folders are measured. */
export function loadDrives({ detailed, refresh = false }: { detailed: boolean; refresh?: boolean }): void {
  const id = ++drivesRequest;
  if (!refresh) {
    ipc.storage
      .drives(false)
      .then((d) => {
        // Never replaces a detailed reading with bare totals.
        if (id === drivesRequest) useSystem.setState((s) => ({ drives: s.drives ?? d }));
      })
      .catch(() => {});
  }
  if (!detailed) return;
  useSystem.setState({ measuring: true });
  ipc.storage
    .drives(true, refresh)
    .then((d) => {
      if (id === drivesRequest) useSystem.setState({ drives: d });
    })
    .catch((e: unknown) => {
      if (id === drivesRequest) notify({ tone: "error", title: getT().maintenance.notices.drivesFailed, message: errorMessage(e) });
    })
    .finally(() => {
      if (id === drivesRequest) useSystem.setState({ measuring: false });
    });
}

/** Totals once per session, for views that only need to know how full a drive is. */
export function ensureDriveTotals(): void {
  if (useSystem.getState().drives === null) loadDrives({ detailed: false });
}

// ── Library game sizes ────────────────────────────────────────────────────

let gamesRequest = 0;

export function loadGameStorage(refresh = false): void {
  const id = ++gamesRequest;
  ipc.storage
    .games(refresh)
    .then((games) => {
      if (id === gamesRequest) useSystem.setState({ games });
    })
    .catch((e: unknown) => {
      if (id === gamesRequest) notify({ tone: "error", title: getT().maintenance.notices.gameSizesFailed, message: errorMessage(e) });
    });
}

/** Measures the library once per session. */
export function ensureGameStorage(): void {
  if (useSystem.getState().games === null) loadGameStorage();
}

// ── System scan ───────────────────────────────────────────────────────────

let scanRequest = 0;

/** Scans runtimes and caches; only the newest scan lands. Resolves to whether it did. */
export async function scanSystem(): Promise<boolean> {
  const id = ++scanRequest;
  useSystem.setState({ scanning: true, scanSteps: { runtimes: "running", caches: "running", readiness: "running" } });
  const done =
    (step: ScanStep) =>
    <T,>(value: T): T => {
      if (id === scanRequest) useSystem.setState((s) => (s.scanSteps ? { scanSteps: { ...s.scanSteps, [step]: "done" } } : s));
      return value;
    };
  try {
    const [runtimes, caches, readiness] = await Promise.all([
      ipc.maintenance.runtimes().then(done("runtimes")),
      ipc.maintenance.scanCaches().then(done("caches")),
      // A failed readiness read must not fail the whole scan.
      ipc.maintenance
        .readiness()
        .catch(() => null)
        .then(done("readiness")),
    ]);
    if (id !== scanRequest) return false;
    useSystem.setState((s) => ({ care: { runtimes, caches, scannedAt: Math.floor(Date.now() / 1000) }, readiness: readiness ?? s.readiness }));
    return true;
  } catch (e) {
    if (id === scanRequest) notify({ tone: "error", title: getT().maintenance.notices.scanFailed, message: errorMessage(e) });
    return false;
  } finally {
    if (id === scanRequest) useSystem.setState({ scanning: false, scanSteps: null });
  }
}

/** Scans once per session unless a scan exists or is running. */
export function ensureSystemScan(): void {
  const { care, scanning } = useSystem.getState();
  if (care === null && !scanning) void scanSystem();
}

/** Re-measures only the caches (after a clean), keeping the runtimes of the last scan. */
export async function rescanCaches(): Promise<void> {
  try {
    const caches = await ipc.maintenance.scanCaches();
    useSystem.setState((s) => (s.care ? { care: { ...s.care, caches, scannedAt: Math.floor(Date.now() / 1000) } } : s));
  } catch {
    // The clean itself succeeded; the list refreshes with the next scan.
  }
}

// ── Lifetime counter ──────────────────────────────────────────────────────

export function loadMaintenanceStats(): void {
  ipc.maintenance
    .stats()
    .then((stats) => useSystem.setState({ stats }))
    .catch(() => {});
}
