/**
 * Pure geometry of the Vanta Deck mark inside the app (`LogoMark`, `VantaLoader`): the ensō of the
 * app icon, tuned for the size it is drawn at. From 36 px it has the icon's own proportions; towards
 * 16 px the ring and the dot grow heavier and the gap opens, or they would fade into the page.
 *
 * The ring itself is a picture, `src/assets/logo/ring-<size>.png`: `pnpm logo:masks`
 * (`scripts/make-logo-masks.mjs`) bends the icon's brush to this shape. Change a number here and run
 * it again. No runtime imports: also run by Node (that script and `pnpm test`).
 */

/** The ring and the dot as shares of the size; angles in degrees, 0 = 3 o'clock, clockwise (SVG y-down). */
export interface MarkShape {
  /** 0 = as the app icon, 1 = tuned for 16 px and below. */
  weight: number;
  /** Outer radius of the ring. */
  outer: number;
  /** Width of the ring where the brush lands, and where it lifts off. */
  head: number;
  tip: number;
  /** Centre of the round head, just before 12 o'clock; the brush then goes counter-clockwise. */
  from: number;
  /** Where the tail lifts off. */
  to: number;
  dotRadius: number;
  dotOrbit: number;
  dotAngle: number;
}

export interface BrushGeometry {
  /** viewBox side (= the rendered size it was tuned for). */
  size: number;
  c: number;
  /** Dot radius and centre. */
  dot: number;
  dotPoint: readonly [number, number];
  /** Centre-line arc that paints the ring as its dash opens (`pathLength = 1`). */
  guide: string;
  guideRadius: number;
  guideWidth: number;
  guideFrom: number;
  guideTo: number;
  /** Guide length before the head, and from the head to the tail, as shares of the guide. */
  lead: number;
  span: number;
}

/** Dash offset that hides the whole guide (the dash sits just before its start). */
export const GUIDE_HIDDEN = 1.02;

/** Right edge of the head: just past 12 o'clock, at every size. */
const HEAD_END = 272;

const rad = (d: number) => (d * Math.PI) / 180;
const deg = (r: number) => (r * 180) / Math.PI;
const mix = (icon: number, small: number, weight: number) => icon + (small - icon) * weight;
const f = (n: number) => (Math.round(n * 1e4) / 1e4).toString();

export function markShape(size: number): MarkShape {
  const weight = Math.min(1, Math.max(0, (36 - size) / 20));
  const outer = mix(0.455, 0.45, weight);
  const head = mix(0.122, 0.165, weight);
  return {
    weight,
    outer,
    head,
    // Never thinner than a pixel.
    tip: Math.max(mix(0.02, 0.07, weight), 1 / size),
    from: HEAD_END - deg(head / 2 / (outer - head / 2)),
    to: mix(-42, -24, weight),
    dotRadius: mix(0.0705, 0.1, weight),
    dotOrbit: mix(0.415, 0.375, weight),
    dotAngle: mix(-66.6, -57, weight),
  };
}

const cache = new Map<number, BrushGeometry>();

export function brushGeometry(requested: number): BrushGeometry {
  const size = Math.max(12, Math.round(requested));
  const hit = cache.get(size);
  if (hit) return hit;

  const shape = markShape(size);
  const c = size / 2;
  const at = (r: number, angle: number) => [c + r * Math.cos(rad(angle)), c + r * Math.sin(rad(angle))] as const;

  // Wide enough for the ring's soft edge and the loose bristles on both sides of it; its round start
  // stays off the tail, which the brush only reaches at the end.
  const guideRadius = (shape.outer - shape.head / 2) * size;
  const guideWidth = Math.max(0.185, shape.head * 1.2) * size + 1.6;
  const end = deg(guideWidth / 2 / guideRadius);
  const guideFrom = HEAD_END + end;
  const guideTo = shape.to - 6;
  const [x0, y0] = at(guideRadius, guideFrom);
  const [x1, y1] = at(guideRadius, guideTo);
  const length = guideFrom - guideTo;

  const geometry: BrushGeometry = {
    size,
    c,
    dot: shape.dotRadius * size,
    dotPoint: at(shape.dotOrbit * size, shape.dotAngle),
    guide: `M${f(x0)} ${f(y0)}A${f(guideRadius)} ${f(guideRadius)} 0 1 0 ${f(x1)} ${f(y1)}`,
    guideRadius,
    guideWidth,
    guideFrom,
    guideTo,
    lead: (guideFrom - shape.from) / length,
    span: (shape.from - shape.to) / length,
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
