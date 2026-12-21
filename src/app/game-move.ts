/**
 * The one game being moved to another folder, and how the last move ended.
 * App-wide: the move goes on (and is announced) after its dialog or page is
 * gone. Read with selectors.
 */
import { create } from "zustand";
import { getT } from "@/i18n";
import { STORE_NAME } from "@/lib/stores";
import { errorMessage, events, type Game, type GameMoveProgress, type GameMoveReport, IpcCallError, ipc } from "@/lib/tauri";
import { useLibrary } from "./library";
import { notify } from "./notices";

interface GameMoveState {
  /** The game being moved; `null` = none. */
  movingId: string | null;
  progress: GameMoveProgress | null;
  cancelling: boolean;
  /** The last finished move, until its summary is closed. */
  report: GameMoveReport | null;
  /** Why the last move did not happen, until the next try. */
  failure: { gameId: string; cancelled: boolean; message: string } | null;
  /** The game whose dialog is open: it shows the result itself, no notice needed. */
  viewing: string | null;
  /** Counts finished moves; what measures disks follows it. */
  finished: number;
}

export const useGameMove = create<GameMoveState>()(() => ({
  movingId: null,
  progress: null,
  cancelling: false,
  report: null,
  failure: null,
  viewing: null,
  finished: 0,
}));

let listening = false;

function listen(): void {
  if (listening) return;
  listening = true;
  void events.onGameMove((progress) =>
    // A last event may arrive after the answer: the move is over then.
    useGameMove.setState((s) => (s.movingId === progress.gameId ? { progress } : s)),
  );
}

export async function startGameMove(game: Pick<Game, "id" | "title">, targetParentDir: string): Promise<void> {
  if (useGameMove.getState().movingId !== null) return;
  listen();
  useGameMove.setState({ movingId: game.id, progress: null, cancelling: false, report: null, failure: null });
  const over = { movingId: null, progress: null, cancelling: false };
  try {
    const report = await ipc.library.moveGame(game.id, targetParentDir);
    useLibrary.getState().upsert(report.game);
    useGameMove.setState((s) => ({ ...over, report, finished: s.finished + 1 }));
    if (useGameMove.getState().viewing !== game.id) {
      const t = getT().library.move;
      const where = report.sourceCleanupWarning === null ? report.game.installDir : `${t.leftover} ${report.sourceCleanupWarning}`;
      const store = report.storeLaunchTurnedOff && report.game.store !== null ? STORE_NAME[report.game.store] : null;
      notify({
        tone: report.sourceCleanupWarning === null ? "success" : "info",
        title: t.doneTitle(game.title),
        message: store === null ? where : `${where} ${t.storeLaunchOff(store)}`,
      });
    }
  } catch (e) {
    const cancelled = e instanceof IpcCallError && e.coded?.code === "move.cancelled";
    const failure = { gameId: game.id, cancelled, message: errorMessage(e) };
    useGameMove.setState({ ...over, failure });
    if (useGameMove.getState().viewing !== game.id) {
      const t = getT().library.move;
      notify({ tone: cancelled ? "info" : "error", title: cancelled ? t.cancelled : t.failed, message: failure.message });
    }
  }
}

export async function cancelGameMove(): Promise<void> {
  const { movingId, cancelling } = useGameMove.getState();
  if (movingId === null || cancelling) return;
  useGameMove.setState({ cancelling: true });
  try {
    await ipc.library.cancelMove(movingId);
  } catch (e) {
    // It may have ended in the meantime: then there is nothing to report.
    if (useGameMove.getState().movingId !== movingId) return;
    useGameMove.setState({ cancelling: false });
    notify({ tone: "error", title: getT().library.move.cancelFailed, message: errorMessage(e) });
  }
}

/** The result of `gameId` was seen: the next open starts from the beginning. */
export function clearGameMove(gameId: string): void {
  useGameMove.setState((s) => ({
    report: s.report?.game.id === gameId ? null : s.report,
    failure: s.failure?.gameId === gameId ? null : s.failure,
  }));
}
