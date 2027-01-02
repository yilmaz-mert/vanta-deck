/**
 * What the downloads and the install on screen come down to — the one place
 * the sidebar, the Downloads page, the overview, the automation band and the
 * tray widget count from, so they never disagree. Pure (no Tauri or React
 * import): `pnpm test` runs it under Node.
 */
import type { InstallProgress, TorrentRow } from "./tauri";

export interface DownloadSummary {
  /** Downloading, or checking its files before it does. */
  active: number;
  /** Complete and uploading. */
  seeding: number;
  /** Paused and unfinished. */
  paused: number;
  /** Stopped with an error. */
  failed: number;
  /** Combined download speed, bytes/s. */
  speed: number;
  /** The one to name when there is room for one: running, else failed, else paused. */
  lead: TorrentRow | null;
}

export function summarizeDownloads(rows: readonly TorrentRow[] | null): DownloadSummary {
  const all = rows ?? [];
  const active = all.filter((r) => r.status === "downloading" || r.status === "checking");
  const failed = all.filter((r) => r.status === "error");
  const paused = all.filter((r) => r.status === "paused");
  return {
    active: active.length,
    seeding: all.filter((r) => r.status === "seeding").length,
    paused: paused.length,
    failed: failed.length,
    speed: active.reduce((sum, r) => sum + r.downloadSpeed, 0),
    lead: active.find((r) => r.status === "downloading") ?? active[0] ?? failed[0] ?? paused[0] ?? null,
  };
}

/** How far a download is, 0–1; `null` when nobody knows how far a failed one got. */
export function rowRatio(row: Pick<TorrentRow, "progressKnown" | "progressBytes" | "totalBytes">): number | null {
  if (!row.progressKnown) return null;
  return row.totalBytes > 0 ? Math.min(1, row.progressBytes / row.totalBytes) : 0;
}

/** Saved, but not in the engine (its drive is away, for one): it can be tried again or taken off the list, nothing else. */
export function neverLoaded(row: Pick<TorrentRow, "error">): boolean {
  return row.error === "driveMissing" || row.error === "notLoaded";
}

type BarState = "normal" | "neutral" | "muted" | "error";

export function rowBarState(row: Pick<TorrentRow, "status">): BarState {
  switch (row.status) {
    case "checking":
      return "neutral";
    case "paused":
      return "muted";
    case "error":
      return "error";
    default:
      return "normal";
  }
}

export const isInstalling = (install: InstallProgress | null): install is InstallProgress => install?.phase === "running";

/** How far the whole install is, 0–1; `null` = not measurable (yet, or the repack's own wizard). */
export function installRatio(install: Pick<InstallProgress, "percent">): number | null {
  return install.percent === null ? null : install.percent / 100;
}

export function installBarState(install: Pick<InstallProgress, "cancelRequested" | "stage">): BarState {
  if (install.cancelRequested) return "muted";
  return install.stage === "verifying" || install.stage === "checking" ? "neutral" : "normal";
}

/** What runs right now, as one bar for all of it. */
export interface ShownWork {
  kind: "install" | "download";
  state: BarState;
  /** 0–1; `null` when nobody knows how far. */
  ratio: number | null;
  /** While the bar is an install's: how far the downloads beside it are. */
  beside: number | null;
}

/** Bytes here of all bytes: several downloads are one share. */
function shareOf(rows: readonly TorrentRow[]): number | null {
  const known = rows.filter((r) => r.progressKnown);
  const total = known.reduce((sum, r) => sum + r.totalBytes, 0);
  return total > 0 ? Math.min(1, known.reduce((sum, r) => sum + r.progressBytes, 0) / total) : null;
}

/** What the total card counts: the running ones as the sidebar does; while none runs, those that wait to go on. A check counts what it has read, not what is here: nobody knows until it is done. */
export function totalShare(rows: readonly TorrentRow[]): number | null {
  const downloading = rows.filter((r) => r.status === "downloading");
  if (downloading.length === 0 && rows.some((r) => r.status === "checking")) return null;
  return shareOf(downloading.length > 0 ? downloading : rows.filter((r) => r.status === "paused" || r.status === "error"));
}

/** Seconds until the last of the running downloads is here; `null` when nobody can tell for one of them. */
export function longestLeft(rows: readonly Pick<TorrentRow, "status" | "etaSecs">[]): number | null {
  const running = rows.filter((r) => r.status === "downloading" || r.status === "checking");
  return running.reduce<number | null>((most, { etaSecs }) => (most === null || etaSecs === null ? null : Math.max(most, etaSecs)), running.length > 0 ? 0 : null);
}

/**
 * The one piece of work to show where there is room for one, by the taskbar
 * button's rule (`torrent/taskbar.rs`): an install before the downloads, files
 * being checked only when nothing downloads. The repack's own wizard tells
 * nobody how far it is, so it gives way to a download. What failed or is
 * paused does not run: `null`.
 */
export function shownWork(rows: readonly TorrentRow[] | null, install: InstallProgress | null): ShownWork | null {
  const downloading = (rows ?? []).filter((r) => r.status === "downloading");
  const checking = (rows ?? []).some((r) => r.status === "checking");
  const ratio = shareOf(downloading);
  if (isInstalling(install) && (install.engine === "arc" || downloading.length === 0)) {
    return { kind: "install", state: installBarState(install), ratio: installRatio(install), beside: ratio };
  }
  if (downloading.length > 0) return { kind: "download", state: "normal", ratio, beside: null };
  return checking ? { kind: "download", state: "neutral", ratio: null, beside: null } : null;
}
