/**
 * App-wide library state for one window: the games, which of them are
 * running, and whether a SteamGridDB key is stored. Read with selectors
 * (`useLibrary((s) => s.games)`).
 *
 * `ensureLibrary()` loads once per window and keeps the store live from the
 * Rust events (`vanta://library-changed`, `vanta://library-game-changed`,
 * `vanta://game-status`), so the main window and the tray widget agree
 * without talking to each other.
 */
import { create } from "zustand";
import {
  type ArtworkBatchReport,
  type ArtworkProgress,
  dialogs,
  errorMessage,
  events,
  type Game,
  type GameStatus,
  IpcCallError,
  ipc,
  type PlayState,
} from "@/lib/tauri";
import { collator, dateFormat, getT, relativeFormat } from "@/i18n";
import { fold } from "@/lib/fold";
import { type LiveGames, withStatus } from "@/lib/live-games";
import { succeeded, valueOr } from "@/lib/outcome";
import { notify } from "./notices";
import { useUiStore } from "./ui-store";

type LoadState = "loading" | "ready" | "offline";

interface LibraryState extends LiveGames {
  load: LoadState;
  /** Asked once which games run (answered or failed): the tray panel may show. */
  runningRead: boolean;
  games: Game[];
  /** `null` until known. */
  sgdbConfigured: boolean | null;
  /** The "fetch missing artwork" run in flight, if any. */
  artwork: ArtworkProgress | null;
  /** Folder whose scan preview is open in the library; `null` = closed. */
  scanPath: string | null;
  /** That folder is a game's that was just installed. */
  scanInstalled: boolean;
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
  runningRead: false,
  games: [],
  running: {},
  awaiting: {},
  sgdbConfigured: null,
  artwork: null,
  scanPath: null,
  scanInstalled: false,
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
  applyStatus: (status) => set((s) => withStatus(s, status, Math.floor(Date.now() / 1000))),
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

/** Idempotent: first call loads the library and subscribes to Rust events. The key status is the main window's (`refreshKeyStatus`). */
export function ensureLibrary(): void {
  if (initialized) return;
  initialized = true;
  const { refresh, applyStatus, upsert } = useLibrary.getState();
  void refresh();
  ipc.library
    .running()
    .then((list) => list.forEach(applyStatus))
    .catch(() => {})
    .finally(() => useLibrary.setState({ runningRead: true }));
  // Window-lifetime subscriptions: these webviews never unmount their root.
  void events.onLibraryChanged(scheduleRefresh);
  // One game changed (favourite, play state): merged in place, no refetch.
  void events.onLibraryGameChanged(upsert);
  void events.onArtworkProgress((p) => useLibrary.setState({ artwork: p.finished ? null : p }));
  void events.onGameStatus((status) => useLibrary.getState().applyStatus(status));
}

/** Starts a game and surfaces failures (e.g. elevation required) as a notice. */
export async function launchGame(game: Pick<Game, "id" | "title">): Promise<void> {
  try {
    const status = await ipc.library.launch(game.id);
    useLibrary.getState().applyStatus(status);
  } catch (e) {
    // "No" on the UAC prompt is the user's choice, not a failure.
    const declined = e instanceof IpcCallError && e.kind === "elevationCancelled";
    notify({
      tone: declined ? "info" : "error",
      title: declined ? getT().library.notices.notLaunched(game.title) : getT().library.notices.launchFailed(game.title),
      message: errorMessage(e),
    });
  }
}

const failed = (title: string) => (e: unknown) => notify({ tone: "error", title, message: errorMessage(e) });

/**
 * Runs a library call that returns something; on failure shows a notice and
 * returns `null`. A call without a result goes through [`attemptDone`]: it
 * answers `null` when it succeeded.
 */
export async function attempt<T extends object>(failureTitle: string, action: () => Promise<T>): Promise<T | null> {
  return valueOr(action, failed(failureTitle));
}

/** Runs a library call for its effect; on failure shows a notice and returns `false`. */
export async function attemptDone(failureTitle: string, action: () => Promise<unknown>): Promise<boolean> {
  return succeeded(action, failed(failureTitle));
}

/** A mutation that returns the updated game: applied to the store at once. */
export async function mutateGame(failureTitle: string, action: () => Promise<Game>): Promise<Game | null> {
  const game = await attempt(failureTitle, action);
  if (game) useLibrary.getState().upsert(game);
  return game;
}

/**
 * Opens the library with the scan preview for `path` (any page may call this).
 * `installed`: a game was just put into this folder.
 */
export function requestScan(path: string, installed = false): void {
  useUiStore.getState().navigate("library");
  useLibrary.setState({ scanPath: path, scanInstalled: installed });
}

/** Folder picker → scan preview. */
export async function pickAndScan(): Promise<void> {
  const path = await dialogs.pickFolder(getT().library.notices.pickScanFolder);
  if (path) requestScan(path);
}

export const hasMissingArtwork = (g: Game) => g.coverPath === null || g.heroPath === null || g.logoPath === null;

/** This page's run, for whoever asks during it. */
let artworkRun: Promise<ArtworkBatchReport | null> | null = null;
/** Another run was asked for during one. */
let artworkAgain = false;
/** Whether a window on screen says the result itself; a notice does otherwise. */
let artworkTold: (() => boolean) | null = null;

/**
 * Fills empty image slots of every game; images already set are never replaced.
 * `again`: during a run, start another after it (a run asks what it knew at its
 * start: a key saved meanwhile is only used by the next one). `told`: asked at
 * the end, whether the caller's window says the result, so that no notice does.
 * Answers with the last run's report once its pictures are in the store; `null`:
 * it broke off.
 */
export function fetchMissingArtwork(again = false, told: (() => boolean) | null = null): Promise<ArtworkBatchReport | null> {
  artworkTold = told ?? artworkTold;
  if (artworkRun) {
    artworkAgain ||= again;
    return artworkRun;
  }
  artworkRun = runArtwork().finally(() => {
    artworkRun = null;
    artworkTold = null;
  });
  return artworkRun;
}

/** A run is still to be started from this page. */
export const coversWaiting = (): boolean => artworkAgain;

async function runArtwork(): Promise<ArtworkBatchReport | null> {
  // Started by this window before it slept: its end is heard from Rust.
  if (useLibrary.getState().artwork) {
    artworkAgain = true;
    await new Promise<void>((resolve) => {
      const off = useLibrary.subscribe((s) => {
        if (s.artwork !== null) return;
        off();
        resolve();
      });
    });
  }
  const t = getT().library.notices;
  let report: ArtworkBatchReport | null = null;
  let failure: unknown = null;
  do {
    artworkAgain = false;
    // Shown at once: a second click cannot start another run.
    useLibrary.setState({ artwork: { done: 0, total: useLibrary.getState().games.filter(hasMissingArtwork).length, title: "", finished: false } });
    try {
      report = await ipc.artwork.fetchMissing();
    } catch (e) {
      report = null;
      failure = e;
    }
    useLibrary.setState({ artwork: null });
  } while (artworkAgain);
  // The change events are still being collected: the pictures first, then the result.
  await useLibrary.getState().refresh();
  if (artworkTold?.()) return report;
  if (!report) notify({ tone: "error", title: t.artworkFailed, message: errorMessage(failure) });
  else
    notify({
      tone: report.failed > 0 ? "error" : "success",
      title: report.updated > 0 ? t.artworkUpdated(report.updated) : t.noNewArtwork,
      message: report.keyRefused ? getT().errors.sgdb.keyRefused : report.failed > 0 ? t.artworkSomeFailed(report.failed) : undefined,
    });
  return report;
}

// ── Derived views ─────────────────────────────────────────────────────────

/** The last three are filters on the game status (Step 16.19), like `favorites`. */
export type LibrarySort = "recent" | "title" | "playtime" | "favorites" | PlayState;

export const LIBRARY_SORTS: readonly LibrarySort[] = ["recent", "title", "playtime", "favorites", "playing", "finished", "dropped"];

export const isStateSort = (sort: LibrarySort): sort is PlayState => sort === "playing" || sort === "finished" || sort === "dropped";

const TITLE_ORDER: Intl.CollatorOptions = { sensitivity: "base", numeric: true };

type GameOrder = (a: Game, b: Game) => number;

/** By title. One comparer per sort: the collator is looked up once, not on every comparison. */
function byTitle(): GameOrder {
  const { compare } = collator(TITLE_ORDER);
  return (a, b) => compare(a.title, b.title);
}

/** Most recently played first; never-played games last, newest additions first among them. One per sort. */
export function byRecent(): GameOrder {
  const title = byTitle();
  return (a, b) => (b.lastPlayedAt ?? 0) - (a.lastPlayedAt ?? 0) || b.addedAt - a.addedAt || title(a, b);
}

/** Filters by `query` (title, case/diacritic-insensitive) and orders by `sort`. */
export function selectGames(games: readonly Game[], query: string, sort: LibrarySort): Game[] {
  const needle = fold(query.trim());
  const matched = needle ? games.filter((g) => fold(g.title).includes(needle)) : [...games];
  const title = byTitle();
  switch (sort) {
    case "title":
      return matched.sort(title);
    case "playtime":
      return matched.sort((a, b) => b.totalPlaytimeSecs - a.totalPlaytimeSecs || title(a, b));
    case "favorites":
      return matched.filter((g) => g.isFavorite).sort(title);
    case "recent":
      return matched.sort(byRecent());
    case "playing":
    case "finished":
    case "dropped":
      // Most recently marked first.
      return matched.filter((g) => g.playState === sort).sort((a, b) => (b.playStateAt ?? 0) - (a.playStateAt ?? 0) || title(a, b));
  }
}

/**
 * Games to feature on the overview and in the tray: the most recently
 * played, or — before anything was played — the newest additions.
 */
export function featuredGames(games: readonly Game[], limit: number): { games: Game[]; played: boolean } {
  const ordered = [...games].sort(byRecent()).slice(0, limit);
  return { games: ordered, played: ordered.some((g) => g.lastPlayedAt !== null) };
}

// ── Formatting ────────────────────────────────────────────────────────────

/** `"12 sa 05 dk"`, `"42 dk"` (in the interface language), or `null` when never played. */
export function formatPlaytime(secs: number): string | null {
  const t = getT().library.time;
  if (secs < 60) return secs > 0 ? t.lessThanMinute : null;
  const totalMinutes = Math.floor(secs / 60);
  const hours = Math.floor(totalMinutes / 60);
  const minutes = totalMinutes % 60;
  return hours > 0 ? t.hoursMinutes(hours, String(minutes).padStart(2, "0")) : t.minutes(minutes);
}

/** `"01:02:03"` for a live session timer. */
export function formatClock(secs: number): string {
  const s = Math.max(0, Math.floor(secs));
  const pad = (n: number) => String(n).padStart(2, "0");
  return `${pad(Math.floor(s / 3600))}:${pad(Math.floor((s % 3600) / 60))}:${pad(s % 60)}`;
}

const SHORT_DATE: Intl.DateTimeFormatOptions = { day: "numeric", month: "short", year: "numeric" };

/** `"bugün"`, `"dün"`, `"3 gün önce"`, then a short date (in the interface language). */
export function formatLastPlayed(unixSecs: number | null): string {
  if (unixSecs === null) return getT().library.neverPlayed;
  const then = new Date(unixSecs * 1000);
  const startOfDay = (d: Date) => new Date(d.getFullYear(), d.getMonth(), d.getDate()).getTime();
  const days = Math.round((startOfDay(new Date()) - startOfDay(then)) / 86_400_000);
  if (days >= 0 && days < 7) return relativeFormat().format(-days, "day");
  return dateFormat(SHORT_DATE).format(then);
}

export function formatDate(unixSecs: number): string {
  return dateFormat(SHORT_DATE).format(new Date(unixSecs * 1000));
}

export { formatBytes } from "@/lib/format";
