/**
 * App-wide library state for one window: the games, which of them are
 * running, and whether a SteamGridDB key is stored. Read with selectors
 * (`useLibrary((s) => s.games)`).
 *
 * `ensureLibrary()` loads once per window and keeps the store live from the
 * Rust events (`vanta://library-changed`, `vanta://game-status`), so the main
 * window and the tray widget agree without talking to each other.
 */
import { create } from "zustand";
import { type ArtworkProgress, dialogs, errorMessage, events, type Game, type GameStatus, ipc } from "@/lib/tauri";
import { notify } from "./notices";
import { useUiStore } from "./ui-store";

type LoadState = "loading" | "ready" | "offline";

interface LibraryState {
  load: LoadState;
  games: Game[];
  /** gameId → session start (unix seconds) for games running right now. */
  running: Record<string, number>;
  /** `null` until known. */
  sgdbConfigured: boolean | null;
  /** The "fetch missing artwork" run in flight, if any. */
  artwork: ArtworkProgress | null;
  /** Folder whose scan preview is open in the library; `null` = closed. */
  scanPath: string | null;
  closeScan: () => void;
  refresh: () => Promise<void>;
  refreshKeyStatus: () => Promise<void>;
  applyStatus: (status: GameStatus) => void;
  /** Merges a game returned by a mutation without waiting for the refetch. */
  upsert: (game: Game) => void;
}

let latestRequest = 0;

export const useLibrary = create<LibraryState>()((set) => ({
  load: "loading",
  games: [],
  running: {},
  sgdbConfigured: null,
  artwork: null,
  scanPath: null,
  closeScan: () => set({ scanPath: null }),
  refresh: async () => {
    const request = ++latestRequest;
    try {
      const games = await ipc.library.list();
      if (request === latestRequest) set({ games, load: "ready" });
    } catch {
      if (request === latestRequest) set({ load: "offline" });
    }
  },
  refreshKeyStatus: async () => {
    try {
      set({ sgdbConfigured: await ipc.steamGridDb.keyStatus() });
    } catch {
      set({ sgdbConfigured: false });
    }
  },
  applyStatus: (status) =>
    set((s) => {
      const running = { ...s.running };
      if (status.running) running[status.gameId] = status.startedAt ?? Math.floor(Date.now() / 1000);
      else delete running[status.gameId];
      return { running };
    }),
  upsert: (game) =>
    set((s) => ({
      games: s.games.some((g) => g.id === game.id) ? s.games.map((g) => (g.id === game.id ? game : g)) : [...s.games, game],
    })),
}));

let initialized = false;
let refreshTimer: number | undefined;

/** Bursts of `library-changed` (bulk import, artwork fetch) collapse into one refetch. */
function scheduleRefresh() {
  window.clearTimeout(refreshTimer);
  refreshTimer = window.setTimeout(() => void useLibrary.getState().refresh(), 150);
}

/** Idempotent: first call loads the library and subscribes to Rust events. */
export function ensureLibrary(): void {
  if (initialized) return;
  initialized = true;
  const { refresh, refreshKeyStatus, applyStatus } = useLibrary.getState();
  void refresh();
  void refreshKeyStatus();
  ipc.library
    .running()
    .then((list) => list.forEach(applyStatus))
    .catch(() => {});
  // Window-lifetime subscriptions: these webviews never unmount their root.
  void events.onLibraryChanged(scheduleRefresh);
  void events.onArtworkProgress((p) => useLibrary.setState({ artwork: p.finished ? null : p }));
  void events.onGameStatus((status) => useLibrary.getState().applyStatus(status));
}

/** Starts a game and surfaces failures (e.g. elevation required) as a notice. */
export async function launchGame(game: Pick<Game, "id" | "title">): Promise<void> {
  try {
    const status = await ipc.library.launch(game.id);
    useLibrary.getState().applyStatus(status);
  } catch (e) {
    notify({ tone: "error", title: `${game.title} başlatılamadı`, message: errorMessage(e) });
  }
}

/** Ends the play-time session of a game; the game itself keeps running. */
export async function stopTracking(gameId: string): Promise<void> {
  await attempt("Takip durdurulamadı", () => ipc.library.stopTracking(gameId));
}

/** Runs a library mutation; on failure shows a notice and returns `null`. */
export async function attempt<T>(failureTitle: string, action: () => Promise<T>): Promise<T | null> {
  try {
    return await action();
  } catch (e) {
    notify({ tone: "error", title: failureTitle, message: errorMessage(e) });
    return null;
  }
}

/** A mutation that returns the updated game: applied to the store at once. */
export async function mutateGame(failureTitle: string, action: () => Promise<Game>): Promise<Game | null> {
  const game = await attempt(failureTitle, action);
  if (game) useLibrary.getState().upsert(game);
  return game;
}

/** Opens the library with the scan preview for `path` (any page may call this). */
export function requestScan(path: string): void {
  useUiStore.getState().navigate("library");
  useLibrary.setState({ scanPath: path });
}

/** Folder picker → scan preview. */
export async function pickAndScan(): Promise<void> {
  const path = await dialogs.pickFolder("Taranacak oyun klasörünü seç");
  if (path) requestScan(path);
}

export const hasMissingArtwork = (g: Game) => g.coverPath === null || g.heroPath === null || g.logoPath === null;

/** Fills empty image slots of every game; images already set are never replaced. */
export async function fetchMissingArtwork(): Promise<void> {
  if (useLibrary.getState().artwork) return;
  // Claim the slot at once so a second click cannot start another run.
  useLibrary.setState({ artwork: { done: 0, total: useLibrary.getState().games.filter(hasMissingArtwork).length, title: "", finished: false } });
  const report = await attempt("Görseller indirilemedi", () => ipc.artwork.fetchMissing());
  useLibrary.setState({ artwork: null });
  if (!report) return;
  notify({
    tone: report.failed > 0 ? "error" : "success",
    title: report.updated > 0 ? `${report.updated} oyunun görseli güncellendi` : "Yeni görsel bulunamadı",
    message: report.failed > 0 ? `${report.failed} oyun için indirme başarısız oldu.` : undefined,
  });
}

// ── Derived views ─────────────────────────────────────────────────────────

export type LibrarySort = "recent" | "title" | "playtime" | "favorites";

export const SORT_LABELS: Record<LibrarySort, string> = {
  recent: "Son oynanan",
  title: "A–Z",
  playtime: "En çok oynanan",
  favorites: "Favoriler",
};

const collator = new Intl.Collator("tr", { sensitivity: "base", numeric: true });

const byTitle = (a: Game, b: Game) => collator.compare(a.title, b.title);

/** Most recently played first; never-played games last, newest additions first among them. */
export const compareRecent = (a: Game, b: Game) =>
  (b.lastPlayedAt ?? 0) - (a.lastPlayedAt ?? 0) || b.addedAt - a.addedAt || byTitle(a, b);

/** Filters by `query` (title, case/diacritic-insensitive) and orders by `sort`. */
export function selectGames(games: readonly Game[], query: string, sort: LibrarySort): Game[] {
  const needle = query.trim().toLocaleLowerCase("tr");
  const matched = needle ? games.filter((g) => g.title.toLocaleLowerCase("tr").includes(needle)) : [...games];
  switch (sort) {
    case "title":
      return matched.sort(byTitle);
    case "playtime":
      return matched.sort((a, b) => b.totalPlaytimeSecs - a.totalPlaytimeSecs || byTitle(a, b));
    case "favorites":
      return matched.filter((g) => g.isFavorite).sort(byTitle);
    case "recent":
      return matched.sort(compareRecent);
  }
}

/**
 * Games to feature on the overview and in the tray: the most recently
 * played, or — before anything was played — the newest additions.
 */
export function featuredGames(games: readonly Game[], limit: number): { games: Game[]; played: boolean } {
  const ordered = [...games].sort(compareRecent).slice(0, limit);
  return { games: ordered, played: ordered.some((g) => g.lastPlayedAt !== null) };
}

// ── Formatting ────────────────────────────────────────────────────────────

/** `"12 sa 05 dk"`, `"42 dk"`, or `null` when never played. */
export function formatPlaytime(secs: number): string | null {
  if (secs < 60) return secs > 0 ? "1 dk'dan az" : null;
  const totalMinutes = Math.floor(secs / 60);
  const hours = Math.floor(totalMinutes / 60);
  const minutes = totalMinutes % 60;
  return hours > 0 ? `${hours} sa ${String(minutes).padStart(2, "0")} dk` : `${minutes} dk`;
}

/** `"01:02:03"` for a live session timer. */
export function formatClock(secs: number): string {
  const s = Math.max(0, Math.floor(secs));
  const pad = (n: number) => String(n).padStart(2, "0");
  return `${pad(Math.floor(s / 3600))}:${pad(Math.floor((s % 3600) / 60))}:${pad(s % 60)}`;
}

const relative = new Intl.RelativeTimeFormat("tr", { numeric: "auto" });
const shortDate = new Intl.DateTimeFormat("tr", { day: "numeric", month: "short", year: "numeric" });

/** `"bugün"`, `"dün"`, `"3 gün önce"`, then a short date. */
export function formatLastPlayed(unixSecs: number | null): string {
  if (unixSecs === null) return "Hiç oynanmadı";
  const then = new Date(unixSecs * 1000);
  const startOfDay = (d: Date) => new Date(d.getFullYear(), d.getMonth(), d.getDate()).getTime();
  const days = Math.round((startOfDay(new Date()) - startOfDay(then)) / 86_400_000);
  if (days >= 0 && days < 7) return relative.format(-days, "day");
  return shortDate.format(then);
}

export function formatDate(unixSecs: number): string {
  return shortDate.format(new Date(unixSecs * 1000));
}

export function formatBytes(bytes: number): string {
  if (bytes >= 1024 ** 3) return `${(bytes / 1024 ** 3).toFixed(1)} GB`;
  if (bytes >= 1024 ** 2) return `${(bytes / 1024 ** 2).toFixed(1)} MB`;
  return `${Math.max(1, Math.round(bytes / 1024))} KB`;
}
