/**
 * Pure optical geometry of the Vanta Deck mark up to 96 px: `LogoMark` and
 * `VantaLoader` draw this one outline (the splash paints the same arc with
 * bristles, `features/splash/ink.ts`).
 *
 * The outer wall is a strictly constant circular arc (4 symmetric cubics,
 * `R_out = 0.425 * size`). The inner wall is a 6-span clamped C2/G2 cubic
 * spline following a cosine taper (`dw/dt = 0` at both caps), joined by two
 * symmetric 90° round-cap cubics at each end with exact C1 tangent continuity.
 * No runtime imports: also run by Node (`pnpm test`).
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

const START_DEG = 264; // 6° CCW left of 12 o'clock (SVG y-down)
const END_DEG = -8; // 8° above 3 o'clock
const SWEEP_DEG = START_DEG - END_DEG; // 272° CCW
const N_OUT = 4;
const N_IN = 6;
const K90 = (4 / 3) * Math.tan(Math.PI / 8);

const deg = (d: number) => (d * Math.PI) / 180;
const f = (n: number) => (Math.round(n * 1e4) / 1e4).toString();

type Point = readonly [number, number];

const num = (arr: ReadonlyArray<number>, i: number): number => arr[i] ?? 0;

function clampedSpline1D(y: ReadonlyArray<number>, m0: number, mn: number): number[] {
  const n = y.length - 1;
  const k = n - 1;
  const a = Array<number>(k).fill(1);
  const b = Array<number>(k).fill(4);
  const c = Array<number>(k).fill(1);
  const rhs = Array<number>(k).fill(0);
  for (let i = 1; i <= k; i++) rhs[i - 1] = 3 * (num(y, i + 1) - num(y, i - 1));
  rhs[0] = num(rhs, 0) - m0;
  rhs[k - 1] = num(rhs, k - 1) - mn;
  for (let i = 1; i < k; i++) {
    const w = num(a, i) / num(b, i - 1);
    b[i] = num(b, i) - w * num(c, i - 1);
    rhs[i] = num(rhs, i) - w * num(rhs, i - 1);
  }
  const m = Array<number>(n + 1).fill(0);
  m[0] = m0;
  m[n] = mn;
  m[k] = num(rhs, k - 1) / num(b, k - 1);
  for (let i = k - 2; i >= 0; i--) m[i + 1] = (num(rhs, i) - num(c, i) * num(m, i + 2)) / num(b, i);
  return m;
}

const cache = new Map<number, BrushGeometry>();

export function brushGeometry(requested: number): BrushGeometry {
  const size = Math.max(12, Math.round(requested));
  const hit = cache.get(size);
  if (hit) return hit;

  const c = size / 2;
  const rOut = size * 0.425;
  const head = size * 0.188;
  // Keep tip >= 1.25 px at tiny icon sizes (12-16 px) so anti-aliasing stays solid.
  const tip = Math.max(size <= 16 ? 1.25 : 0, size * 0.076);
  const startRad = deg(START_DEG);
  const sweepRad = deg(SWEEP_DEG);

  const width = (t: number) => head - (head - tip) * (0.5 - 0.5 * Math.cos(Math.PI * t));
  const dwidth = (t: number) => -(head - tip) * (0.5 * Math.PI * Math.sin(Math.PI * t));

  const cubics: Array<[Point, Point, Point, Point]> = [];

  // Outer pure circular arc (4 x 68°).
  const stepOut = sweepRad / N_OUT;
  const kOut = (4 / 3) * Math.tan(stepOut / 4);
  for (let i = 0; i < N_OUT; i++) {
    const a0 = startRad - stepOut * i;
    const a1 = startRad - stepOut * (i + 1);
    const p0: Point = [c + rOut * Math.cos(a0), c + rOut * Math.sin(a0)];
    const p3: Point = [c + rOut * Math.cos(a1), c + rOut * Math.sin(a1)];
    const t0: Point = [Math.sin(a0), -Math.cos(a0)];
    const t1: Point = [Math.sin(a1), -Math.cos(a1)];
    cubics.push([
      p0,
      [p0[0] + t0[0] * rOut * kOut, p0[1] + t0[1] * rOut * kOut],
      [p3[0] - t1[0] * rOut * kOut, p3[1] - t1[1] * rOut * kOut],
      p3,
    ]);
  }

  function addRoundCap(aDeg: number, rCap: number, forward: boolean) {
    const a = deg(aDeg);
    const rMid = rOut - rCap;
    const mx = c + rMid * Math.cos(a);
    const my = c + rMid * Math.sin(a);
    const rx = Math.cos(a);
    const ry = Math.sin(a);
    const tx = Math.sin(a);
    const ty = -Math.cos(a);
    const dir = forward ? 1 : -1;
    const rDir = forward ? -1 : 1;
    const s0: Point = [mx - rx * rDir * rCap, my - ry * rDir * rCap];
    const apex: Point = [mx + tx * dir * rCap, my + ty * dir * rCap];
    const s1: Point = [mx + rx * rDir * rCap, my + ry * rDir * rCap];
    cubics.push([
      s0,
      [s0[0] + tx * dir * rCap * K90, s0[1] + ty * dir * rCap * K90],
      [apex[0] - rx * rDir * rCap * K90, apex[1] - ry * rDir * rCap * K90],
      apex,
    ]);
    cubics.push([
      apex,
      [apex[0] + rx * rDir * rCap * K90, apex[1] + ry * rDir * rCap * K90],
      [s1[0] + tx * dir * rCap * K90, s1[1] + ty * dir * rCap * K90],
      s1,
    ]);
  }

  addRoundCap(END_DEG, tip / 2, true);

  // Inner cosine-tapered spiral (exact clamped C2/G2 cubic spline, t = 1 -> 0).
  const xs: number[] = [];
  const ys: number[] = [];
  for (let i = 0; i <= N_IN; i++) {
    const t = 1 - i / N_IN;
    const a = startRad - sweepRad * t;
    const r = rOut - width(t);
    xs.push(c + r * Math.cos(a));
    ys.push(c + r * Math.sin(a));
  }
  const derivAt = (t: number): Point => {
    const a = startRad - sweepRad * t;
    const r = rOut - width(t);
    const dr = -dwidth(t);
    const s = -1 / N_IN;
    return [(dr * Math.cos(a) + r * Math.sin(a) * sweepRad) * s, (dr * Math.sin(a) - r * Math.cos(a) * sweepRad) * s];
  };
  const d0 = derivAt(1);
  const dn = derivAt(0);
  const mx = clampedSpline1D(xs, d0[0], dn[0]);
  const my = clampedSpline1D(ys, d0[1], dn[1]);
  for (let i = 0; i < N_IN; i++) {
    const p0: Point = [num(xs, i), num(ys, i)];
    const p3: Point = [num(xs, i + 1), num(ys, i + 1)];
    cubics.push([
      p0,
      [p0[0] + num(mx, i) / 3, p0[1] + num(my, i) / 3],
      [p3[0] - num(mx, i + 1) / 3, p3[1] - num(my, i + 1) / 3],
      p3,
    ]);
  }

  addRoundCap(START_DEG, head / 2, false);

  const first = cubics[0]?.[0] ?? [c, c];
  const body =
    `M${f(first[0])} ${f(first[1])}` +
    cubics.map(([, p1, p2, p3]) => `C${f(p1[0])} ${f(p1[1])} ${f(p2[0])} ${f(p2[1])} ${f(p3[0])} ${f(p3[1])}`).join("") +
    "Z";

  // Reveal mask guide arc: sits well clear of the opposite cap while covering [rOut - head, rOut].
  const guideR = rOut - head / 2;
  const guideWidth = size * 0.22;
  const preDeg = 36;
  const postDeg = 8;
  const totalDeg = preDeg + SWEEP_DEG + postDeg;
  const gStart = deg(START_DEG + preDeg);
  const gEnd = deg(END_DEG - postDeg);
  const gx0 = c + guideR * Math.cos(gStart);
  const gy0 = c + guideR * Math.sin(gStart);
  const gx1 = c + guideR * Math.cos(gEnd);
  const gy1 = c + guideR * Math.sin(gEnd);
  const guide = `M${f(gx0)} ${f(gy0)}A${f(guideR)} ${f(guideR)} 0 1 0 ${f(gx1)} ${f(gy1)}`;

  const orbit = size * 0.32;
  const dotPoint: Point = [c + orbit * Math.SQRT1_2, c - orbit * Math.SQRT1_2];

  const geometry: BrushGeometry = {
    size,
    c,
    radius: rOut - (head + tip) / 4,
    head,
    tip,
    dot: size * 0.106,
    sweep: SWEEP_DEG,
    body,
    guide,
    guideWidth,
    lead: preDeg / totalDeg,
    span: SWEEP_DEG / totalDeg,
    dotPoint,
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
