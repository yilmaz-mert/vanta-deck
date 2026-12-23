/**
 * App-wide cloud-save state for one window: connection status, the jobs in
 * flight (live from `vanta://cloud-sync`) and — in the main window only —
 * the per-game list and unmatched Drive backups. Read with selectors.
 *
 * `ensureCloudStatus()` is safe in every window (the tray may only call
 * `cloud_status`); `loadCloudGames()` is for the main window.
 *
 * Reading the list walks every game's save folders, so a change only reads it
 * again while a view that shows it is on screen (`useCloudGames`) and the
 * window can be seen; otherwise the list is marked stale and read when the
 * next view mounts or the window comes back.
 */
import { useEffect } from "react";
import { create } from "zustand";
import {
  type CloudGame,
  type CloudStatus,
  errorMessage,
  events,
  IpcCallError,
  ipc,
  type LinkedBackup,
  type SaveState,
  type SyncProgress,
  type UnmatchedBackup,
} from "@/lib/tauri";
import { isActivePhase, type SyncJobs, versionsPlace, withoutLostJobs } from "@/lib/cloud-sync";
import { describeError, type ErrorCode } from "@/lib/error-text";
import { dateFormat, getT, type Messages, relativeFormat } from "@/i18n";
import { type Notice, notify } from "./notices";
import { useUiStore } from "./ui-store";

type LoadState = "loading" | "ready" | "offline";

/** A game row the page scrolls to and lights up once (after a link). `at` tells two asks apart. */
export interface CloudFocus {
  gameId: string;
  at: number;
}

/** Which button started connecting: its failure is told there. */
export type ConnectFrom = "page" | "form";

export interface ConnectFailure {
  message: string;
  coded: ErrorCode | null;
  from: ConnectFrom;
}

interface CloudState {
  load: LoadState;
  status: CloudStatus | null;
  /** gameId → latest progress; terminal phases linger briefly, then drop. */
  jobs: SyncJobs;
  /** Main window only; `null` until `loadCloudGames()`. */
  games: CloudGame[] | null;
  unmatched: UnmatchedBackup[];
  /** Main window only: saves of games that are not in the library. */
  archives: CloudGame[];
  /** Bumps on every `vanta://cloud-changed`: views that fetch on their own refetch on it. */
  revision: number;
  /** This window waits for `connectDrive`. */
  connectBusy: boolean;
  /** Why the last try to connect failed: until the next one, also when the page was left meanwhile. */
  connectFailure: ConnectFailure | null;
  /** Connected a moment ago: Cloud Save says so until it is dismissed or left. */
  justConnected: boolean;
  /** The row to show (`showCloudGame`); clears itself. */
  focus: CloudFocus | null;
  refreshStatus: () => Promise<void>;
  refreshGames: () => Promise<void>;
  setStatus: (status: CloudStatus) => void;
  upsertGame: (game: CloudGame) => void;
}

let latestStatus = 0;
let latestGames = 0;
/** List reads asked for and not answered yet. */
let gamesPending = 0;
/** Views on screen that show the per-game list (`useCloudGames`). */
let gamesViewers = 0;
/** A change came while nobody could see the list: the next look reads it. */
let gamesStale = false;
/** `loadCloudGames` was asked for in a hidden window: it reads when the window is seen. */
let loadOnShow = false;

export const useCloud = create<CloudState>()((set, get) => ({
  load: "loading",
  status: null,
  jobs: {},
  games: null,
  unmatched: [],
  archives: [],
  revision: 0,
  connectBusy: false,
  connectFailure: null,
  justConnected: false,
  focus: null,
  refreshStatus: async () => {
    const request = ++latestStatus;
    const asked = get().jobs;
    try {
      const status = await ipc.cloud.status();
      if (request === latestStatus) set((s) => ({ status, load: "ready", jobs: withoutLostJobs(s.jobs, asked, status) }));
    } catch {
      if (request === latestStatus) set({ load: "offline" });
    }
  },
  refreshGames: async () => {
    const request = ++latestGames;
    gamesStale = false;
    gamesPending += 1;
    try {
      const [games, unmatched, archives] = await Promise.all([ipc.cloud.games(), ipc.cloud.unmatched(), ipc.cloud.archives()]);
      if (request === latestGames) set({ games, unmatched, archives });
    } catch {
      if (request === latestGames) set((s) => ({ games: s.games ?? [] }));
    } finally {
      gamesPending -= 1;
    }
  },
  setStatus: (status) => set({ status }),
  upsertGame: (game) =>
    set((s) => ({ games: s.games?.map((g) => (g.gameId === game.gameId ? game : g)) ?? null })),
}));

const LINGER_MS = 2500;

/** Jobs this window started itself: their outcome is reported by the action, not the event. */
const ownJobs = new Set<string>();
/** "Stop all" was pressed: one notice for the run, not one per game. */
let stoppingAll = false;
/** This window's own "back up all": its summary speaks for every game that went well. */
let ownRuns = 0;

let initialized = false;
let changedTimer: number | undefined;

/** A change came while the window was hidden: views that fetch on their own refetch when it is back. */
let revisionOwed = false;
let followingVisibility = false;

const canShowGames = () => gamesViewers > 0 && !document.hidden;

/** Never read, and no read on its way. */
const unread = () => useCloud.getState().games === null && gamesPending === 0;

/** Reads the list now if somebody looks and it is stale (or never read). */
function refreshIfLooked(): void {
  if (canShowGames() && (gamesStale || unread())) void useCloud.getState().refreshGames();
}

function followVisibility(): void {
  if (followingVisibility) return;
  followingVisibility = true;
  document.addEventListener("visibilitychange", () => {
    if (document.hidden) return;
    if (loadOnShow) {
      loadOnShow = false;
      void useCloud.getState().refreshGames();
    } else {
      refreshIfLooked();
    }
    if (revisionOwed) {
      revisionOwed = false;
      useCloud.setState((st) => ({ revision: st.revision + 1 }));
    }
  });
}

function onChanged() {
  window.clearTimeout(changedTimer);
  changedTimer = window.setTimeout(() => {
    const s = useCloud.getState();
    void s.refreshStatus();
    if (canShowGames()) void s.refreshGames();
    else gamesStale = true;
    if (document.hidden) revisionOwed = true;
    else useCloud.setState((st) => ({ revision: st.revision + 1 }));
  }, 200);
}

/**
 * Keeps the per-game list current while the component is on screen: read when
 * it mounts if a change came meanwhile (`always`: in any case), and on every
 * change while the window can be seen. Main window only.
 */
export function useCloudGames(always = false): void {
  useEffect(() => watchCloudGames(always), [always]);
}

/** `useCloudGames` outside React; returns the release. */
export function watchCloudGames(always = false): () => void {
  followVisibility();
  gamesViewers += 1;
  if (always) gamesStale = true;
  refreshIfLooked();
  let released = false;
  return () => {
    if (released) return;
    released = true;
    gamesViewers -= 1;
  };
}

function onSync(progress: SyncProgress, withNotices: boolean) {
  useCloud.setState((s) => ({ jobs: { ...s.jobs, [progress.gameId]: progress } }));
  if (isActivePhase(progress.phase)) return;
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
  const t = getT().cloud.notices;
  const inBulk = ownRuns > 0 || Boolean(useCloud.getState().status?.backupAll);
  const ended = backupNotice(progress);
  if (ended && (progress.phase !== "done" || !inBulk)) notify(ended);
  if (progress.phase === "cancelled" && !stoppingAll) notify({ tone: "info", title: t.backupCancelled, message: progress.title, kind: "other" });
}

/** What a backup that ended, or a restore an earlier run left half done, says (also while the window slept, `deep-sleep.ts`). */
export function backupNotice(progress: SyncProgress): Omit<Notice, "id"> | null {
  const t = getT().cloud.notices;
  if (progress.phase === "done") return { tone: "success", title: t.savesBackedUp(progress.title), kind: "backup", subject: progress.title };
  if (progress.phase === "failed") return { tone: "error", title: t.backupFailed(progress.title), message: progress.message ?? undefined };
  if (progress.phase === "restoreCut") {
    return {
      tone: "error",
      title: t.restoreCut(progress.title),
      message: t.restoreCutHint + (progress.message ? t.safetyBackup(progress.message) : ""),
      action: { label: t.show, run: () => showCloudVersions(progress.gameId) },
    };
  }
  return null;
}

/** How long a row asked for stays asked for: its list may still be on its way. */
const FOCUS_MS = 3000;

function askFor(gameId: string): void {
  const at = Date.now();
  useCloud.setState({ focus: { gameId, at } });
  window.setTimeout(() => {
    if (useCloud.getState().focus?.at === at) useCloud.setState({ focus: null });
  }, FOCUS_MS);
}

/** Goes to Cloud Save, where the game's row comes into view and lights up once. */
export function showCloudGame(gameId: string): void {
  askFor(gameId);
  if (useUiStore.getState().page !== "cloud-save") useUiStore.getState().navigate("cloud-save");
}

/**
 * Goes where one of the game's versions can be restored, and shows them: on the
 * game's own page, for saves without a game under their row on Cloud Save, or
 * there at the unmatched backup a cut-off restore was about.
 */
export function showCloudVersions(gameId: string): void {
  const { games, unmatched, status } = useCloud.getState();
  const place = versionsPlace(gameId, { games, unmatched, connected: status?.connected ?? false });
  if (place.on === "cloudSave") return showCloudGame(place.id);
  askFor(place.id);
  useUiStore.getState().openGame(place.id);
}

/** An earlier run ended in the middle of a restore of this game. */
export const isRestoreCut = (game: Pick<CloudGame, "lastErrorCode">): boolean => game.lastErrorCode?.code === "cloud.restoreCut";

/** What went wrong with the game's saves last, in the interface language. */
export function saveErrorText(game: Pick<CloudGame, "lastError" | "lastErrorCode" | "lastErrorSafety">, t: Messages): string | null {
  if (game.lastError === null) return null;
  return describeError(game.lastError, game.lastErrorCode, t) + (game.lastErrorSafety === null ? "" : t.cloud.notices.safetyBackup(game.lastErrorSafety));
}

/** Rust linked earlier backups by itself: say so, and show the game when asked (or at once on the page). */
function onLinked(linked: LinkedBackup[]) {
  const notice = linkedNotice(linked);
  const first = linked[0];
  if (!notice || !first) return;
  notify(notice);
  if (useUiStore.getState().page === "cloud-save") showCloudGame(first.gameId);
}

/** What earlier backups Rust linked by itself say (also while the window slept). */
export function linkedNotice(linked: LinkedBackup[]): Omit<Notice, "id"> | null {
  const first = linked[0];
  if (!first) return null;
  const t = getT().cloud.notices;
  return {
    tone: "success",
    title: linked.length === 1 ? t.linked(first.title) : t.autoLinked(linked.length),
    message: t.autoLinkedHint,
    action: { label: t.show, run: () => showCloudGame(first.gameId) },
    kind: "other",
  };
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
  if (withNotices) void events.onCloudLinked(onLinked);
}

/**
 * Main window: the per-game list + unmatched backups, read once the window
 * can be seen (a quiet start in the tray walks no save folder).
 */
export function loadCloudGames(): void {
  followVisibility();
  if (document.hidden) {
    gamesStale = true;
    loadOnShow = true;
  } else if (useCloud.getState().games !== null || gamesPending === 0) {
    // A first read already on its way answers this one too.
    void useCloud.getState().refreshGames();
  }
}

function isKind(e: unknown, kind: IpcCallError["kind"]): boolean {
  return e instanceof IpcCallError && e.kind === kind;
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

/** Ends the "connected" line of Cloud Save with the visit it was shown in. */
let endOfVisit: (() => void) | undefined;

export function dismissConnected(): void {
  endOfVisit?.();
  endOfVisit = undefined;
  useCloud.setState({ justConnected: false });
}

/**
 * Opens Google's page and waits for the user there. Empty id and secret: the
 * stored own client, else the built-in one. The outcome lives in the store:
 * Cloud Save shows it, also when it was left meanwhile. `true` = connected.
 */
export async function connectDrive(from: ConnectFrom, clientId = "", secret = ""): Promise<boolean> {
  useCloud.setState({ connectBusy: true, connectFailure: null });
  try {
    const status = await ipc.cloud.connect(clientId, secret);
    latestStatus += 1;
    dismissConnected();
    useCloud.setState({ status, load: "ready", connectBusy: false, justConnected: true });
    endOfVisit = useUiStore.subscribe((now, before) => {
      if (before.page === "cloud-save" && now.page !== "cloud-save") dismissConnected();
    });
    // The page says it itself.
    if (useUiStore.getState().page !== "cloud-save") {
      notify({ tone: "success", title: getT().cloud.connect.connected, message: status.accountEmail ?? undefined });
    }
    return true;
  } catch (e) {
    const coded = e instanceof IpcCallError ? e.coded : null;
    if (coded?.code === "cloud.consentOpen") {
      // Another try is waiting already: the page shows that one.
      useCloud.setState({ connectBusy: false });
      void useCloud.getState().refreshStatus();
      return false;
    }
    latestStatus += 1;
    // Stopped by the user: nothing went wrong.
    const failure = isKind(e, "cancelled") ? null : { message: e instanceof Error ? e.message : String(e), coded, from };
    useCloud.setState((s) => ({ connectBusy: false, connectFailure: failure, status: s.status && { ...s.status, connecting: null } }));
    return false;
  }
}

/** Google's page again, for a tab that was closed. */
export async function reopenConsent(): Promise<void> {
  try {
    await ipc.cloud.reopenConsent();
  } catch (e) {
    void useCloud.getState().refreshStatus();
    // The user's answer came a moment ago: nothing to open, and nothing wrong.
    if (e instanceof IpcCallError && e.coded?.code === "cloud.consentNotWaiting") return;
    notify({ tone: "error", title: getT().cloud.connect.reopenFailed, message: errorMessage(e) });
  }
}

/** Stops waiting for Google; `connectDrive` then ends without a failure. */
export function cancelConnect(): void {
  void ipc.cloud.cancelConnect().catch(() => {});
}

export async function backupGame(game: { gameId: string; title: string }, force = false): Promise<void> {
  try {
    const result = await ownJob(game.gameId, () => ipc.cloud.backupGame(game.gameId, force));
    const t = getT().cloud.notices;
    if (result.uploaded) {
      notify({
        tone: "success",
        title: t.backedUp(game.title),
        message: result.pruned > 0 ? t.pruned(result.pruned) : undefined,
      });
    } else {
      notify({ tone: "info", title: t.upToDate(game.title), message: t.upToDateHint });
    }
  } catch (e) {
    const t = getT().cloud.notices;
    if (isKind(e, "cancelled")) notify({ tone: "info", title: t.backupCancelled, message: game.title });
    else notify({ tone: "error", title: t.backupFailed(game.title), message: errorMessage(e) });
  }
}

/**
 * What is at work after a cancel, from Rust itself: a job it no longer knows
 * leaves the screen at once. `none`: there was nothing to stop, so the rows
 * on screen were behind as well.
 */
function afterCancel(none: boolean): void {
  const s = useCloud.getState();
  void s.refreshStatus();
  if (none && s.games !== null) void s.refreshGames();
}

/** Stops the game's backup; its own outcome then says that it was. `false` = it goes on. */
export async function cancelBackup(gameId: string): Promise<boolean> {
  try {
    afterCancel(!(await ipc.cloud.cancelBackup(gameId)));
    return true;
  } catch (e) {
    notify({ tone: "error", title: getT().cloud.notices.cancelFailed, message: errorMessage(e) });
    return false;
  }
}

/** Stops "back up all" and every other backup. `false` = they go on. */
export async function cancelAllBackups(): Promise<boolean> {
  stoppingAll = true;
  try {
    afterCancel(!(await ipc.cloud.cancelAllBackups()));
    return true;
  } catch (e) {
    notify({ tone: "error", title: getT().cloud.notices.cancelFailed, message: errorMessage(e) });
    return false;
  } finally {
    window.setTimeout(() => {
      stoppingAll = false;
    }, LINGER_MS);
  }
}

/** `true` when every game that had something to save is safe: nothing failed, nobody stopped it. */
export async function backupAll(): Promise<boolean> {
  ownRuns += 1;
  try {
    const r = await ipc.cloud.backupAll();
    const t = getT().cloud.notices;
    const parts = [
      r.uploaded ? t.uploaded(r.uploaded) : null,
      r.unchanged ? t.unchanged(r.unchanged) : null,
      r.skipped ? t.skipped(r.skipped) : null,
      r.cancelled ? t.cancelled(r.cancelled) : null,
      r.failed ? t.failed(r.failed) : null,
    ].filter((p): p is string => p !== null);
    const message = parts.join(", ");
    if (r.failed > 0) notify({ tone: "error", title: t.someFailed, message });
    else if (r.stopped) notify({ tone: "info", title: t.backupCancelled, message: message || undefined });
    else notify({ tone: "success", title: r.cancelled > 0 ? t.restDone : t.allDone, message: message || t.nothing });
    return r.failed === 0 && !r.stopped && r.cancelled === 0;
  } catch (e) {
    notify({ tone: "error", title: getT().cloud.notices.bulkFailed, message: errorMessage(e) });
    return false;
  } finally {
    // The last game's event may arrive just after the command resolves.
    window.setTimeout(() => {
      ownRuns -= 1;
    }, LINGER_MS);
  }
}

export async function scanDisk(): Promise<void> {
  try {
    const archives = await ipc.cloud.scanDisk();
    useCloud.setState({ archives });
    const t = getT().cloud.notices;
    notify({
      tone: "success",
      title: t.diskScanned,
      message: archives.length > 0 ? t.archivesFound(archives.length) : t.noArchives,
    });
  } catch (e) {
    notify({ tone: "error", title: getT().cloud.notices.diskScanFailed, message: errorMessage(e) });
  }
}

export async function scanRemote(): Promise<void> {
  try {
    const r = await ipc.cloud.scanRemote();
    useCloud.setState({ unmatched: r.unmatched });
    const t = getT().cloud.notices;
    notify({
      tone: "success",
      title: t.driveScanned,
      message:
        r.snapshots === 0
          ? t.noSnapshots
          : `${t.snapshotsFound(r.folders, r.snapshots)}${r.unmatched.length ? t.unmatched(r.unmatched.length) : ""}.`,
    });
  } catch (e) {
    notify({ tone: "error", title: getT().cloud.notices.driveScanFailed, message: errorMessage(e) });
  }
}

/**
 * Links an unmatched Drive backup to a library game without touching the
 * saves on this PC. `true` when it is linked; the list refreshes itself.
 */
export async function linkBackup(game: { gameId: string; title: string }, orphanId: string): Promise<boolean> {
  try {
    await ipc.cloud.linkBackup(game.gameId, orphanId);
    const t = getT().cloud.notices;
    notify({ tone: "success", title: t.linked(game.title), message: t.linkedHint, action: { label: t.show, run: () => showCloudGame(game.gameId) } });
    showCloudGame(game.gameId);
    return true;
  } catch (e) {
    notify({ tone: "error", title: getT().cloud.notices.linkFailed(game.title), message: errorMessage(e) });
    return false;
  }
}

/**
 * Moves the Drive backups of a game that is not in the library to the Drive
 * trash; the saves on this PC stay. `null` = done; otherwise why not, for the
 * dialog that asked.
 */
export async function deleteBackup(entry: { gameId: string; title: string }): Promise<string | null> {
  try {
    const versions = await ipc.cloud.deleteBackup(entry.gameId);
    const t = getT().cloud.notices;
    notify({ tone: "success", title: t.deleted(entry.title), message: t.deletedHint(versions) });
    return null;
  } catch (e) {
    return errorMessage(e);
  }
}

/**
 * Puts a snapshot back over the local saves. `null` = done; otherwise why it
 * stopped, for the dialog that asked: the text may name the safety backup of
 * the local saves, which must not vanish with a toast.
 */
export async function restoreSnapshot(game: { gameId: string; title: string }, snapshotId: string): Promise<string | null> {
  try {
    const r = await ownJob(game.gameId, () => ipc.cloud.restore(game.gameId, snapshotId));
    const t = getT().cloud.notices;
    notify({
      tone: "success",
      title: t.restored(game.title),
      message: t.filesWritten(r.filesRestored) + (r.safetyBackup ? t.safetyBackup(r.safetyBackup) : ""),
    });
    return null;
  } catch (e) {
    return isKind(e, "integrity") ? `${errorMessage(e)}${getT().cloud.notices.localUnchanged}` : errorMessage(e);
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

/** The dot beside a save state; its words are `t.cloud.states`. */
export const STATE_TONE: Record<SaveState, "ok" | "warn" | "idle"> = {
  upToDate: "ok",
  changed: "warn",
  neverBackedUp: "warn",
  noFiles: "idle",
  noPaths: "idle",
};

const DATE_TIME: Intl.DateTimeFormatOptions = { day: "numeric", month: "short", hour: "2-digit", minute: "2-digit" };

/** `"az önce"`, `"12 dakika önce"`, `"3 saat önce"`, then a short date-time (in the interface language). */
export function formatAgo(unixSecs: number | null): string {
  const t = getT().cloud.time;
  if (unixSecs === null) return t.never;
  const diff = Math.floor(Date.now() / 1000) - unixSecs;
  if (diff < 60) return t.justNow;
  const relative = relativeFormat();
  // Intl puts no-break / narrow spaces in its output; one plain space reads (and truncates) cleanly.
  const clean = (text: string) => text.replace(/\s+/g, " ").trim();
  if (diff < 3600) return clean(relative.format(-Math.floor(diff / 60), "minute"));
  if (diff < 86_400) return clean(relative.format(-Math.floor(diff / 3600), "hour"));
  return clean(dateFormat(DATE_TIME).format(new Date(unixSecs * 1000)));
}

export function formatDateTime(unixSecs: number): string {
  return dateFormat(DATE_TIME).format(new Date(unixSecs * 1000));
}

