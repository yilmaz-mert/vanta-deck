/**
 * The one ready game (a finished download that needs no installer) being put
 * in its place. App-wide: the move goes on, and is announced, after its
 * dialog or page is gone. Read with selectors.
 */
import { create } from "zustand";
import { getT } from "@/i18n";
import { type CompletedDownload, errorMessage, events, type GameMoveProgress, IpcCallError, ipc } from "@/lib/tauri";
import { requestScan } from "./library";
import { notify } from "./notices";
import { libraryAction, useTorrents } from "./torrents";

interface ReadyMoveState {
  /** The finished download being moved; `null` = none. */
  movingId: number | null;
  /** `null` until the first event (a move on the same drive sends none). */
  progress: GameMoveProgress | null;
  cancelling: boolean;
  /** Why the last move did not happen, until the next try. */
  failure: { id: number; cancelled: boolean; message: string } | null;
  /** The download whose dialog is open: it shows a failure itself and goes on to the library when the user has to pick. */
  viewing: number | null;
}

export const useReadyMove = create<ReadyMoveState>()(() => ({
  movingId: null,
  progress: null,
  cancelling: false,
  failure: null,
  viewing: null,
}));

let listening = false;

function listen(): void {
  if (listening) return;
  listening = true;
  void events.onDownloadMove((progress) =>
    useReadyMove.setState((s) => (String(s.movingId) === progress.gameId ? { progress } : s)),
  );
}

/** Moves the game into `target`, or leaves it where it is (`null`); Rust then asks the library about it. */
export async function placeReady(item: Pick<CompletedDownload, "id" | "name">, target: string | null): Promise<boolean> {
  if (useReadyMove.getState().movingId !== null) return false;
  listen();
  useReadyMove.setState({ movingId: item.id, progress: null, cancelling: false, failure: null });
  const over = { movingId: null, progress: null, cancelling: false };
  useTorrents.setState({ placing: true });
  try {
    const placed = await ipc.torrents.placeReady(item.id, target);
    const t = getT();
    const here = useReadyMove.getState().viewing === item.id;
    useReadyMove.setState(over);
    const leftover = placed.leftover === null ? null : t.torrent.ready.leftover(placed.leftover);
    // Only the user can say which one it is: the preview opens for who still looks at the dialog.
    // Someone who went on to other things is not pulled out of them.
    const pickHere = here && placed.library === "pick";
    if (!pickHere || leftover !== null) {
      notify({
        tone: leftover === null ? "success" : "info",
        title: target === null ? t.torrent.ready.kept : t.library.move.doneTitle(item.name),
        message: leftover ?? t.torrent.auto.done[placed.library],
        action: pickHere ? undefined : libraryAction(placed.library, placed.gameId, placed.folder),
      });
    }
    if (pickHere) requestScan(placed.folder, true);
    return true;
  } catch (e) {
    const cancelled = e instanceof IpcCallError && e.coded?.code === "move.cancelled";
    const failure = { id: item.id, cancelled, message: errorMessage(e) };
    useReadyMove.setState({ ...over, failure });
    if (useReadyMove.getState().viewing !== item.id) {
      const t = getT();
      const failed = target === null ? t.torrent.ready.keepFailed : t.library.move.failed;
      notify({ tone: cancelled ? "info" : "error", title: cancelled ? t.library.move.cancelled : failed, message: failure.message });
    }
    return false;
  } finally {
    useTorrents.setState({ placing: false });
  }
}

export async function cancelReadyMove(): Promise<void> {
  const { movingId, cancelling } = useReadyMove.getState();
  if (movingId === null || cancelling) return;
  useReadyMove.setState({ cancelling: true });
  try {
    await ipc.torrents.cancelPlace(movingId);
  } catch (e) {
    // It may have ended in the meantime: then there is nothing to report.
    if (useReadyMove.getState().movingId !== movingId) return;
    useReadyMove.setState({ cancelling: false });
    notify({ tone: "error", title: getT().library.move.cancelFailed, message: errorMessage(e) });
  }
}
