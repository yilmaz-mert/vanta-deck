/**
 * Pure maths of the live download chart and the session totals: a rolling
 * window of speed samples, a "nice" vertical scale and SVG path strings. No
 * runtime imports: also run by Node's test runner (`pnpm test`).
 */
import type { TorrentRow } from "@/lib/tauri";

/** Seconds (one sample each) the chart shows. */
export const HISTORY_SECONDS = 60;

/** Bytes per second, summed over every torrent. */
export interface SpeedSample {
  down: number;
  up: number;
}

/** `history` plus `sample`, keeping only the newest `max`. */
export function pushSample(history: readonly SpeedSample[], sample: SpeedSample, max = HISTORY_SECONDS): SpeedSample[] {
  const next = [...history, sample];
  return next.length > max ? next.slice(next.length - max) : next;
}

/** The combined speed of a list. */
export function sampleOf(rows: readonly Pick<TorrentRow, "downloadSpeed" | "uploadSpeed">[]): SpeedSample {
  let down = 0;
  let up = 0;
  for (const row of rows) {
    down += row.downloadSpeed;
    up += row.uploadSpeed;
  }
  return { down, up };
}

export function peaks(history: readonly SpeedSample[]): SpeedSample {
  return history.reduce((p, s) => ({ down: Math.max(p.down, s.down), up: Math.max(p.up, s.up) }), { down: 0, up: 0 });
}

const FLOOR = 128 * 1024;

/** The top of the vertical axis: the highest speed rounded up to 1, 2, 5 or 10 × a power of ten (never below 128 KB/s). */
export function niceMax(value: number): number {
  if (!Number.isFinite(value) || value <= FLOOR) return FLOOR;
  const magnitude = 10 ** Math.floor(Math.log10(value));
  for (const step of [1, 2, 5, 10]) {
    if (value <= step * magnitude) return step * magnitude;
  }
  return 10 * magnitude;
}

/**
 * Points of a series in a `width × height` box on a fixed `slots`-second time
 * axis: the first sample sits on the left edge and each later one a step
 * further right, so the line fills the chart from left to right. Once more
 * than `slots` samples exist the window slides (the caller keeps only the
 * newest `slots`) and the newest sample is on the right edge.
 */
export function chartPoints(values: readonly number[], width: number, height: number, max: number, slots = HISTORY_SECONDS): Array<[number, number]> {
  if (values.length === 0 || max <= 0) return [];
  const step = width / Math.max(1, slots - 1);
  return values.map((v, i) => [round(i * step), round(height - Math.min(1, Math.max(0, v / max)) * height)]);
}

const round = (n: number) => Math.round(n * 100) / 100;

/** `M x y L x y …`; empty for no points. */
export function linePath(points: ReadonlyArray<readonly [number, number]>): string {
  return points.map(([x, y], i) => `${i === 0 ? "M" : "L"}${x} ${y}`).join(" ");
}

/** The line closed down to the baseline, for a gradient fill. */
export function areaPath(points: ReadonlyArray<readonly [number, number]>, height: number): string {
  const first = points[0];
  const last = points[points.length - 1];
  if (!first || !last) return "";
  return `${linePath(points)} L${last[0]} ${height} L${first[0]} ${height} Z`;
}

type Progress = Pick<TorrentRow, "id" | "status" | "progressBytes" | "totalBytes">;

const isRunning = (r: Progress) => r.status === "downloading" || (r.status === "checking" && r.progressBytes < r.totalBytes);

/**
 * What this session downloaded between two readings: the bytes added to
 * downloads already known and downloading (a torrent seen for the first time adds nothing:
 * its earlier progress is not this session's) and the downloads that were
 * running and are now complete. `before` null = the first reading.
 */
export function sessionDelta(before: readonly Progress[] | null, after: readonly Progress[]): { bytes: number; completed: number } {
  if (!before) return { bytes: 0, completed: 0 };
  const previous = new Map(before.map((r) => [r.id, r]));
  let bytes = 0;
  let completed = 0;
  for (const row of after) {
    const was = previous.get(row.id);
    if (!was) continue;
    // Only what a running download received: a re-check of files already on disk also moves `progressBytes`.
    if (was.status === "downloading") bytes += Math.max(0, row.progressBytes - was.progressBytes);
    if (isRunning(was) && row.status !== "error" && row.totalBytes > 0 && row.progressBytes >= row.totalBytes) completed += 1;
  }
  return { bytes, completed };
}
