/**
 * Removing a game, from the disk or only from the library: the one whose
 * dialog is open, the one at work and how the last try ended. Also says when
 * a game left by itself (removed in Steam). App-wide, because the game's page and its table
 * row go away with the game while the dialog still has something to say, and
 * the work goes on after the dialog is closed. Read with selectors.
 */
import { create } from "zustand";
import { formatCount, getT } from "@/i18n";
import { formatBytes } from "@/lib/format";
import { errorMessage, events, type Game, IpcCallError, ipc, type LibraryPresence, type UninstallMethod, type UninstallPlan, type UninstallReport } from "@/lib/tauri";
import { endOf, type UninstallEnd, whatStayed } from "@/lib/uninstall-rules";
import { useCloud, watchCloudGames } from "./cloud";
import { forgetDraft } from "./extras-drafts";
import { attempt, attemptDone } from "./library";
import { type Notice, notify } from "./notices";
import { refreshCompleted } from "./torrents";
import { useUiStore } from "./ui-store";

export type UninstallTarget = Pick<Game, "id" | "title" | "installDir" | "steamAppId" | "store">;

interface UninstallState {
  /** The game whose dialog is open. */
  target: UninstallTarget | null;
  /** One removal at a time. */
  working: { gameId: string; method: UninstallMethod } | null;
  /** The last try left something to decide. */
  ended: { gameId: string; end: UninstallEnd; report: UninstallReport } | null;
  /** The last try did not start. */
  failure: { gameId: string; declined: boolean; message: string } | null;
  /** Counts removals that changed the disk; what measures it follows this. */
  finished: number;
}

export const useUninstall = create<UninstallState>()(() => ({ target: null, working: null, ended: null, failure: null, finished: 0 }));

// The open dialog says whether the saves are backed up: it follows the
// cloud list like a page that shows it (a backup from the dialog updates it).
let releaseCloud: (() => void) | null = null;
useUninstall.subscribe((s) => {
  if (s.target !== null && releaseCloud === null) releaseCloud = watchCloudGames();
  else if (s.target === null && releaseCloud !== null) {
    releaseCloud();
    releaseCloud = null;
  }
});

export function openUninstall({ id, title, installDir, steamAppId, store }: UninstallTarget): void {
  useUninstall.setState({ target: { id, title, installDir, steamAppId, store } });
}

/** A running removal goes on; what was decided or failed is forgotten. */
export function closeUninstall(): void {
  useUninstall.setState({ target: null, ended: null, failure: null });
}

/** Why something of the game is still there, after Vanta deleted its folder. */
export function whyStayed(report: UninstallReport): string {
  const { stayed } = getT().library.uninstall;
  return whatStayed(report)
    .map(({ why, count }) => stayed[why](formatCount(count), count))
    .join(" ");
}

const isShown = (gameId: string) => useUninstall.getState().target?.id === gameId;

/** The game left the library: its page and its saves' row have nothing to show any more. */
function leavePage(gameId: string): void {
  if (useUiStore.getState().detailGameId === gameId) useUiStore.getState().closeGame();
  const cloud = useCloud.getState();
  if (cloud.games !== null) void cloud.refreshGames();
}

export async function startUninstall(game: UninstallTarget, plan: UninstallPlan, keepRecord: boolean): Promise<void> {
  if (useUninstall.getState().working !== null) return;
  const { method } = plan;
  // Only the entry goes: that takes no time, and what the dialog shows stays until it is done.
  useUninstall.setState((s) => ({ working: { gameId: game.id, method }, ended: method === "record" ? s.ended : null, failure: null }));
  try {
    const report = await ipc.library.uninstall(game.id, plan.folder, method, keepRecord);
    const end = endOf(method, report);
    const shown = isShown(game.id);
    const t = getT().library.uninstall;
    useUninstall.setState((s) => ({ working: null, finished: end === "handedOver" || end === "kept" ? s.finished : s.finished + 1 }));
    if (end === "handedOver") {
      if (shown) closeUninstall();
      notify({ tone: "info", title: method === "steam" ? t.steamOpened : t.windowsOpened, message: t.handedOverHint });
      return;
    }
    if (end !== "kept") refreshCompleted();
    if (end === "done") {
      if (shown) closeUninstall();
      if (report.recordRemoved) {
        forgetDraft(game.id);
        leavePage(game.id);
      }
      notify({
        tone: "success",
        title: method === "record" && report.recordRemoved ? getT().library.detail.removed(game.title) : t.done(game.title),
        message: report.freedBytes > 0 ? t.freed(formatBytes(report.freedBytes)) : undefined,
      });
      return;
    }
    // Only for the dialog that is open: the next one reads the folder anew.
    if (shown) useUninstall.setState({ ended: { gameId: game.id, end, report } });
    else if (end === "kept") notify({ tone: "info", title: t.stillThere(game.title) });
    else if (end === "untouched") notify({ tone: "error", title: t.failed(game.title), message: whyStayed(report) });
    else notify({ tone: "info", title: t.leftoverTitle(game.title), message: end === "stuck" ? whyStayed(report) : t.leftoverLater });
  } catch (e) {
    // "No" on the UAC prompt is the user's choice, not a failure.
    const declined = e instanceof IpcCallError && e.kind === "elevationCancelled";
    const failure = { gameId: game.id, declined, message: errorMessage(e) };
    const shown = isShown(game.id);
    useUninstall.setState({ working: null, ended: null, failure: shown ? failure : null });
    if (!shown) notify({ tone: declined ? "info" : "error", title: getT().library.uninstall.failed(game.title), message: failure.message });
  }
}

/** What is left on the disk stays; only the library forgets the game. */
export async function forgetGame(game: UninstallTarget): Promise<boolean> {
  const done = await attemptDone(getT().library.detail.removeFailed, () => ipc.library.remove(game.id));
  if (!done) return false;
  forgetDraft(game.id);
  closeUninstall();
  leavePage(game.id);
  notify({ tone: "success", title: getT().library.detail.removed(game.title) });
  return true;
}

/** "Not a game": the library forgets it and later scans leave its folder out. */
export async function ignoreGame(game: UninstallTarget): Promise<boolean> {
  const left = await attempt(getT().library.ignore.failed, () => ipc.library.ignoreGame(game.id));
  if (!left) return false;
  forgetDraft(game.id);
  closeUninstall();
  leavePage(game.id);
  const t = getT().library.ignore;
  notify({ tone: "info", title: t.done(game.title), message: t.undoHint });
  return true;
}

// ── Games that leave (or come back) by themselves ────────────────────────

function onPresence(change: LibraryPresence): void {
  for (const game of change.gone) {
    if (isShown(game.id)) closeUninstall();
    leavePage(game.id);
  }
  if (change.gone.length > 0) useUninstall.setState((s) => ({ finished: s.finished + 1 }));
  for (const notice of presenceNotices(change)) notify(notice);
}

/** What games Steam removed or put back say (also while the window slept). */
export function presenceNotices({ gone, back }: LibraryPresence): Omit<Notice, "id">[] {
  const t = getT().library.presence;
  const names = (games: { title: string }[]) => games.map((g) => g.title).join(", ");
  const [left, came] = [gone[0], back[0]];
  return [
    ...(left ? [{ tone: "info" as const, title: gone.length === 1 ? t.gone(left.title) : t.goneMany(gone.length), message: gone.length === 1 ? t.goneHint : names(gone) }] : []),
    ...(came ? [{ tone: "success" as const, title: back.length === 1 ? t.back(came.title) : t.backMany(back.length), message: back.length === 1 ? t.backHint : names(back) }] : []),
  ];
}

let watching = false;

/** Main window: says which games Steam removed or installed again. Idempotent. */
export function ensurePresence(): void {
  if (watching) return;
  watching = true;
  // A window-lifetime subscription: this webview never unmounts its root.
  void events.onLibraryPresence(onPresence);
}
