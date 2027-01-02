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
  type InstallLibraryOutcome,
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
import { type ChainNotice, completedNews, holdsTheLine, retryOf, startsNow, waitReason, wayOn } from "@/lib/auto-install-notice";
import { formatSize, formatSpeed } from "@/lib/format";
import { announcesEnd, endedAway, endedUnanswered, installedAs, landedElsewhere, mergeInstall, runStillHolds, type SetupEnd, setupNews, wizardFailure } from "@/lib/install-progress";
import { finishedSince } from "@/lib/speed-history";
import { type DownloadSummary, summarizeDownloads } from "@/lib/torrent-summary";
import { pickAndScan, requestScan, useLibrary } from "./library";
import { type Notice, notify } from "./notices";
import { usePlayer, watch } from "./player";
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
  /** The finished download whose window the downloads page is to open (a notice's "Kur"). */
  installAsked: number | null;
  /** The download whose install window is open. */
  installShown: number | null;
  /** A ready game is being moved to its place (`ready-move.ts`): installs wait in line meanwhile. */
  placing: boolean;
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
  installAsked: null,
  installShown: null,
  placing: false,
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
      mediaDir: current.mediaIsDefault ? null : current.mediaDir,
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

/** Its install window is in front of the user and says it; a notice would only repeat it, over the window's own buttons. */
const isShown = (completedId: number): boolean => useTorrents.getState().installShown === completedId && document.hasFocus();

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
    .then((completed) => useTorrents.setState((s) => ({ completed, install: installFor(s.install, completed) })))
    .catch(() => {});
}

const installFor = (install: InstallProgress | null, items: CompletedDownload[]) => (install !== null && runStillHolds(install, items) ? install : null);

/**
 * A finished download left the engine (or its "Bitince kur" chain moved): the
 * list is replaced; ones the app watched finish, and chains that ended,
 * stopped, need the user or were let go, are announced once.
 */
function applyCompleted(update: CompletedUpdate): void {
  for (const notice of completedNotices(useTorrents.getState().completed, update, true, isShown)) notify(notice);
  useTorrents.setState((s) => ({
    completed: update.items,
    install: installFor(s.install, update.items),
    session: { ...s.session, completed: s.session.completed + update.justFinished.length },
  }));
}

/**
 * Every installer snapshot (event, command reply or status read) goes through
 * here: an older one never replaces a newer one, and the end of a run is
 * announced once (a completed one with the library's answer).
 */
export function receiveInstall(progress: InstallProgress): void {
  const before = useTorrents.getState().install;
  const kept = mergeInstall(before, progress);
  if (kept === before) return;
  const quiet = isShown(kept.completedId);
  if (before && endedUnanswered(before, kept)) notify(installEnded(before));
  if (announcesEnd(before, kept) && !kept.dismissed && !quiet) notify(installEnded(kept));
  const setup = setupNews(before, kept);
  if (setup !== null && !quiet) notify(setupEnded(kept, setup));
  useTorrents.setState({ install: kept });
}

/**
 * The game's name in a notice, not the release's: that one is so long that
 * what happened to it is cut off at the end of the title.
 */
const gameName = (name: string, items: readonly CompletedDownload[] | null = useTorrents.getState().completed): string =>
  items?.find((item) => item.name === name)?.suggestedName ?? name;

/** Names the cause, never the exit code. */
function failureNotice(progress: InstallProgress): { title: string; message: string } {
  const t = getT().torrent;
  const name = gameName(progress.name);
  const stuck = progress.report?.unpackFailure ?? null;
  if (stuck) return { title: t.install.engine.unpackTitle, message: t.notices.installStuckHint(name, stuck.archive) };
  const reason = progress.engine === "arc" ? t.install.engine.failed : wizardFailure(t.install, progress.exitCode);
  return { title: t.notices.installFailed, message: t.notices.installFailedHint(name, reason) };
}

/**
 * What a finished-downloads update says (`completedNews`): also used for what
 * happened while the window slept. `live`: it happens now, so a planned install
 * is still to come; told later, it is long under way or over. `shown`: its
 * install window tells it already.
 */
export function completedNotices(before: readonly CompletedDownload[] | null, update: CompletedUpdate, live: boolean, shown: (id: number) => boolean = () => false): Omit<Notice, "id">[] {
  const a = getT().torrent.auto;
  const all = completedNews(before, update).filter((n) => n.kind !== "chain" || !shown(n.item.id));
  return all.map((news): Omit<Notice, "id"> => {
    switch (news.kind) {
      case "finished":
        return finished(news, update.items, live);
      case "dropped":
        // Nothing went wrong with a film: it is told as finished.
        if (news.why === "video") return { tone: "success", title: getT().torrent.notices.finished(gameName(news.name, update.items)), message: a.dropped.video, kind: "download", subject: news.name, action: toDownloads() };
        return { tone: "info", title: a.notices.dropped(gameName(news.name, update.items)), message: a.dropped[news.why], kind: "download", subject: news.name };
      case "chain":
        return chainEnded(news.item, news.notice);
    }
  });
}

/** A download came to its end: what is next, and the button for it. */
function finished({ id, name, planned }: { id: number; name: string; planned: boolean }, items: readonly CompletedDownload[], live: boolean): Omit<Notice, "id"> {
  const t = getT().torrent;
  const n = t.notices;
  const game = gameName(name, items);
  const base = { tone: "success" as const, title: n.finished(game), kind: "download" as const, subject: name };
  if (planned) {
    if (!live) return base;
    const { install, placing } = useTorrents.getState();
    const busy = placing || (install !== null && holdsTheLine(install)) || Object.keys(useLibrary.getState().running).length > 0;
    return startsNow(id, items, busy) ? { ...base, title: n.finishedInstalling(game), message: n.finishedInstallingHint } : { ...base, message: n.finishedPlanned };
  }
  const item = items.find((i) => i.id === id);
  const open = () => {
    useTorrents.setState({ installAsked: id });
    useUiStore.getState().navigate("downloads");
  };
  switch (item && wayOn(item)) {
    case "install":
      return { ...base, message: n.finishedInstall, action: { label: t.auto.actions.install, run: open } };
    case "place":
      return { ...base, message: t.completed.ready, action: { label: t.completed.moveReady, run: open } };
    default: {
      const kind = item?.kind;
      if (kind === "video" && usePlayer.getState().state?.available) return { ...base, message: getT().player.card.ready, action: { label: getT().player.watch, run: () => void watch({ download: { kind: "finished", id } }) } };
      if (kind === "video" || kind === "disc") return { ...base, message: t.completed[kind], action: { label: t.completed.openFolder, run: () => openCompletedFolder(id) } };
      return { ...base, message: kind === "archive" || kind === "unknown" ? t.completed[kind] : undefined, action: toDownloads() };
    }
  }
}

/** "İzin ver ve kur", "Yeniden dene": a stopped chain goes back in line with the choices already made. */
export const retryAutoInstall = (completedId: number): Promise<void> =>
  ipc.torrents.retryAutoInstall(completedId).then(
    () => {},
    (e: unknown) => notify({ tone: "error", title: getT().torrent.auto.retryFailed, message: errorMessage(e) }),
  );

/**
 * How an installer run that ended while the window slept went; `null`: it still runs, nobody follows it, or it
 * is told elsewhere (by its chain, or once the library answers).
 */
export function installEndNotice(progress: InstallProgress): Omit<Notice, "id"> | null {
  return endedAway(progress) ? installEnded(progress) : null;
}

/** What a window that slept says of setup files that were to go and stayed; deleted ones are in `installEndNotice`. */
export function setupKeptNotice(progress: InstallProgress): Omit<Notice, "id"> | null {
  const setup = setupNews(null, progress);
  return setup === null || setup === "deleted" ? null : setupEnded(progress, setup);
}

/** The notice for the downloaded files that were to go after an install. */
function setupEnded(progress: InstallProgress, end: SetupEnd): Omit<Notice, "id"> {
  const i = getT().torrent.install;
  const base = { kind: "install" as const, subject: progress.name };
  if (end === "deleted") return { ...base, tone: "success", title: i.fateNotices.deleted(formatSize(progress.setupFreed ?? 0)), message: i.gameUntouched };
  return { ...base, tone: end === "unchecked" ? "info" : "error", title: (end === "failed" ? i.fateNotices.partly : i.fateNotices.kept)(gameName(progress.name)), message: end === "failed" ? i.fateNotices.partlyHint : i.fate[end], action: toDownloads() };
}

/** The notice for an installer run that just ended, by how it ended. */
function installEnded(progress: InstallProgress): Omit<Notice, "id"> {
  const t = getT().torrent;
  const n = t.notices;
  const base = { kind: "install" as const, subject: progress.name };
  const name = gameName(progress.name);
  switch (progress.phase) {
    case "completed":
      // Its result is in the downloads: what is wrong, and installing it again.
      if (installedAs(progress) === "damaged") return { ...base, tone: "error", title: t.auto.notices.damaged(name), message: t.install.damagedHint, action: toDownloads() };
      return installedNotice(progress, name, progress.setupFate === "deleted" ? formatSize(progress.setupFreed ?? 0) : null);
    case "cancelled":
      if (landedElsewhere(progress)) {
        return { ...base, tone: "info", title: n.installClosed, message: n.installElsewhere(name), action: { label: t.auto.pick, run: () => void pickAndScan() } };
      }
      return { ...base, tone: "info", title: n.installCancelled, message: n.installCancelledHint(name) };
    case "failed":
      return { ...base, tone: "error", ...failureNotice(progress) };
    default:
      return {
        ...base,
        tone: "info",
        title: progress.engine === "arc" ? n.installUnsure : n.installClosed,
        message: n.installClosedHint(name),
        action: progress.writtenBytes > 0 ? { label: t.auto.actions.addToLibrary, run: () => requestScan(progress.target, true) } : undefined,
      };
  }
}

/** To the card, where the way on is ("Kur", "Kurulum sonucu"): the page the notice is read on may be any. */
const toDownloads = (): Notice["action"] => ({ label: getT().torrent.auto.notices.toDownloads, run: () => useUiStore.getState().navigate("downloads") });

/** The way on after the library's answer: to the game, or to the scan of `folder` where the user picks its program. */
export function libraryAction(library: InstallLibraryOutcome | null, gameId: string | null, folder: string): Notice["action"] {
  const a = getT().torrent.auto;
  if (gameId !== null) return { label: a.actions.openGame, run: () => useUiStore.getState().openGame(gameId) };
  return library === "pick" ? { label: a.actions.addToLibrary, run: () => requestScan(folder, true) } : undefined;
}

/** A game was installed: by a chain, or by a run the user started. */
function installedNotice(game: { name: string; library: InstallLibraryOutcome | null; gameId: string | null; target: string }, name: string, wiped: string | null = null): Omit<Notice, "id"> {
  const a = getT().torrent.auto;
  const parts = [...(game.library !== null ? [a.done[game.library]] : []), ...(wiped !== null ? [a.done.wiped(wiped)] : [])];
  return {
    kind: "install",
    subject: game.name,
    tone: "success",
    title: a.notices.installed(name),
    message: parts.join(" · ") || undefined,
    action: libraryAction(game.library, game.gameId, game.target),
  };
}

/** The notice for a "Bitince kur" chain that ended, stopped or waits for the user. */
function chainEnded(item: CompletedDownload, notice: ChainNotice): Omit<Notice, "id"> {
  const a = getT().torrent.auto;
  const chain = item.autoInstall;
  const base = { kind: "install" as const, subject: item.name };
  const name = item.suggestedName;
  if (!chain) return { ...base, tone: "info", title: name };
  switch (notice) {
    case "done":
      return installedNotice({ ...chain, name: item.name }, name, chain.wiped ? formatSize(chain.setupBytes) : null);
    case "needsWizard":
      return { ...base, tone: "info", title: a.notices.needsWizard(name), message: a.sentence[waitReason(chain.stop)], action: toDownloads() };
    case "stopped": {
      const stop = chain.stop ?? "installFailed";
      const again = retryOf(stop);
      return {
        ...base,
        tone: "error",
        title: a.notices.stopped(name),
        message: stop === "verifyFailed" ? a.sentence.verifyFailed(chain.problems) : a.sentence[stop],
        action: again === null ? toDownloads() : { label: a.actions[again], run: () => void retryAutoInstall(item.id) },
      };
    }
  }
}

/** A finished download's folder in Explorer. */
export const openCompletedFolder = (id: number): void =>
  void ipc.torrents.openCompletedFolder(id).catch((e: unknown) => notify({ tone: "error", title: getT().torrent.notices.folderOpenFailed, message: errorMessage(e) }));

/** "Paylaşımı durdur", or "Tamamlananlar'a taşı" for one that is not `shared`: a finished torrent leaves the engine (files kept). */
export async function releaseTorrent(id: number, shared: boolean): Promise<CompletedDownload | null> {
  const n = getT().torrent.notices;
  try {
    const done = await ipc.torrents.release(id);
    notify({ tone: "success", title: shared ? n.released : n.movedToCompleted, message: n.releasedHint(done.name) });
    return done;
  } catch (e) {
    notify({ tone: "error", title: shared ? n.releaseFailed : n.moveToCompletedFailed, message: errorMessage(e) });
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
