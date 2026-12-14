/**
 * Torrent client state shared by the shell: the downloads list (from
 * `vanta://torrent-progress`) and the preview waiting for the user's answer
 * (from `vanta://torrent-confirm`), which the global confirmation dialog shows.
 * Read with selectors.
 */
import { create } from "zustand";
import {
  errorMessage,
  events,
  ipc,
  type TorrentInspectSource,
  type TorrentInspectUpdate,
  type TorrentRow,
  type TorrentSettings,
  type TorrentSettingsInput,
} from "@/lib/tauri";
import { formatSpeed } from "@/lib/format";
import { pushSample, sampleOf, type SpeedSample, sessionDelta } from "@/lib/speed-history";
import { formatBytes } from "./library";
import { notify } from "./notices";

interface TorrentsState {
  /** `null` until the first load. */
  rows: TorrentRow[] | null;
  /** The preview on screen; `null` = no dialog. */
  confirm: TorrentInspectUpdate | null;
  adding: boolean;
  /** Folder, seeding and speed limits; `null` until loaded. */
  settings: TorrentSettings | null;
  /** The last 60 seconds of combined speed, one sample per progress event. */
  history: SpeedSample[];
  /** Bytes downloaded and downloads completed since the app started. */
  session: { bytes: number; completed: number };
}

export const useTorrents = create<TorrentsState>()(() => ({
  rows: null,
  confirm: null,
  adding: false,
  settings: null,
  history: [],
  session: { bytes: 0, completed: 0 },
}));

/** Loads the settings once per call site that needs them; failures are reported. */
export function loadTorrentSettings(): void {
  if (useTorrents.getState().settings) return;
  ipc.torrents
    .settings()
    .then((settings) => useTorrents.setState((s) => ({ settings: s.settings ?? settings })))
    .catch((e: unknown) => notify({ tone: "error", title: "İndirme ayarları okunamadı", message: errorMessage(e) }));
}

/** Saves the given fields on top of the current settings; `false` (and a notice) on failure. */
export async function updateTorrentSettings(patch: Partial<TorrentSettingsInput>): Promise<boolean> {
  const current = useTorrents.getState().settings;
  if (!current) return false;
  try {
    const settings = await ipc.torrents.setSettings({
      downloadDir: current.isDefault ? null : current.downloadDir,
      seedOnComplete: current.seedOnComplete,
      downloadLimitKbps: current.downloadLimitKbps,
      uploadLimitKbps: current.uploadLimitKbps,
      ...patch,
    });
    useTorrents.setState({ settings });
    return true;
  } catch (e) {
    notify({ tone: "error", title: "Ayar kaydedilemedi", message: errorMessage(e) });
    return false;
  }
}

/** `Sınırsız`, `512 KB/sn` or `5 MB/sn`. */
export function formatLimit(kbps: number | null): string {
  if (kbps === null || kbps === 0) return "Sınırsız";
  return kbps % 1024 === 0 ? `${kbps / 1024} MB/sn` : `${kbps} KB/sn`;
}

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

/** Still on its way: nothing left to fetch means it is done. */
function isDownloading(row: TorrentRow): boolean {
  return row.status === "downloading" || (row.status === "checking" && row.progressBytes < row.totalBytes);
}

/**
 * Says so once when a download that was running is now complete. Rows already
 * complete when the app started (`before` is `null` or lacks them) stay quiet.
 */
function announceFinished(before: TorrentRow[] | null, after: TorrentRow[]): void {
  if (!before) return;
  const running = new Map(before.filter(isDownloading).map((r) => [r.id, r]));
  for (const row of after) {
    if (!running.has(row.id) || row.status === "error" || row.totalBytes === 0) continue;
    if (row.progressBytes >= row.totalBytes) notify({ tone: "success", title: `İndirme tamamlandı: ${row.name}` });
  }
}

/** Number of downloads in progress and their combined speed (bytes/s). */
export function summarize(rows: TorrentRow[] | null): { active: number; speed: number } {
  let active = 0;
  let speed = 0;
  for (const row of rows ?? []) {
    if (row.status !== "downloading") continue;
    active += 1;
    speed += row.downloadSpeed;
  }
  return { active, speed };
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
  void events.onTorrentProgress((rows) => {
    const before = useTorrents.getState().rows;
    announceFinished(before, rows);
    const delta = sessionDelta(before, rows);
    useTorrents.setState((s) => ({
      rows,
      // No torrents left: the next download starts a fresh 60-second axis.
      history: rows.length === 0 ? [] : pushSample(s.history, sampleOf(rows)),
      session: { bytes: s.session.bytes + delta.bytes, completed: s.session.completed + delta.completed },
    }));
  });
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

/** Starts the confirmed download; `destination` null = the settings' folder, `selectedFiles` null = every file. */
export async function confirmDownload(destination: string | null, selectedFiles: number[] | null = null): Promise<void> {
  const current = useTorrents.getState().confirm;
  if (!current || current.state !== "ready" || useTorrents.getState().adding) return;
  useTorrents.setState({ adding: true });
  try {
    await ipc.torrents.add(current.id, destination, selectedFiles);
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

/** One word for the engine band and the tray: what the torrent client is doing. */
export function torrentStateText(rows: TorrentRow[] | null): string {
  const { active, speed } = summarize(rows);
  if (active > 0) return `${active} indiriyor · ${formatSpeed(speed)}`;
  if ((rows ?? []).some((r) => r.status === "paused")) return "duraklatıldı";
  return "boşta";
}
