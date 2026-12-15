/**
 * Torrent client state shared by the shell: the downloads list (from
 * `vanta://torrent-progress`), finished downloads out of the engine (from
 * `vanta://torrent-completed`), the repack installer (`vanta://install-*`)
 * and the preview waiting for the user's answer (from
 * `vanta://torrent-confirm`), which the global confirmation dialog shows.
 * Read with selectors.
 */
import { create } from "zustand";
import {
  type CompletedDownload,
  type CompletedUpdate,
  errorMessage,
  events,
  type InstallProgress,
  ipc,
  type TorrentInspectSource,
  type TorrentInspectUpdate,
  type TorrentRow,
  type TorrentSettings,
  type TorrentSettingsInput,
  type VerifyUpdate,
} from "@/lib/tauri";
import { getT } from "@/i18n";
import { formatSpeed } from "@/lib/format";
import { justEnded, mergeInstall } from "@/lib/install-progress";
import { pushSample, sampleOf, type SpeedSample, sessionDelta } from "@/lib/speed-history";
import { formatBytes } from "./library";
import { type Notice, notify } from "./notices";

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
  /** Finished downloads out of the engine, newest first; `null` until loaded. */
  completed: CompletedDownload[] | null;
  /** The repack installer started from the app (running or just closed). */
  install: InstallProgress | null;
  /** The MD5 check in progress, if any. */
  verify: VerifyUpdate | null;
}

export const useTorrents = create<TorrentsState>()(() => ({
  rows: null,
  confirm: null,
  adding: false,
  settings: null,
  history: [],
  session: { bytes: 0, completed: 0 },
  completed: null,
  install: null,
  verify: null,
}));

/** Loads the settings once per call site that needs them; failures are reported. */
export function loadTorrentSettings(): void {
  if (useTorrents.getState().settings) return;
  ipc.torrents
    .settings()
    .then((settings) => useTorrents.setState((s) => ({ settings: s.settings ?? settings })))
    .catch((e: unknown) => notify({ tone: "error", title: getT().torrent.notices.settingsReadFailed, message: errorMessage(e) }));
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
    notify({ tone: "error", title: getT().torrent.notices.settingSaveFailed, message: errorMessage(e) });
    return false;
  }
}

/** `Sınırsız`, `512 KB/sn` or `5 MB/sn` (in the interface language). */
export function formatLimit(kbps: number | null): string {
  const t = getT();
  if (kbps === null || kbps === 0) return t.torrent.unlimited;
  return kbps % 1024 === 0 ? `${kbps / 1024} MB/${t.common.perSecond}` : `${kbps} KB/${t.common.perSecond}`;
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
    if (row.progressBytes >= row.totalBytes) notify({ tone: "success", title: getT().torrent.notices.finished(row.name) });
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
  ipc.torrents
    .completed()
    .then((completed) => useTorrents.setState((s) => ({ completed: s.completed ?? completed })))
    .catch(() => useTorrents.setState((s) => ({ completed: s.completed ?? [] })));
  void events.onTorrentCompleted(applyCompleted);
  ipc.torrents
    .installStatus()
    .then((install) => {
      if (install) useTorrents.setState((s) => ({ install: mergeInstall(s.install, install) }));
    })
    .catch(() => {});
  void events.onInstallProgress(receiveInstall);
  void events.onInstallVerify((verify) => useTorrents.setState({ verify }));
}

/** A finished download left the engine: the list is replaced; ones the app watched finish are announced once. */
function applyCompleted(update: CompletedUpdate): void {
  const n = getT().torrent.notices;
  for (const name of update.justFinished) notify({ tone: "success", title: n.finished(name), message: n.finishedHint });
  useTorrents.setState((s) => ({
    completed: update.items,
    session: { ...s.session, completed: s.session.completed + update.justFinished.length },
  }));
}

/**
 * Every installer snapshot (event, command reply or status read) goes through
 * here: an older one never replaces a newer one, and the end of a run is
 * announced once.
 */
export function receiveInstall(progress: InstallProgress): void {
  const before = useTorrents.getState().install;
  const kept = mergeInstall(before, progress);
  if (kept === before) return;
  if (justEnded(before, kept) && !kept.dismissed) notify(installEnded(kept));
  useTorrents.setState({ install: kept });
}

/** The notice for an installer run that just ended, by how it ended. */
function installEnded(progress: InstallProgress): Omit<Notice, "id"> {
  const n = getT().torrent.notices;
  switch (progress.phase) {
    case "completed":
      return { tone: "success", title: n.installCompleted, message: n.installCompletedHint(progress.name) };
    case "cancelled":
      return { tone: "info", title: n.installCancelled, message: n.installCancelledHint(progress.name) };
    case "failed":
      return { tone: "error", title: n.installFailed, message: n.installFailedHint(progress.name, String(progress.exitCode ?? "?")) };
    default:
      return { tone: "info", title: n.installClosed, message: n.installClosedHint(progress.name) };
  }
}

/** "Dosya kilidini bırak": a finished torrent leaves the engine (files kept). */
export async function releaseTorrent(id: number): Promise<CompletedDownload | null> {
  try {
    const done = await ipc.torrents.release(id);
    notify({ tone: "success", title: getT().torrent.notices.released, message: getT().torrent.notices.releasedHint(done.name) });
    return done;
  } catch (e) {
    notify({ tone: "error", title: getT().torrent.notices.releaseFailed, message: errorMessage(e) });
    return null;
  }
}

/** Opens the confirmation dialog for a pasted magnet or a picked `.torrent`. */
export async function previewTorrent(source: TorrentInspectSource): Promise<boolean> {
  try {
    await ipc.torrents.inspect(source);
    return true;
  } catch (e) {
    notify({ tone: "error", title: getT().torrent.notices.previewFailed, message: errorMessage(e) });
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
    notify({ tone: "success", title: getT().torrent.notices.started, message: current.preview.name });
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

/** `45 sn`, `12 dk`, `3 sa 5 dk`, `2 gün` (in the interface language). */
export function formatEta(secs: number): string {
  const t = getT().torrent.eta;
  if (secs < 60) return t.seconds(Math.max(1, Math.round(secs)));
  const mins = Math.round(secs / 60);
  if (mins < 60) return t.minutes(mins);
  const hours = Math.floor(mins / 60);
  if (hours < 48) return mins % 60 === 0 ? t.hours(hours) : t.hoursMinutes(hours, mins % 60);
  return t.days(Math.round(hours / 24));
}

/** One word for the engine band and the tray: what the torrent client is doing. */
export function torrentStateText(rows: TorrentRow[] | null): string {
  const { active, speed } = summarize(rows);
  const t = getT().torrent.engine;
  if (active > 0) return t.downloading(active, formatSpeed(speed));
  if ((rows ?? []).some((r) => r.status === "paused")) return t.paused;
  return t.idle;
}
