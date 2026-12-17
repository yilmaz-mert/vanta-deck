/**
 * Removing an installed game: the one whose dialog is open, the one at work
 * and how the last try ended. App-wide, because the game's page and its table
 * row go away with the game while the dialog still has something to say, and
 * the work goes on after the dialog is closed. Read with selectors.
 */
import { create } from "zustand";
import { getT } from "@/i18n";
import { formatBytes } from "@/lib/format";
import { errorMessage, type Game, IpcCallError, ipc, type UninstallMethod, type UninstallPlan, type UninstallReport } from "@/lib/tauri";
import { endOf, type UninstallEnd } from "@/lib/uninstall-rules";
import { attemptDone } from "./library";
import { notify } from "./notices";
import { refreshCompleted } from "./torrents";
import { useUiStore } from "./ui-store";

export type UninstallTarget = Pick<Game, "id" | "title" | "installDir">;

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

export function openUninstall({ id, title, installDir }: UninstallTarget): void {
  useUninstall.setState({ target: { id, title, installDir } });
}

/** A running removal goes on; what was decided or failed is forgotten. */
export function closeUninstall(): void {
  useUninstall.setState({ target: null, ended: null, failure: null });
}

const isShown = (gameId: string) => useUninstall.getState().target?.id === gameId;

/** The game left the library: its page has nothing to show any more. */
function leavePage(gameId: string): void {
  if (useUiStore.getState().detailGameId === gameId) useUiStore.getState().closeGame();
}

export async function startUninstall(game: UninstallTarget, plan: UninstallPlan, keepRecord: boolean): Promise<void> {
  if (useUninstall.getState().working !== null) return;
  const { method } = plan;
  useUninstall.setState({ working: { gameId: game.id, method }, ended: null, failure: null });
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
      if (report.recordRemoved) leavePage(game.id);
      notify({
        tone: "success",
        title: method === "record" ? getT().library.detail.removed(game.title) : t.done(game.title),
        message: report.freedBytes > 0 ? t.freed(formatBytes(report.freedBytes)) : undefined,
      });
      return;
    }
    // Only for the dialog that is open: the next one reads the folder anew.
    if (shown) useUninstall.setState({ ended: { gameId: game.id, end, report } });
    else notify({ tone: "info", title: end === "kept" ? t.stillThere(game.title) : t.leftoverTitle(game.title), message: end === "kept" ? undefined : t.leftoverLater });
  } catch (e) {
    // "No" on the UAC prompt is the user's choice, not a failure.
    const declined = e instanceof IpcCallError && e.kind === "elevationCancelled";
    const failure = { gameId: game.id, declined, message: errorMessage(e) };
    const shown = isShown(game.id);
    useUninstall.setState({ working: null, failure: shown ? failure : null });
    if (!shown) notify({ tone: declined ? "info" : "error", title: getT().library.uninstall.failed(game.title), message: failure.message });
  }
}

/** What is left on the disk stays; only the library forgets the game. */
export async function forgetGame(game: UninstallTarget): Promise<boolean> {
  const done = await attemptDone(getT().library.detail.removeFailed, () => ipc.library.remove(game.id));
  if (!done) return false;
  closeUninstall();
  leavePage(game.id);
  notify({ tone: "success", title: getT().library.detail.removed(game.title) });
  return true;
}
