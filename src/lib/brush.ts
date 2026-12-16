/**
 * Pure geometry of the Vanta Deck mark up to 96 px: the app icon, `LogoMark`
 * and `VantaLoader` all draw this one outline (the splash paints the same arc
 * with bristles, `features/splash/ink-renderer.ts`). A brush touches down at
 * 12 o'clock, runs counter-clockwise 12 → 9 → 6 → 3 and lifts off past 3; the
 * ink dot sits in the gap it leaves, near 1:30. Below 36 px the stroke and the
 * dot grow a little bolder, so the mark still reads at 12 px. Angles are
 * degrees counter-clockwise from 12 o'clock.
 *
 * The outline is a few long cubic Béziers with exact tangents, not a chain of
 * sampled points: the width follows one smooth function (no floor it runs
 * into), and the round ends leave the edges in their own direction, so there
 * is no corner anywhere.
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
/** Where the Béziers of an edge meet (0 = touchdown, 1 = tip): closer together where the head swells into the stroke. */
const KNOTS = [0, 0.05, 0.12, 0.22, 0.36, 0.5, 0.64, 0.78, 0.9, 1] as const;
/** The head keeps its full width this far before the stroke starts to thin. */
const HEAD_HOLD = 0.05;
/** A quarter circle as one cubic. */
const QUARTER = 0.5523;

const lerp = (a: number, b: number, t: number) => a + (b - a) * t;
const clamp01 = (v: number) => Math.min(1, Math.max(0, v));
const deg = (rad: number) => (rad * 180) / Math.PI;
const f = (n: number) => (Math.round(n * 1e4) / 1e4).toString();

type Point = readonly [number, number];

const add = (p: Point, v: Point, by: number): Point => [p[0] + v[0] * by, p[1] + v[1] * by];
const unit = (v: Point): Point => {
  const length = Math.hypot(v[0], v[1]);
  return [v[0] / length, v[1] / length];
};
const cubic = (a: Point, b: Point, to: Point) => `C${f(a[0])} ${f(a[1])} ${f(b[0])} ${f(b[1])} ${f(to[0])} ${f(to[1])}`;

type Curve = (u: number) => Point;

/** The direction and speed of a curve at `u` (also a hair beyond its ends). */
function velocity(curve: Curve, u: number): Point {
  const h = 1e-4;
  const [a, b] = [curve(u - h), curve(u + h)];
  return [(b[0] - a[0]) / (2 * h), (b[1] - a[1]) / (2 * h)];
}

/** A curve through `knots` as cubic Béziers with its own tangents there (the first point is assumed current). */
function trace(curve: Curve, knots: ReadonlyArray<number>): string {
  let d = "";
  let from: number | undefined;
  for (const to of knots) {
    if (from !== undefined) {
      const third = (to - from) / 3;
      d += cubic(add(curve(from), velocity(curve, from), third), add(curve(to), velocity(curve, to), -third), curve(to));
    }
    from = to;
  }
  return d;
}

/** A round end from `a` over `apex` to `b`: it leaves `a` along `out` and arrives at `b` along `into`, so both joints are seamless. */
function cap(a: Point, out: Point, apex: Point, b: Point, into: Point): string {
  const across: Point = [b[0] - a[0], b[1] - a[1]];
  const r = Math.hypot(across[0], across[1]) / 2;
  const side = unit(across);
  const k = r * QUARTER;
  return cubic(add(a, unit(out), k), add(apex, side, -k), apex) + cubic(add(apex, side, k), add(b, unit(into), -k), b);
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
  const full = headWidth * 0.95;
  /** The tip's width as a share of the head's. */
  const end = Math.max(thinnest / full, lerp(0.1, 0.215, bold));
  const ramp = (u: number) => Math.hypot(u, HEAD_HOLD) - HEAD_HOLD;
  /** Stroke width at `u` (0 = touchdown, 1 = tip): full over the head, then an even, slightly full-bodied taper. */
  const width = (u: number) => {
    const t = ramp(u) / ramp(1);
    return full * (end + (1 - end) * (1 - t) * (1 + 0.16 * t));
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

  const outer: Curve = (u) => at(START + sweep * u, radius + width(u) / 2);
  const inner: Curve = (u) => at(START + sweep * u, radius - width(u) / 2);
  const backwards: Curve = (u) => inner(1 - u);
  const beyond = (u: number, by: number) => add(at(START + sweep * u, radius), unit(velocity((v) => at(START + sweep * v, radius), u)), by);
  const body =
    `M${f(outer(0)[0])} ${f(outer(0)[1])}${trace(outer, KNOTS)}` +
    cap(outer(1), velocity(outer, 1), beyond(1, tip / 2), inner(1), velocity(backwards, 0)) +
    trace(backwards, KNOTS.map((u) => 1 - u).toReversed()) +
    `${cap(inner(0), velocity(backwards, 1), beyond(0, -head / 2), outer(0), velocity(outer, 0))}Z`;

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
