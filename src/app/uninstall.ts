/**
 * Removing a game, from the disk or only from the library: the one whose
 * dialog is open, the one at work and how the last try ended. Also says when
 * a game left by itself (removed in Steam). App-wide, because the game's page and its table
 * row go away with the game while the dialog still has something to say, and
 * the work goes on after the dialog is closed. Read with selectors.
 */
import { create } from "zustand";
import { getT } from "@/i18n";
import { formatBytes } from "@/lib/format";
import { type CompletedDownload, errorMessage, events, type Game, IpcCallError, ipc, type LibraryPresence, type UninstallMethod, type UninstallPlan, type UninstallReport } from "@/lib/tauri";
import { endAfter, endOf, type UninstallEnd, whatStayed } from "@/lib/uninstall-rules";
import { useCloud, watchCloudGames } from "./cloud";
import { forgetDraft } from "./extras-drafts";
import { attempt, attemptDone } from "./library";
import { type Notice, notify } from "./notices";
import { refreshCompleted } from "./torrents";
import { useUiStore } from "./ui-store";

export type UninstallTarget = Pick<Game, "id" | "title" | "installDir" | "steamAppId" | "store" | "coverPath">;

interface UninstallState {
  /** The game whose dialog is open. */
  target: UninstallTarget | null;
  /** One removal at a time, with what goes: the dialog may be closed and opened again meanwhile. */
  working: { gameId: string; method: UninstallMethod; bytes: number; setups: readonly CompletedDownload[] } | null;
  /** The game of which only the setup files are being deleted. */
  wiping: string | null;
  /**
   * The last try left something to decide. `freed`: by all the tries since the
   * dialog opened. `setups`: files the user agreed to delete that wait for the
   * game to be gone.
   */
  ended: { gameId: string; end: UninstallEnd; report: UninstallReport; freed: number; setups: readonly CompletedDownload[] } | null;
  /** The last try did not start. `partly`: or its drive went away in the middle of it. */
  failure: { gameId: string; declined: boolean; partly: boolean; message: string } | null;
  /** Counts removals that changed the disk; what measures it follows this. */
  finished: number;
}

export const useUninstall = create<UninstallState>()(() => ({ target: null, working: null, wiping: null, ended: null, failure: null, finished: 0 }));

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

export function openUninstall({ id, title, installDir, steamAppId, store, coverPath }: UninstallTarget): void {
  useUninstall.setState({ target: { id, title, installDir, steamAppId, store, coverPath } });
}

/** A running removal goes on; what was decided or failed is forgotten. */
export function closeUninstall(): void {
  useUninstall.setState({ target: null, ended: null, failure: null });
}

/** The box of the setup files, after a try that left them: what the user last said counts when the game is gone. */
export function agreeSetups(setups: readonly CompletedDownload[]): void {
  useUninstall.setState((s) => (s.ended ? { ended: { ...s.ended, setups } } : s));
}

/** Why something of the game is still there, after Vanta deleted its folder. */
function whyStayed(report: UninstallReport): string {
  const r = getT().remove;
  const words = { held: () => r.why.held, refused: () => r.why.refused, links: r.links };
  return whatStayed(report)
    .map(({ why, count }) => `${words[why](count)}.`)
    .join(" ");
}

const isShown = (gameId: string) => useUninstall.getState().target?.id === gameId;

/** The game left the library: its page and its saves' row have nothing to show any more. */
function leavePage(gameId: string): void {
  if (useUiStore.getState().detailGameId === gameId) useUiStore.getState().closeGame();
  const cloud = useCloud.getState();
  if (cloud.games !== null) void cloud.refreshGames();
}

const freedLine = (bytes: number): string | undefined => (bytes > 0 ? getT().remove.freed(formatBytes(bytes)) : undefined);

/** Deletes the files of finished downloads; one that stays says why and stops nothing. Answers what was freed and how many went. */
async function wipeSetups(setups: readonly CompletedDownload[], one: (item: CompletedDownload) => Promise<number>): Promise<{ freed: number; gone: number }> {
  let [freed, gone] = [0, 0];
  for (const item of setups) {
    try {
      freed += await one(item);
      gone += 1;
    } catch (e) {
      notify({ tone: "error", title: getT().remove.setupsFailed, message: errorMessage(e) });
    }
  }
  return { freed, gone };
}

/** Removes the game the way `plan` says, and with it the setup files the user ticked. */
export async function startUninstall(game: UninstallTarget, plan: UninstallPlan, setups: readonly CompletedDownload[] = []): Promise<void> {
  if (useUninstall.getState().working !== null) return;
  const { method } = plan;
  const last = useUninstall.getState().ended;
  const before = last?.gameId === game.id ? last : null;
  // Only the entry goes: that takes no time, and what the dialog shows stays until it is done.
  useUninstall.setState((s) => ({ working: { gameId: game.id, method, bytes: plan.bytes, setups }, ended: method === "record" ? s.ended : null, failure: null }));
  try {
    const report = await ipc.library.uninstall(game.id, plan.folder, method);
    const end = endAfter(before?.end ?? null, endOf(method, report));
    // Only once the game itself went, or most of it: a closed uninstaller leaves both.
    const went = report.gone || end === "stuck";
    const wiped = went ? await wipeSetups(setups, (item) => ipc.torrents.removeCompleted(item.id, true)) : { freed: 0, gone: 0 };
    const freed = (before?.freed ?? 0) + report.freedBytes + wiped.freed;
    const shown = isShown(game.id);
    const t = getT().library.uninstall;
    const r = getT().remove;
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
      notify({ tone: "success", title: method === "record" ? r.list.done(game.title) : r.done(game.title), message: freedLine(freed) });
      return;
    }
    // Only for the dialog that is open: the next one reads the folder anew.
    if (shown) useUninstall.setState({ ended: { gameId: game.id, end, report, freed, setups: went ? [] : setups } });
    else if (end === "kept") notify({ tone: "info", title: t.stillThere(game.title) });
    else if (end === "untouched") notify({ tone: "error", title: t.failed(game.title), message: whyStayed(report) });
    else notify({ tone: "info", title: t.leftoverTitle(game.title), message: end === "stuck" ? whyStayed(report) : t.leftoverLater });
  } catch (e) {
    // "No" on the UAC prompt is the user's choice, not a failure.
    const declined = e instanceof IpcCallError && e.kind === "elevationCancelled";
    const partly = e instanceof IpcCallError && e.coded?.code === "uninstall.driveMissing";
    const failure = { gameId: game.id, declined, partly, message: errorMessage(e) };
    const shown = isShown(game.id);
    // What an earlier try left is still there.
    useUninstall.setState({ working: null, ended: shown && before ? { ...before, setups } : null, failure: shown ? failure : null });
    if (!shown) notify({ tone: declined ? "info" : "error", title: getT().library.uninstall.failed(game.title), message: failure.message });
  }
}

/** Only the setup files go; the game stays. */
export async function deleteSetups(game: UninstallTarget, setups: readonly CompletedDownload[]): Promise<void> {
  if (useUninstall.getState().wiping !== null) return;
  useUninstall.setState({ wiping: game.id });
  const { freed, gone } = await wipeSetups(setups, async (item) => (await ipc.torrents.deleteSetup(item.id)).freed);
  useUninstall.setState({ wiping: null });
  refreshCompleted();
  if (gone > 0) notify({ tone: "success", title: getT().remove.setupsDone, message: freedLine(freed) });
  if (gone === setups.length && isShown(game.id)) closeUninstall();
}

/** What is left on the disk stays; only the library forgets the game. `whole`: its files are all there, which is worth saying. */
export async function forgetGame(game: UninstallTarget, whole: boolean): Promise<boolean> {
  const done = await attemptDone(getT().remove.list.failed, () => ipc.library.remove(game.id));
  if (!done) return false;
  forgetDraft(game.id);
  closeUninstall();
  leavePage(game.id);
  const { list } = getT().remove;
  notify({ tone: "success", title: list.done(game.title), message: whole ? list.doneNote : undefined });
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
