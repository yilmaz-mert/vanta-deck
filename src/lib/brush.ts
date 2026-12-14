/**
 * Pure geometry of the VantaLoader brush stroke. It mirrors the LogoMark: a
 * thick, soft touchdown at 12 o'clock, then counter-clockwise
 * 12 → 9 → 6 → 3, tapering to a fine tip that lifts off near 1:30; a
 * detached dot lands just ahead of it (~1:00–1:15). 14–16 px keeps the dot,
 * with a bolder stroke so the signature reads at that size. Angles `a` are degrees counter-clockwise from 12 o'clock.
 * No runtime imports: also run by Node's test runner (`pnpm test`).
 */

export interface BrushGeometry {
  /** viewBox side (= the rendered size it was tuned for). */
  size: number;
  c: number;
  /** Centre-line radius. */
  radius: number;
  head: number;
  tip: number;
  /** Dot radius (every size has the logo's dot). */
  dot: number;
  /** Degrees the stroke sweeps from 12 o'clock. */
  sweep: number;
  /** Outline of the tapered stroke (filled). */
  body: string;
  /** Centre-line guide the reveal mask strokes (`pathLength = 1`). */
  guide: string;
  guideWidth: number;
  /** Guide length before the stroke start and after its tip, as a share of the guide. */
  lead: number;
  span: number;
  headPoint: readonly [number, number];
  dotPoint: readonly [number, number];
}

/** Dash offset that hides the whole guide (the dash sits just before its start). */
export const GUIDE_HIDDEN = 1.02;

/** Sizes up to this use the bolder mini stroke and a flat (unshaded) dot. */
export const MINI_MAX = 16;

/** `list[i]` for indices the loops keep in range (no `!` in this codebase). */
function ix<T>(list: ReadonlyArray<T>, i: number): T {
  return list[i] as T;
}

// [size, head, tip, dot radius] — tuned so small sizes stay solid instead of spindly.
const TABLE: ReadonlyArray<readonly [number, number, number, number]> = [
  [20, 3.4, 1.0, 1.2],
  [24, 3.8, 1.1, 1.35],
  [32, 4.5, 1.2, 1.55],
  [40, 4.6, 1.2, 1.7],
];

// Taper profile 4.6 → 3 → 1.5 → 1.2 px (t = 0 · 0.35 · 0.70 · 1), monotone Hermite.
const KX = [0, 0.35, 0.7, 1] as const;
const KY = [1, 0.529, 0.088, 0] as const;
const KT = (() => {
  const m = [0, 1, 2].map((i) => (ix(KY, i + 1) - ix(KY, i)) / (ix(KX, i + 1) - ix(KX, i)));
  const t = [ix(m, 0), 0, 0, ix(m, 2)];
  for (let i = 1; i < 3; i++) t[i] = ix(m, i - 1) * ix(m, i) <= 0 ? 0 : (ix(m, i - 1) + ix(m, i)) / 2;
  return t;
})();

function taper(x: number): number {
  const i = x < 0.35 ? 0 : x < 0.7 ? 1 : 2;
  const h = ix(KX, i + 1) - ix(KX, i);
  const u = (x - ix(KX, i)) / h;
  const u2 = u * u;
  const u3 = u2 * u;
  return (2 * u3 - 3 * u2 + 1) * ix(KY, i) + (u3 - 2 * u2 + u) * h * ix(KT, i) + (-2 * u3 + 3 * u2) * ix(KY, i + 1) + (u3 - u2) * h * ix(KT, i + 1);
}

const deg = (rad: number) => (rad * 180) / Math.PI;
const f = (n: number) => (Math.round(n * 100) / 100).toString();

/** Stroke width at `t` (0 = touchdown, 1 = tip); a soft ink swell just after touchdown. */
export function brushWidth(t: number, head: number, tip: number): number {
  const swell = t < 0.2 ? 1 + 0.09 * Math.sin(Math.PI * (t / 0.2)) : 1;
  return (tip + (head - tip) * taper(t)) * swell;
}

function dims(size: number): { head: number; tip: number; dot: number } {
  // Mini sizes keep the logo's signature (stroke + dot), drawn a little bolder so 14–16 px stays crisp.
  if (size <= MINI_MAX) return { head: size * 0.17, tip: size * 0.08, dot: size * 0.078 };
  if (size >= 48) return { head: size * 0.115, tip: size * 0.03, dot: size * 0.042 };
  let i = 0;
  while (i < TABLE.length - 2 && size > ix(TABLE, i + 1)[0]) i++;
  const a = ix(TABLE, i);
  const b = ix(TABLE, i + 1);
  const k = Math.max(0, Math.min(1, (size - a[0]) / (b[0] - a[0])));
  const lerp = (j: 1 | 2 | 3) => a[j] + (b[j] - a[j]) * k;
  return { head: lerp(1), tip: lerp(2), dot: lerp(3) };
}

/** Catmull-Rom through `points` as cubic Béziers (the first point is assumed current). */
function smooth(points: ReadonlyArray<readonly [number, number]>): string {
  let d = "";
  for (let i = 0; i < points.length - 1; i++) {
    const p0 = ix(points, Math.max(0, i - 1));
    const p1 = ix(points, i);
    const p2 = ix(points, i + 1);
    const p3 = ix(points, Math.min(points.length - 1, i + 2));
    d += `C${f(p1[0] + (p2[0] - p0[0]) / 6)} ${f(p1[1] + (p2[1] - p0[1]) / 6)} ${f(p2[0] - (p3[0] - p1[0]) / 6)} ${f(p2[1] - (p3[1] - p1[1]) / 6)} ${f(p2[0])} ${f(p2[1])}`;
  }
  return d;
}

const cache = new Map<number, BrushGeometry>();

export function brushGeometry(requested: number): BrushGeometry {
  const size = Math.max(12, Math.round(requested));
  const hit = cache.get(size);
  if (hit) return hit;

  const { head, tip, dot } = dims(size);
  const c = size / 2;
  const radius = c - 0.6 - head * 0.62;
  const at = (a: number, r: number): [number, number] => {
    const t = (a * Math.PI) / 180;
    return [c - r * Math.sin(t), c - r * Math.cos(t)];
  };

  const guideWidth = head * 1.25 + 0.5;
  const capDeg = deg(guideWidth / 2 / radius);
  const headDeg = deg((0.6 * head) / radius);
  const tipDeg = deg(tip / 2 / radius);
  // The guide starts behind the head; its rounded rear end must never reach the tip early.
  const pre = headDeg + capDeg + 1;
  const sweep = Math.min(size < 32 ? 305 : 315, Math.floor(360 - pre - capDeg - tipDeg - 0.5));
  const post = tipDeg + 1;
  const total = pre + sweep + post;

  const n = size >= 64 ? 72 : 48;
  const outer: Array<[number, number]> = [];
  const inner: Array<[number, number]> = [];
  for (let i = 0; i <= n; i++) {
    const t = i / n;
    const w = brushWidth(t, head, tip);
    outer.push(at(sweep * t, radius + w / 2));
    inner.push(at(sweep * t, radius - w / 2));
  }
  const first = outer[0] ?? [c, c];
  const innerEnd = inner[n] ?? [c, c];
  // Counter-clockwise on screen: both round caps use sweep-flag 0.
  const body =
    `M${f(first[0])} ${f(first[1])}${smooth(outer)}` +
    `A${f(tip / 2)} ${f(tip / 2)} 0 0 0 ${f(innerEnd[0])} ${f(innerEnd[1])}` +
    `${smooth([...inner].reverse())}` +
    `A${f(head / 2)} ${f(head / 2)} 0 0 0 ${f(first[0])} ${f(first[1])}Z`;

  const g0 = at(-pre, radius);
  const g1 = at(sweep + post, radius);
  const guide = `M${f(g0[0])} ${f(g0[1])}A${f(radius)} ${f(radius)} 0 ${total > 180 ? 1 : 0} 0 ${f(g1[0])} ${f(g1[1])}`;

  // The dot sits in the gap between the tip and the head, nearer the tip ("just ahead of it").
  const tipEnd = sweep + tipDeg;
  const headBack = 360 - headDeg;
  const dotAngle = tipEnd + (headBack - tipEnd) * (size >= 32 ? 0.32 : size <= MINI_MAX ? 0.5 : 0.45);

  const geometry: BrushGeometry = {
    size,
    c,
    radius,
    head,
    tip,
    dot,
    sweep,
    body,
    guide,
    guideWidth,
    lead: pre / total,
    span: sweep / total,
    headPoint: at(0, radius),
    dotPoint: at(dotAngle, radius + head * 0.15),
  };
  cache.set(size, geometry);
  return geometry;
}

/** Dash offset of the guide that reveals the stroke up to `value` (0..1). */
export function guideOffset(g: Pick<BrushGeometry, "lead" | "span">, value: number): number {
  if (!(value > 0.002)) return GUIDE_HIDDEN;
  if (value >= 1) return 0;
  return 1 - (g.lead + value * g.span);
}
