/**
 * Pure maths of the live download chart: a "nice" vertical scale and SVG path
 * strings (the samples themselves come from Rust, `torrent::progress`), and
 * which downloads just finished. No runtime imports: also run by Node's test
 * runner (`pnpm test`).
 */
import type { SpeedSample, TorrentRow } from "@/lib/tauri";

/** Seconds (one sample each) the chart shows; Rust keeps as many. */
export const HISTORY_SECONDS = 60;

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

/** What a download is before it is complete; `checking` can end either way. */
const UNFINISHED: readonly TorrentRow["status"][] = ["downloading", "paused", "error"];

/**
 * The downloads of `after` that were unfinished in `before` and are complete
 * now. Any time may lie between the two (nothing is sent while no window is
 * shown). One whose files were only being checked was complete all along:
 * that is how finished downloads come back when the app starts.
 */
export function finishedSince<Row extends Pick<TorrentRow, "id" | "status">>(before: readonly Row[] | null, after: readonly Row[]): Row[] {
  const unfinished = new Set(before?.filter((r) => UNFINISHED.includes(r.status)).map((r) => r.id));
  return after.filter((r) => (r.status === "seeding" || r.status === "completed") && unfinished.has(r.id));
}

/**
 * A smooth line through `points` that never overshoots (monotone cubic,
 * Fritsch–Carlson): a speed of 0 never dips below the axis and a peak never
 * reads higher than it was. `M …` then one `C …` per segment; empty for no points.
 */
export function monotonePath(points: ReadonlyArray<readonly [number, number]>): string {
  const n = points.length;
  const first = points[0];
  if (!first) return "";
  if (n === 1) return `M${first[0]} ${first[1]}`;
  const dx: number[] = [];
  const slope: number[] = [];
  for (let i = 0; i < n - 1; i++) {
    const a = points[i] as readonly [number, number];
    const b = points[i + 1] as readonly [number, number];
    dx.push(b[0] - a[0] || 1e-6);
    slope.push((b[1] - a[1]) / (dx[i] as number));
  }
  const t: number[] = [slope[0] as number];
  for (let i = 1; i < n - 1; i++) {
    const m0 = slope[i - 1] as number;
    const m1 = slope[i] as number;
    t.push(m0 * m1 <= 0 ? 0 : (m0 + m1) / 2);
  }
  t.push(slope[n - 2] as number);
  for (let i = 0; i < n - 1; i++) {
    const m = slope[i] as number;
    if (m === 0) {
      t[i] = 0;
      t[i + 1] = 0;
      continue;
    }
    const a = (t[i] as number) / m;
    const b = (t[i + 1] as number) / m;
    const s = a * a + b * b;
    if (s > 9) {
      const k = 3 / Math.sqrt(s);
      t[i] = k * a * m;
      t[i + 1] = k * b * m;
    }
  }
  let d = `M${first[0]} ${first[1]}`;
  for (let i = 0; i < n - 1; i++) {
    const a = points[i] as readonly [number, number];
    const b = points[i + 1] as readonly [number, number];
    const h = (dx[i] as number) / 3;
    d += ` C${round(a[0] + h)} ${round(a[1] + (t[i] as number) * h)} ${round(b[0] - h)} ${round(b[1] - (t[i + 1] as number) * h)} ${b[0]} ${b[1]}`;
  }
  return d;
}

/** `monotonePath` closed down to the baseline, for a gradient fill. */
export function monotoneAreaPath(points: ReadonlyArray<readonly [number, number]>, height: number): string {
  const first = points[0];
  const last = points[points.length - 1];
  if (!first || !last || points.length < 2) return "";
  return `${monotonePath(points)} L${last[0]} ${height} L${first[0]} ${height} Z`;
}
