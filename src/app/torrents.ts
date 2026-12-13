/**
 * Torrent client state shared by the shell: the downloads list (from
 * `vanta://torrent-progress`) and the preview waiting for the user's answer
 * (from `vanta://torrent-confirm`), which the global confirmation dialog shows.
 * Read with selectors.
 */
import { create } from "zustand";
import { errorMessage, events, ipc, type TorrentInspectSource, type TorrentInspectUpdate, type TorrentRow } from "@/lib/tauri";
import { formatBytes } from "./library";
import { notify } from "./notices";

interface TorrentsState {
  /** `null` until the first load. */
  rows: TorrentRow[] | null;
  /** The preview on screen; `null` = no dialog. */
  confirm: TorrentInspectUpdate | null;
  adding: boolean;
}

export const useTorrents = create<TorrentsState>()(() => ({ rows: null, confirm: null, adding: false }));

/** Cancels a preview Rust still holds (id `0` only reports an error; a failed one is gone). */
function cancelHeld(update: TorrentInspectUpdate | null): void {
  if (update && update.id !== 0 && update.state !== "failed") {
    void ipc.torrents.cancelInspect(update.id).catch(() => {});
  }
}

/** A newer preview replaces the one on screen; the older one is cancelled in Rust. */
function showUpdate(update: TorrentInspectUpdate): void {
  const current = useTorrents.getState().confirm;
  if (current?.id !== update.id) cancelHeld(current);
  useTorrents.setState({ confirm: update, adding: false });
}

let initialized = false;

/** Idempotent: loads the list and follows the Rust events. */
export function ensureTorrents(): void {
  if (initialized) return;
  initialized = true;
  ipc.torrents
    .list()
    .then((rows) => useTorrents.setState((s) => ({ rows: s.rows ?? rows })))
    .catch(() => useTorrents.setState((s) => ({ rows: s.rows ?? [] })));
  void events.onTorrentProgress((rows) => useTorrents.setState({ rows }));
  void events.onTorrentConfirm(showUpdate);
}

/** Opens the confirmation dialog for a pasted magnet or a picked `.torrent`. */
export async function previewTorrent(source: TorrentInspectSource): Promise<boolean> {
  try {
    await ipc.torrents.inspect(source);
    return true;
  } catch (e) {
    notify({ tone: "error", title: "Torrent önizlenemedi", message: errorMessage(e) });
    return false;
  }
}

/** Closes the dialog; a preview still open in Rust is cancelled. */
export function closeConfirm(): void {
  cancelHeld(useTorrents.getState().confirm);
  useTorrents.setState({ confirm: null, adding: false });
}

/** Starts the confirmed download; `destination` null = the settings' folder. */
export async function confirmDownload(destination: string | null): Promise<void> {
  const current = useTorrents.getState().confirm;
  if (!current || current.state !== "ready" || useTorrents.getState().adding) return;
  useTorrents.setState({ adding: true });
  try {
    await ipc.torrents.add(current.id, destination);
    useTorrents.setState({ confirm: null, adding: false });
    notify({ tone: "success", title: "İndirme başladı", message: current.preview.name });
  } catch (e) {
    // The preview is used up either way; the dialog shows why.
    useTorrents.setState({
      confirm: { id: current.id, title: current.title, state: "failed", message: errorMessage(e) },
      adding: false,
    });
  }
}

/** `formatBytes`, except that sizes and speeds under 1 KB (also `0`) stay exact. */
export function formatSize(bytes: number): string {
  return bytes < 1024 ? `${bytes} B` : formatBytes(bytes);
}

/** `45 sn`, `12 dk`, `3 sa 5 dk`, `2 gün`. */
export function formatEta(secs: number): string {
  if (secs < 60) return `${Math.max(1, Math.round(secs))} sn`;
  const mins = Math.round(secs / 60);
  if (mins < 60) return `${mins} dk`;
  const hours = Math.floor(mins / 60);
  if (hours < 48) return mins % 60 === 0 ? `${hours} sa` : `${hours} sa ${mins % 60} dk`;
  return `${Math.round(hours / 24)} gün`;
}
