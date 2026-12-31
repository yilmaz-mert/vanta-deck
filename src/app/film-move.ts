/**
 * "Başka klasörden al": one film or series the PC has already, moved into the
 * film folder. App-wide: the move goes on, and is announced, after Settings is
 * closed. Read with selectors.
 */
import { create } from "zustand";
import { getT } from "@/i18n";
import { dialogs, errorMessage, events, type FilmFolder, type GameMoveProgress, IpcCallError, ipc } from "@/lib/tauri";
import { notify } from "./notices";

interface FilmMoveState {
  /** The picked folder is being looked at. */
  looking: boolean;
  /** The folder asked about or being moved; `null` = none. */
  film: FilmFolder | null;
  moving: boolean;
  /** `null` until the first event (a move on the same drive sends none). */
  progress: GameMoveProgress | null;
  cancelling: boolean;
  /** Why the last try did not happen, shown in the dialog. */
  failure: { cancelled: boolean; message: string } | null;
  /** The dialog is on screen: it shows a failure itself. */
  open: boolean;
}

const NONE: FilmMoveState = { looking: false, film: null, moving: false, progress: null, cancelling: false, failure: null, open: false };

export const useFilmMove = create<FilmMoveState>()(() => NONE);

let listening = false;
/** The look whose answer counts: one that was left may still come back. */
let look = 0;

function listen(): void {
  if (listening) return;
  listening = true;
  void events.onFilmMove((progress) => useFilmMove.setState((s) => (s.moving ? { progress } : s)));
}

/** Lets the user pick a folder and asks about it; while one is moved, shows that. */
export async function askFilm(): Promise<void> {
  const state = useFilmMove.getState();
  if (state.looking) return;
  if (state.moving) return useFilmMove.setState({ open: true });
  const t = getT().torrent.filmMove;
  const source = await dialogs.pickFolder(t.pick);
  if (!source) return;
  const mine = ++look;
  useFilmMove.setState({ ...NONE, looking: true });
  try {
    const film = await ipc.torrents.filmLook(source);
    if (mine === look) useFilmMove.setState({ ...NONE, film, open: true });
  } catch (e) {
    if (mine !== look) return;
    useFilmMove.setState(NONE);
    notify({ tone: "error", title: t.refused, message: errorMessage(e) });
  }
}

/** The dialog or Settings closed: a running move goes on, a question is dropped. */
export function leaveFilm(): void {
  look += 1;
  useFilmMove.setState((s) => (s.moving ? { open: false } : NONE));
}

export async function takeFilm(): Promise<void> {
  const { film, moving } = useFilmMove.getState();
  if (film === null || moving) return;
  listen();
  useFilmMove.setState({ moving: true, progress: null, cancelling: false, failure: null });
  try {
    const taken = await ipc.torrents.filmTake(film.source);
    const t = getT();
    useFilmMove.setState(NONE);
    notify({
      tone: taken.leftover === null ? "success" : "info",
      title: t.library.move.doneTitle(film.name),
      message: taken.leftover === null ? t.torrent.filmMove.done(taken.folder) : t.torrent.ready.leftover(taken.leftover),
    });
  } catch (e) {
    const cancelled = e instanceof IpcCallError && e.coded?.code === "move.cancelled";
    const message = errorMessage(e);
    if (useFilmMove.getState().open) {
      useFilmMove.setState({ moving: false, progress: null, cancelling: false, failure: { cancelled, message } });
      return;
    }
    useFilmMove.setState(NONE);
    const t = getT();
    notify({ tone: cancelled ? "info" : "error", title: cancelled ? t.library.move.cancelled : t.torrent.filmMove.failed, message });
  }
}

export async function cancelFilm(): Promise<void> {
  const { moving, cancelling } = useFilmMove.getState();
  if (!moving || cancelling) return;
  useFilmMove.setState({ cancelling: true });
  try {
    await ipc.torrents.filmCancel();
  } catch (e) {
    // It may have ended in the meantime: then there is nothing to report.
    if (!useFilmMove.getState().moving) return;
    useFilmMove.setState({ cancelling: false });
    notify({ tone: "error", title: getT().library.move.cancelFailed, message: errorMessage(e) });
  }
}
