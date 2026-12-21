/**
 * Torrent client state shared by the shell: the downloads list (from
 * `vanta://torrent-progress`), finished downloads out of the engine (from
 * `vanta://torrent-completed`), the repack installer (`vanta://install-*`)
 * and the preview waiting for the user's answer (from
 * `vanta://torrent-confirm`), which the global confirmation dialog shows.
 * Read with selectors.
 */
import { create } from "zustand";
import { useShallow } from "zustand/react/shallow";
import {
  type CompletedDownload,
  type CompletedUpdate,
  errorMessage,
  events,
  type InstallPlan,
  type InstallProgress,
  ipc,
  type SpeedSample,
  type TorrentInspectSource,
  type TorrentInspectUpdate,
  type TorrentRow,
  type TorrentSettings,
  type TorrentSettingsInput,
  type VerifyUpdate,
} from "@/lib/tauri";
import { getT } from "@/i18n";
import { type ChainNotice, chainNotices } from "@/lib/auto-install-notice";
import { formatSize, formatSpeed } from "@/lib/format";
import { justEnded, mergeInstall, wizardFailure } from "@/lib/install-progress";
import { finishedSince } from "@/lib/speed-history";
import { type DownloadSummary, summarizeDownloads } from "@/lib/torrent-summary";
import { requestScan } from "./library";
import { type Notice, notify } from "./notices";
import { useUiStore } from "./ui-store";

interface TorrentsState {
  /** `null` until the first load. */
  rows: TorrentRow[] | null;
  /** The preview on screen; `null` = no dialog. */
  confirm: TorrentInspectUpdate | null;
  adding: boolean;
  /** Folder, seeding and speed limits; `null` until loaded. */
  settings: TorrentSettings | null;
  /** The last 60 seconds of combined speed, as Rust measured them. */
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

export { formatEta, formatSize } from "@/lib/format";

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

/** Counts, speed and lead download — the same ones everywhere (`lib/torrent-summary`). */
export const useDownloadSummary = (): DownloadSummary => useTorrents(useShallow((s) => summarizeDownloads(s.rows)));

let initialized = false;

/** Idempotent: follows the Rust events, then loads the list. */
export function ensureTorrents(): void {
  if (initialized) return;
  initialized = true;
  void events
    .onTorrentProgress(({ rows, history, sessionBytes }) => {
      // Those that go on seeding; the others leave the list (`applyCompleted`).
      const finished = finishedSince(useTorrents.getState().rows, rows);
      for (const row of finished) notify({ tone: "success", title: getT().torrent.notices.finished(row.name), kind: "download", subject: row.name });
      useTorrents.setState((s) => ({
        rows,
        history,
        session: { bytes: sessionBytes, completed: s.session.completed + finished.length },
      }));
    })
    // Listening first: an unchanged list is not sent again, so one sent in
    // between would be missed for good.
    .then(() => ipc.torrents.list())
    .then((rows) => useTorrents.setState((s) => ({ rows: s.rows ?? rows })))
    .catch(() => useTorrents.setState((s) => ({ rows: s.rows ?? [] })));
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

/** Looks at the finished downloads' folders again. */
export function refreshCompleted(): void {
  ipc.torrents
    .completed()
    .then((completed) => useTorrents.setState({ completed }))
    .catch(() => {});
}

/**
 * A finished download left the engine (or its "Bitince kur" chain moved): the
 * list is replaced; ones the app watched finish, and chains that ended,
 * stopped or need the wizard, are announced once.
 */
function applyCompleted(update: CompletedUpdate): void {
  for (const notice of completedNotices(useTorrents.getState().completed, update)) notify(notice);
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
  if (justEnded(before, kept) && !kept.dismissed) notify({ ...installEnded(kept), kind: "install", subject: kept.name });
  useTorrents.setState({ install: kept });
}

/** Names the cause, never the exit code. */
function failureNotice(progress: InstallProgress): { title: string; message: string } {
  const t = getT().torrent;
  const stuck = progress.report?.unpackFailure ?? null;
  if (stuck) return { title: t.install.engine.unpackTitle, message: t.notices.installStuckHint(progress.name, stuck.archive) };
  const reason = progress.engine === "arc" ? t.install.engine.failed : wizardFailure(t.install, progress.exitCode);
  return { title: t.notices.installFailed, message: t.notices.installFailedHint(progress.name, reason) };
}

/**
 * What a finished-downloads update says: each download that just finished, and
 * each "Bitince kur" chain that moved on since `before` (also while the window slept).
 */
export function completedNotices(before: readonly CompletedDownload[] | null, update: CompletedUpdate): Omit<Notice, "id">[] {
  const n = getT().torrent.notices;
  return [
    ...update.justFinished.map((name): Omit<Notice, "id"> => ({ tone: "success", title: n.finished(name), message: n.finishedHint, kind: "download", subject: name })),
    ...chainNotices(before, update.items).map(({ item, notice }) => chainEnded(item, notice)),
  ];
}

/** How an installer run that ended while the window slept went; `null`: it still runs, or nobody follows it. */
export function installEndNotice(progress: InstallProgress): Omit<Notice, "id"> | null {
  if (progress.phase === "running" || progress.dismissed) return null;
  return { ...installEnded(progress), kind: "install", subject: progress.name };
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
      return { tone: "error", ...failureNotice(progress) };
    default:
      return { tone: "info", title: progress.engine === "arc" ? n.installUnsure : n.installClosed, message: n.installClosedHint(progress.name) };
  }
}

/** The notice for a "Bitince kur" chain that ended, stopped or waits for the wizard. */
function chainEnded(item: CompletedDownload, notice: ChainNotice): Omit<Notice, "id"> {
  const a = getT().torrent.auto;
  const chain = item.autoInstall;
  const base = { kind: "install" as const, subject: item.name };
  if (!chain) return { ...base, tone: "info", title: item.name };
  switch (notice) {
    case "done": {
      const parts = [
        ...(chain.library !== null ? [a.done[chain.library]] : []),
        ...(chain.wiped ? [a.done.wiped(formatSize(chain.setupBytes))] : []),
      ];
      const gameId = chain.gameId;
      const action =
        gameId !== null
          ? { label: a.actions.openGame, run: () => useUiStore.getState().openGame(gameId) }
          : chain.library === "pick"
            ? { label: a.notices.pick, run: () => requestScan(chain.target) }
            : undefined;
      return { ...base, tone: "success", title: a.notices.installed(item.name), message: parts.join(" · ") || undefined, action };
    }
    case "needsWizard":
      return { ...base, tone: "info", title: a.notices.needsWizard(item.name), message: a.notices.needsWizardHint };
    case "stopped": {
      const stop = chain.stop ?? "installFailed";
      return {
        ...base,
        tone: "error",
        title: a.notices.stopped(item.name),
        message: stop === "verifyFailed" ? a.sentence.verifyFailed(chain.problems) : a.sentence[stop],
      };
    }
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

/**
 * Starts the confirmed download; `destination` null = the settings' folder, `selectedFiles` null = every file,
 * `plan` = "Bitince kur" (null = off). Its folder becomes the one the next install proposes.
 */
export async function confirmDownload(destination: string | null, selectedFiles: number[] | null = null, plan: InstallPlan | null = null): Promise<void> {
  const current = useTorrents.getState().confirm;
  if (!current || current.state !== "ready" || useTorrents.getState().adding) return;
  useTorrents.setState({ adding: true });
  try {
    await ipc.torrents.add(current.id, destination, selectedFiles, plan);
    if (plan) useUiStore.getState().setInstallRoot(plan.installRoot);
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

/** One word for the engine band and the tray: what the torrent client is doing. */
export function torrentStateText(rows: TorrentRow[] | null): string {
  const { active, speed, paused } = summarizeDownloads(rows);
  const t = getT().torrent.engine;
  if (active > 0) return t.downloading(active, formatSpeed(speed));
  if (paused > 0) return t.paused;
  return t.idle;
}
