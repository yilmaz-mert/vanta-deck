/**
 * App-wide cloud-save state for one window: connection status, the jobs in
 * flight (live from `vanta://cloud-sync`) and — in the main window only —
 * the per-game list and unmatched Drive backups. Read with selectors.
 *
 * `ensureCloudStatus()` is safe in every window (the tray may only call
 * `cloud_status`); `loadCloudGames()` is for the main window.
 */
import { create } from "zustand";
import {
  type CloudGame,
  type CloudStatus,
  errorMessage,
  events,
  type IpcCallError,
  ipc,
  type SaveState,
  type SyncPhase,
  type SyncProgress,
  type UnmatchedBackup,
} from "@/lib/tauri";
import { notify } from "./notices";

type LoadState = "loading" | "ready" | "offline";

interface CloudState {
  load: LoadState;
  status: CloudStatus | null;
  /** gameId → latest progress; terminal phases linger briefly, then drop. */
  jobs: Record<string, SyncProgress>;
  /** Main window only; `null` until `loadCloudGames()`. */
  games: CloudGame[] | null;
  unmatched: UnmatchedBackup[];
  /** Main window only: saves of games that are not in the library. */
  archives: CloudGame[];
  /** Bumps on every `vanta://cloud-changed`: views that fetch on their own refetch on it. */
  revision: number;
  refreshStatus: () => Promise<void>;
  refreshGames: () => Promise<void>;
  setStatus: (status: CloudStatus) => void;
  upsertGame: (game: CloudGame) => void;
}

let latestStatus = 0;
let latestGames = 0;

export const useCloud = create<CloudState>()((set) => ({
  load: "loading",
  status: null,
  jobs: {},
  games: null,
  unmatched: [],
  archives: [],
  revision: 0,
  refreshStatus: async () => {
    const request = ++latestStatus;
    try {
      const status = await ipc.cloud.status();
      if (request === latestStatus) set({ status, load: "ready" });
    } catch {
      if (request === latestStatus) set({ load: "offline" });
    }
  },
  refreshGames: async () => {
    const request = ++latestGames;
    try {
      const [games, unmatched, archives] = await Promise.all([ipc.cloud.games(), ipc.cloud.unmatched(), ipc.cloud.archives()]);
      if (request === latestGames) set({ games, unmatched, archives });
    } catch {
      if (request === latestGames) set((s) => ({ games: s.games ?? [] }));
    }
  },
  setStatus: (status) => set({ status }),
  upsertGame: (game) =>
    set((s) => ({ games: s.games?.map((g) => (g.gameId === game.gameId ? game : g)) ?? null })),
}));

const TERMINAL: ReadonlySet<SyncPhase> = new Set(["done", "unchanged", "failed", "restored"]);
const LINGER_MS = 2500;

/** Jobs this window started itself: their outcome is reported by the action, not the event. */
const ownJobs = new Set<string>();

let initialized = false;
let changedTimer: number | undefined;

function onChanged() {
  window.clearTimeout(changedTimer);
  changedTimer = window.setTimeout(() => {
    const s = useCloud.getState();
    void s.refreshStatus();
    if (s.games !== null) void s.refreshGames();
    useCloud.setState((st) => ({ revision: st.revision + 1 }));
  }, 200);
}

function onSync(progress: SyncProgress, withNotices: boolean) {
  useCloud.setState((s) => ({ jobs: { ...s.jobs, [progress.gameId]: progress } }));
  if (!TERMINAL.has(progress.phase)) return;
  window.setTimeout(() => {
    useCloud.setState((s) => {
      if (s.jobs[progress.gameId] !== progress) return s;
      const jobs = { ...s.jobs };
      delete jobs[progress.gameId];
      return { jobs };
    });
  }, LINGER_MS);
  // Automatic backups (game exit) speak for themselves; manual ones via their action.
  if (!withNotices || ownJobs.has(progress.gameId)) return;
  if (progress.phase === "done") notify({ tone: "success", title: `${progress.title} kayıtları yedeklendi` });
  if (progress.phase === "failed") {
    notify({ tone: "error", title: `${progress.title} yedeklenemedi`, message: progress.message ?? undefined });
  }
}

/**
 * Idempotent per window: loads the status and follows the Rust events.
 * `withNotices` shows toasts for automatic backups (main window).
 */
export function ensureCloudStatus(withNotices = false): void {
  if (initialized) return;
  initialized = true;
  void useCloud.getState().refreshStatus();
  // Window-lifetime subscriptions: these webviews never unmount their root.
  void events.onCloudChanged(onChanged);
  void events.onCloudSync((p) => onSync(p, withNotices));
}

/** Main window: the per-game list + unmatched backups. */
export function loadCloudGames(): void {
  void useCloud.getState().refreshGames();
}

function isKind(e: unknown, kind: IpcCallError["kind"]): boolean {
  return typeof e === "object" && e !== null && "kind" in e && e.kind === kind;
}

async function ownJob<T>(gameId: string, action: () => Promise<T>): Promise<T> {
  ownJobs.add(gameId);
  try {
    return await action();
  } finally {
    // The terminal event may arrive just after the command resolves.
    window.setTimeout(() => ownJobs.delete(gameId), LINGER_MS);
  }
}

// ── Actions (report their own outcome) ────────────────────────────────────

export async function backupGame(game: { gameId: string; title: string }, force = false): Promise<void> {
  try {
    const result = await ownJob(game.gameId, () => ipc.cloud.backupGame(game.gameId, force));
    if (result.uploaded) {
      notify({
        tone: "success",
        title: `${game.title} yedeklendi`,
        message: result.pruned > 0 ? `${result.pruned} eski sürüm silindi.` : undefined,
      });
    } else {
      notify({ tone: "info", title: `${game.title} zaten güncel`, message: "Kayıtlar son yedekten beri değişmedi; yükleme yapılmadı." });
    }
  } catch (e) {
    notify({ tone: "error", title: `${game.title} yedeklenemedi`, message: errorMessage(e) });
  }
}

export async function backupAll(): Promise<void> {
  try {
    const r = await ipc.cloud.backupAll();
    const parts = [
      r.uploaded ? `${r.uploaded} yüklendi` : null,
      r.unchanged ? `${r.unchanged} güncel` : null,
      r.skipped ? `${r.skipped} atlandı` : null,
      r.failed ? `${r.failed} başarısız` : null,
    ].filter((p): p is string => p !== null);
    notify({
      tone: r.failed > 0 ? "error" : "success",
      title: r.failed > 0 ? "Bazı oyunlar yedeklenemedi" : "Tüm oyunlar yedeklendi",
      message: parts.length > 0 ? parts.join(", ") : "Yedeklenecek kayıt bulunamadı.",
    });
  } catch (e) {
    notify({ tone: "error", title: "Toplu yedekleme başlatılamadı", message: errorMessage(e) });
  }
}

export async function scanDisk(): Promise<void> {
  try {
    const archives = await ipc.cloud.scanDisk();
    useCloud.setState({ archives });
    notify({
      tone: "success",
      title: "Disk tarandı",
      message: archives.length > 0 ? `${archives.length} yüklü olmayan oyunun kaydı bulundu.` : "Başka kayıt bulunamadı.",
    });
  } catch (e) {
    notify({ tone: "error", title: "Disk taranamadı", message: errorMessage(e) });
  }
}

export async function scanRemote(): Promise<void> {
  try {
    const r = await ipc.cloud.scanRemote();
    useCloud.setState({ unmatched: r.unmatched });
    notify({
      tone: "success",
      title: "Drive tarandı",
      message:
        r.snapshots === 0
          ? "Bu OAuth istemcisiyle oluşturulmuş yedek bulunamadı."
          : `${r.folders} oyun klasöründe ${r.snapshots} yedek bulundu${r.unmatched.length ? `; ${r.unmatched.length} tanesi kütüphanedeki bir oyunla eşleşmedi` : ""}.`,
    });
  } catch (e) {
    notify({ tone: "error", title: "Drive taranamadı", message: errorMessage(e) });
  }
}

export async function restoreSnapshot(game: { gameId: string; title: string }, snapshotId: string): Promise<boolean> {
  try {
    const r = await ownJob(game.gameId, () => ipc.cloud.restore(game.gameId, snapshotId));
    notify({
      tone: "success",
      title: `${game.title} geri yüklendi`,
      message: r.safetyBackup
        ? `${r.filesRestored} dosya yazıldı. Üzerine yazılan dosyaların yedeği: ${r.safetyBackup}`
        : `${r.filesRestored} dosya yazıldı.`,
    });
    return true;
  } catch (e) {
    notify({
      tone: "error",
      title: `${game.title} geri yüklenemedi`,
      message: isKind(e, "integrity") ? `${errorMessage(e)} Yerel kayıtlar değiştirilmedi.` : errorMessage(e),
    });
    return false;
  }
}

/** A cloud mutation returning the updated game row; applied to the list at once. */
export async function mutateCloudGame(failureTitle: string, action: () => Promise<CloudGame>): Promise<CloudGame | null> {
  try {
    const game = await action();
    useCloud.getState().upsertGame(game);
    return game;
  } catch (e) {
    notify({ tone: "error", title: failureTitle, message: errorMessage(e) });
    return null;
  }
}

// ── Copy ──────────────────────────────────────────────────────────────────

export const STATE_COPY: Record<SaveState, { label: string; tone: "ok" | "warn" | "idle" }> = {
  upToDate: { label: "Güncel", tone: "ok" },
  changed: { label: "Değişiklik var", tone: "warn" },
  neverBackedUp: { label: "Hiç yedeklenmedi", tone: "warn" },
  noFiles: { label: "Kayıt dosyası yok", tone: "idle" },
  noPaths: { label: "Kayıt konumu yok", tone: "idle" },
};

export const PHASE_COPY: Record<SyncPhase, string> = {
  queued: "Sırada",
  scanning: "Kayıtlar taranıyor",
  packing: "Sıkıştırılıyor",
  uploading: "Yükleniyor",
  unchanged: "Değişiklik yok",
  done: "Yedeklendi",
  failed: "Başarısız",
  downloading: "İndiriliyor",
  restoring: "Geri yükleniyor",
  restored: "Geri yüklendi",
};

export function isActivePhase(phase: SyncPhase): boolean {
  return !TERMINAL.has(phase);
}

const relative = new Intl.RelativeTimeFormat("tr", { numeric: "auto" });
const dateTime = new Intl.DateTimeFormat("tr", { day: "numeric", month: "short", hour: "2-digit", minute: "2-digit" });

/** `"az önce"`, `"12 dakika önce"`, `"3 saat önce"`, then a short date-time. */
export function formatAgo(unixSecs: number | null): string {
  if (unixSecs === null) return "Hiç";
  const diff = Math.floor(Date.now() / 1000) - unixSecs;
  if (diff < 60) return "az önce";
  // Intl puts no-break / narrow spaces in its output; one plain space reads (and truncates) cleanly.
  const clean = (text: string) => text.replace(/\s+/g, " ").trim();
  if (diff < 3600) return clean(relative.format(-Math.floor(diff / 60), "minute"));
  if (diff < 86_400) return clean(relative.format(-Math.floor(diff / 3600), "hour"));
  return clean(dateTime.format(new Date(unixSecs * 1000)));
}

export function formatDateTime(unixSecs: number): string {
  return dateTime.format(new Date(unixSecs * 1000));
}

