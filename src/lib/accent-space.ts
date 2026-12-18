/**
 * The space the accent picker walks in: OKLCH (equal steps look equal), only
 * the part sRGB can show (accents are stored as `#rrggbb`), and what
 * `accentColors` makes of each point on a palette. Pure: also run by Node's
 * test runner.
 */
import { type AccentColors, accentColors, APART, contrast, distance } from "./contrast.ts";

export interface Lch {
  /** Lightness, 0–1. */
  l: number;
  /** Chroma, 0–~0.37. */
  c: number;
  /** Hue in degrees, 0–360. */
  h: number;
}

type Rgb = [number, number, number];

const linear = (v: number) => (v <= 0.04045 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4);
const encoded = (v: number) => (v <= 0.0031308 ? 12.92 * v : 1.055 * v ** (1 / 2.4) - 0.055);

/** Linear sRGB of a point; outside 0–1 when sRGB cannot show it. */
function linearRgb({ l, c, h }: Lch): Rgb {
  const a = c * Math.cos((h * Math.PI) / 180);
  const b = c * Math.sin((h * Math.PI) / 180);
  const l_ = (l + 0.3963377774 * a + 0.2158037573 * b) ** 3;
  const m_ = (l - 0.1055613458 * a - 0.0638541728 * b) ** 3;
  const s_ = (l - 0.0894841775 * a - 1.291485548 * b) ** 3;
  return [
    4.0767416621 * l_ - 3.3077115913 * m_ + 0.2309699292 * s_,
    -1.2684380046 * l_ + 2.6097574011 * m_ - 0.3413193965 * s_,
    -0.0041960863 * l_ - 0.7034186147 * m_ + 1.707614701 * s_,
  ];
}

const EPS = 1e-4;
export const inGamut = (p: Lch): boolean => linearRgb(p).every((v) => v >= -EPS && v <= 1 + EPS);

/** 0–255 channels of a point sRGB can show (clamped), for drawing. */
export function rgb255(p: Lch): Rgb {
  return linearRgb(p).map((v) => Math.round(255 * Math.min(1, Math.max(0, encoded(Math.min(1, Math.max(0, v))))))) as Rgb;
}

/** The most chroma sRGB shows at this lightness and hue. */
export function maxChroma(l: number, h: number): number {
  let lo = 0;
  let hi = 0.4;
  for (let i = 0; i < 18; i++) {
    const mid = (lo + hi) / 2;
    if (inGamut({ l, c: mid, h })) lo = mid;
    else hi = mid;
  }
  return lo;
}

/** Where a hue is most colourful: its chroma there is the plane's right edge. */
export function cusp(h: number): { l: number; c: number } {
  let best = { l: 0.5, c: 0 };
  for (let l = 0.05; l < 1; l += 0.01) {
    const c = maxChroma(l, h);
    if (c > best.c) best = { l, c };
  }
  return best;
}

/** The point sRGB can show: chroma reduced, lightness and hue kept. */
export const fitted = (p: Lch): Lch => (inGamut(p) ? p : { ...p, c: maxChroma(p.l, p.h) });

export function toHex(p: Lch): string {
  return `#${rgb255(fitted(p))
    .map((v) => v.toString(16).padStart(2, "0"))
    .join("")}`;
}

export function fromHex(hex: string, hueIfGrey = 0): Lch {
  const [r, g, b] = [1, 3, 5].map((i) => linear(Number.parseInt(hex.slice(i, i + 2), 16) / 255)) as Rgb;
  const l = Math.cbrt(0.4122214708 * r + 0.5363325363 * g + 0.0514459929 * b);
  const m = Math.cbrt(0.2119034982 * r + 0.6806995451 * g + 0.1073969566 * b);
  const s = Math.cbrt(0.0883024619 * r + 0.2817188376 * g + 0.6299787005 * b);
  const L = 0.2104542553 * l + 0.793617785 * m - 0.0040720468 * s;
  const A = 1.9779984951 * l - 2.428592205 * m + 0.4505937099 * s;
  const B = 0.0259040371 * l + 0.7827717662 * m - 0.808675766 * s;
  const c = Math.hypot(A, B);
  const h = c < 0.002 ? hueIfGrey : ((Math.atan2(B, A) * 180) / Math.PI + 360) % 360;
  return { l: L, c, h };
}

/** The palette an accent is judged on: its surfaces and the two colours an accent must not be mistaken for. */
export interface Stage {
  surfaces: readonly string[];
  dark: boolean;
  warning: string;
  destructive: string;
  /** The palette's own accent (`--brand`). */
  own: string;
  /** Closer than this to the warning or the error colour is "taken for it" (`stageOf`). */
  near: number;
}

/**
 * A palette's tokens as the picker judges them. The palette's own accent is
 * the yardstick: a pick is taken for a status colour only when it comes
 * closer than the palette's own accent does (Warm Paper's burnt orange sits
 * nearer its brick red than `APART`), and never from further than `APART`.
 */
export function stageOf(tokens: Omit<Stage, "near">): Stage {
  const colors = accentColors(tokens.own, tokens.surfaces, tokens.dark);
  const own = Math.min(mistakenFor(colors, tokens.warning), mistakenFor(colors, tokens.destructive));
  return { ...tokens, near: Math.min(APART, own - 0.5) };
}

/**
 * What the engine does with a colour, worst first:
 * - `faint`: a filled button melts into the surfaces;
 * - `warning` / `danger`: reads as the warning or the error colour;
 * - `grey`: hardly a colour, selection stops standing out;
 * - `shifted`: fine, but text or fill is moved away from the pick;
 * - `exact`: painted as picked.
 */
export type Verdict = "faint" | "warning" | "danger" | "grey" | "shifted" | "exact";

/** Below this a button's edge disappears into the card it sits on. */
export const FAINT = 1.5;
/** Up to this the eye takes the derived tone for the pick itself. */
export const SHIFT = 9;
const GREY = 0.035;

/** Hues further apart than this are not taken for each other, however close the tones. */
const SAME_HUE = 45;

/**
 * How close (as `distance`) the accent's text or fill comes to a status
 * colour; a different hue never counts (deep teal is not the olive warning).
 */
export function mistakenFor(colors: AccentColors, other: string): number {
  const o = fromHex(other);
  return Math.min(
    ...[colors.ink, colors.fill].map((tone) => {
      const t = fromHex(tone);
      const turn = Math.abs(((t.h - o.h + 540) % 360) - 180);
      return t.c > GREY && o.c > GREY && turn > SAME_HUE ? Number.POSITIVE_INFINITY : distance(tone, other);
    }),
  );
}

export interface Judgement {
  verdict: Verdict;
  colors: AccentColors;
  /** Label on the button (`onFill` on `fill`). */
  label: number;
  /** Text and icons (`ink`) on the worst surface. */
  ink: number;
  /** The button against the surfaces it sits on. */
  edge: number;
}

export function judge(hex: string, stage: Stage, chroma = fromHex(hex).c): Judgement {
  const colors = accentColors(hex, stage.surfaces, stage.dark);
  const edge = Math.min(...stage.surfaces.map((s) => contrast(colors.fill, s)));
  const warning = mistakenFor(colors, stage.warning);
  const danger = mistakenFor(colors, stage.destructive);
  const verdict: Verdict =
    edge < FAINT
      ? "faint"
      : Math.min(warning, danger) < stage.near
        ? warning < danger
          ? "warning"
          : "danger"
        : chroma < GREY
            ? "grey"
            : Math.max(distance(colors.ink, hex), distance(colors.fill, hex)) > SHIFT
              ? "shifted"
              : "exact";
  return {
    verdict,
    colors,
    label: contrast(colors.onFill, colors.fill),
    ink: Math.min(...stage.surfaces.map((s) => contrast(colors.ink, s))),
    edge,
  };
}

/** The verdicts the plane hatches: the picker steers away from them. */
export const avoided = (v: Verdict): boolean => v === "faint" || v === "warning" || v === "danger";

/**
 * The nearest point the engine paints without a problem. A button that melts
 * into the card moves in lightness (same hue); a colour mistaken for the
 * warning or the error moves in hue (same lightness and chroma), since a darker
 * amber is still amber, only browner. `null` when none lies within reach.
 */
export function nearestSafe(p: Lch, stage: Stage): Lch | null {
  const from = toHex(p);
  const verdict = judge(from, stage, p.c).verdict;
  const ok = (q: Lch) => q.l >= 0.05 && q.l <= 0.98 && !avoided(judge(toHex(q), stage, q.c).verdict);
  const walk = (step: (i: number) => Lch, limit: number): Lch | null => {
    for (let i = 1; i <= limit; i++) {
      const q = fitted(step(i));
      if (ok(q)) return q;
    }
    return null;
  };
  const byHue = () => [walk((i) => ({ ...p, h: (p.h + i * 2) % 360 }), 60), walk((i) => ({ ...p, h: (p.h - i * 2 + 360) % 360 }), 60)];
  const byLight = () => [walk((i) => ({ ...p, l: p.l + i * 0.01 }), 60), walk((i) => ({ ...p, l: p.l - i * 0.01 }), 60)];
  const found = (verdict === "faint" ? byLight() : byHue()).filter((q): q is Lch => q !== null);
  const pool = found.length > 0 ? found : [...byLight(), ...byHue()].filter((q): q is Lch => q !== null);
  let best: { q: Lch; d: number } | null = null;
  for (const q of pool) {
    const d = distance(toHex(q), from);
    if (!best || d < best.d) best = { q, d };
  }
  return best?.q ?? null;
}

/** Hue turns of the pick (analogous, split, complement), each moved to a safe point. */
export const HARMONIES = [-30, 30, 150, 180, 210] as const;

/**
 * A turned hue keeps the pick's place within its own gamut: as colourful
 * relative to what the hue can reach, and as far from its brightest point,
 * so violet's complement is a clear yellow, not an olive.
 */
export function harmonies(p: Lch, stage: Stage): Array<{ turn: number; hex: string }> {
  const here = cusp(p.h);
  return HARMONIES.flatMap((turn) => {
    const h = (p.h + turn + 360) % 360;
    const there = cusp(h);
    const l = Math.min(PLANE_L[0], Math.max(PLANE_L[1], p.l + (there.l - here.l) * 0.6));
    const q = { l, c: (fitted(p).c / here.c) * there.c, h };
    const safe = avoided(judge(toHex(q), stage, q.c).verdict) ? nearestSafe(q, stage) : fitted(q);
    // Moved so far it is another colour: that turn has no good tone here.
    return safe && distance(toHex(safe), toHex(q)) < 14 ? [{ turn, hex: toHex(safe) }] : [];
  });
}

/** Lightness the plane shows, top to bottom. */
export const PLANE_L = [0.97, 0.16] as const;

/** Lightness at `t` (0 top, 1 bottom) of the plane. */
export const planeLight = (t: number): number => PLANE_L[0] - t * (PLANE_L[0] - PLANE_L[1]);

/**
 * The plane's colourful side at one hue: for `rows + 1` lightnesses top to
 * bottom, the most chroma sRGB shows as a share (0–1) of `edge`, the width's
 * chroma (`cusp(h).c`). Beyond it the plane is empty.
 */
export function gamutEdge(h: number, edge: number, rows: number): number[] {
  return Array.from({ length: rows + 1 }, (_, i) => Math.min(1, maxChroma(planeLight(i / rows), h) / edge));
}

/** A hue at its most telling: the hue strip's colour. */
export const vivid = (h: number): Lch => ({ l: 0.74, c: maxChroma(0.74, h) * 0.92, h });

/** One keyboard step of the plane or the hue strip; Shift takes a big one. */
export function nudge(p: Lch, key: string, big: boolean, target: "plane" | "hue", cusp: number): Lch | null {
  const sign = key === "ArrowRight" || key === "ArrowUp" ? 1 : key === "ArrowLeft" || key === "ArrowDown" ? -1 : 0;
  if (sign === 0) return null;
  if (target === "hue") return { ...p, h: (p.h + sign * (big ? 10 : 1) + 360) % 360 };
  if (key === "ArrowUp" || key === "ArrowDown") {
    const l = Math.min(PLANE_L[0], Math.max(PLANE_L[1], p.l + sign * (big ? 0.05 : 0.01)));
    return { ...p, l };
  }
  const c = Math.min(maxChroma(p.l, p.h), Math.max(0, fitted(p).c + sign * cusp * (big ? 0.1 : 0.02)));
  return { ...p, c };
}
