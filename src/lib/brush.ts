/**
 * Pure geometry of the Vanta Deck mark up to 96 px: the app icon, `LogoMark`
 * and `VantaLoader` all draw this one outline (the splash paints the same arc
 * with bristles, `features/splash/ink-renderer.ts`). A brush touches down at
 * 12 o'clock, runs counter-clockwise 12 → 9 → 6 → 3 and lifts off past 3; the
 * ink dot sits in the gap it leaves, near 1:30. Below 36 px the stroke and the
 * dot grow a little bolder, so the mark still reads at 12 px. Angles are
 * degrees counter-clockwise from 12 o'clock.
 * No runtime imports: also run by Node (`pnpm test`, `scripts/make-icon.mjs`).
 */

export interface BrushGeometry {
  /** viewBox side (= the rendered size it was tuned for). */
  size: number;
  c: number;
  /** Centre-line radius. */
  radius: number;
  head: number;
  tip: number;
  /** Dot radius. */
  dot: number;
  /** Degrees the stroke sweeps from its start. */
  sweep: number;
  /** Outline of the tapered stroke (filled). */
  body: string;
  /** Centre-line guide the reveal mask strokes (`pathLength = 1`). */
  guide: string;
  guideWidth: number;
  /** Guide length before the stroke start and after its tip, as a share of the guide. */
  lead: number;
  span: number;
  dotPoint: readonly [number, number];
}

/** Dash offset that hides the whole guide (the dash sits just before its start). */
export const GUIDE_HIDDEN = 1.02;

/** The stroke starts a little past 12, so its round head is what stands at the top. */
const START = 3;
const SAMPLES = 60;

const lerp = (a: number, b: number, t: number) => a + (b - a) * t;
const clamp01 = (v: number) => Math.min(1, Math.max(0, v));
const smoothstep = (from: number, to: number, x: number) => {
  const t = clamp01((x - from) / (to - from));
  return t * t * (3 - 2 * t);
};
const deg = (rad: number) => (rad * 180) / Math.PI;
const f = (n: number) => (Math.round(n * 1000) / 1000).toString();

type Point = readonly [number, number];

/** `list[i]` for indices the loops keep in range (no `!` in this codebase). */
function ix<T>(list: ReadonlyArray<T>, i: number): T {
  return list[i] as T;
}

/** Catmull-Rom through `points` as cubic Béziers (the first point is assumed current). */
function smooth(points: ReadonlyArray<Point>): string {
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

  /** 1 up to 20 px, 0 from 36 px: how much bolder the mark is drawn. */
  const bold = clamp01((36 - size) / 16);
  const c = size / 2;
  const headWidth = size * lerp(0.18, 0.208, bold);
  const radius = size * lerp(0.354, 0.364, bold);
  const sweep = lerp(281, 274, bold);
  const thinnest = size <= 24 ? 1.5 : 1.15;
  /** Stroke width at `u` (0 = touchdown, 1 = tip). */
  const width = (u: number) => {
    const floor = lerp(0.14, 0.28, bold);
    const press = 0.88 + 0.15 * Math.sin(Math.PI * 0.5 * smoothstep(0, 0.1, u));
    const lift = smoothstep(0.72, 1, u);
    const share = (floor + (1 - floor) * (1 - u) ** 1.04) * press * lerp(1, lerp(0.56, 0.72, bold), lift * lift);
    return Math.max(thinnest, headWidth * share);
  };
  const at = (a: number, r: number): Point => {
    const t = (a * Math.PI) / 180;
    return [c - r * Math.sin(t), c - r * Math.cos(t)];
  };

  const head = width(0);
  const tip = width(1);
  const guideWidth = headWidth * 1.25 + 0.5;
  // The guide starts behind the head; its rounded ends must never reach the other end of the stroke early.
  const pre = deg((head * 0.6 + guideWidth / 2) / radius) + 1;
  const post = deg(tip / 2 / radius) + 1;
  const total = pre + sweep + post;

  const outer: Point[] = [];
  const inner: Point[] = [];
  for (let i = 0; i <= SAMPLES; i++) {
    const u = i / SAMPLES;
    const half = width(u) / 2;
    outer.push(at(START + sweep * u, radius + half));
    inner.push(at(START + sweep * u, radius - half));
  }
  const first = ix(outer, 0);
  const last = ix(inner, SAMPLES);
  // Counter-clockwise on screen: both round caps use sweep-flag 0.
  const body =
    `M${f(first[0])} ${f(first[1])}${smooth(outer)}` +
    `A${f(tip / 2)} ${f(tip / 2)} 0 0 0 ${f(last[0])} ${f(last[1])}` +
    `${smooth([...inner].reverse())}` +
    `A${f(head / 2)} ${f(head / 2)} 0 0 0 ${f(first[0])} ${f(first[1])}Z`;

  const g0 = at(START - pre, radius);
  const g1 = at(START + sweep + post, radius);
  const guide = `M${f(g0[0])} ${f(g0[1])}A${f(radius)} ${f(radius)} 0 1 0 ${f(g1[0])} ${f(g1[1])}`;

  const geometry: BrushGeometry = {
    size,
    c,
    radius,
    head,
    tip,
    dot: size * lerp(0.12, 0.126, bold) * 1.03,
    sweep,
    body,
    guide,
    guideWidth,
    lead: pre / total,
    span: sweep / total,
    dotPoint: at(lerp(315.5, 314.5, bold), radius * 0.99),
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
