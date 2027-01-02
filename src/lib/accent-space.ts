/**
 * The space the accent picker walks in: OKLCH (equal steps look equal), only
 * the part sRGB can show (accents are stored as `#rrggbb`), and what the
 * engine makes of each point on a palette: `accentColors` on a dark one,
 * `pastelColors` on a light one (the light palettes are pastel). Pure: also
 * run by Node's test runner.
 */
import { type AccentColors, accentColors, APART, contrast, darkenedFor, distance } from "./contrast.ts";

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

/** 0–255 channels of a point sRGB can show (clamped). */
function rgb255(p: Lch): Rgb {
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

/**
 * A picked accent on a light palette: the shape of the light palettes' own
 * pastel accents (`index.css`), drawn from the picked colour's hue. A soft
 * fill with a deep label of its own hue, and an ink deep enough to read as
 * text on the page; the pick's lightness does not reach it.
 */
export function pastelColors(accent: string, surfaces: readonly string[]): AccentColors {
  const { c, h } = fromHex(accent.toLowerCase());
  const deep = Math.min(0.12, c);
  const fill = pastelFill(accent);
  const fillHover = toHex({ l: 0.81, c: pastelChroma(c), h });
  const ink = darkenedFor(toHex({ l: 0.5, c: deep, h }), surfaces, 4.5);
  // A little over 3:1: in a row of radios it lies on a ground a shade darker than the page (`--segment`).
  const control = darkenedFor(toHex({ l: 0.62, c: deep, h }), surfaces, 3.2);
  const label = toHex({ l: 0.25, c: Math.min(0.05, c * 0.4), h });
  const onFill = contrast(label, fill) >= 4.5 && contrast(label, fillHover) >= 4.5 ? label : darkenedFor(label, [fill, fillHover], 4.5);
  return { ink, fill, fillHover, onFill, control };
}

// A grey stays grey; a loud colour is calmed, like the palettes' own pastels.
const pastelChroma = (c: number) => Math.min(0.085, c * 0.55 + 0.015);

/**
 * The pastel button fill of `accent`: on every light palette the same (only
 * the ink and the switch's edge depend on the surfaces), so a swatch can show
 * it without the palette.
 */
export function pastelFill(accent: string): string {
  const { c, h } = fromHex(accent.toLowerCase());
  return toHex({ l: 0.85, c: pastelChroma(c), h });
}

/** What the engine paints for `accent` on a palette (`paintAccent`). */
export const colorsOn = (accent: string, on: { surfaces: readonly string[]; dark: boolean }): AccentColors =>
  on.dark ? accentColors(accent, on.surfaces, true) : pastelColors(accent, on.surfaces);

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
  const colors = colorsOn(tokens.own, tokens);
  const own = Math.min(mistakenFor(colors, tokens.warning), mistakenFor(colors, tokens.destructive));
  return { ...tokens, near: Math.min(APART, own - 0.5) };
}

/**
 * What the engine does with a colour, worst first:
 * - `faint`: a button's fill melts into the surfaces (dark only: a pastel fill
 *   is soft by design, its label and the switch's edge read);
 * - `warning` / `danger`: reads as the warning or the error colour;
 * - `grey`: hardly a colour, selection stops standing out;
 * - `shifted`: fine, but text or fill is moved away from the pick;
 * - `exact`: painted as picked.
 */
export type Verdict = "faint" | "warning" | "danger" | "grey" | "shifted" | "exact";

/** Below this only its edge (`--brand-control`) still tells a filled button from the card it sits on. */
export const FAINT = 1.5;
/** Up to this the eye takes the derived tone for the pick itself. */
export const SHIFT = 9;
const GREY = 0.035;

/** Hues further apart than this are not taken for each other, however close the tones. */
const SAME_HUE = 45;

/**
 * How close (as `distance`) the accent's text or fill comes to a status
 * colour; a different hue never counts (deep teal is not the olive warning),
 * nor does a grey beside a colourful one (a grey is not the amber warning).
 */
export function mistakenFor(colors: AccentColors, other: string): number {
  const o = fromHex(other);
  return Math.min(
    ...[colors.ink, colors.fill].map((tone) => {
      const t = fromHex(tone);
      const turn = Math.abs(((t.h - o.h + 540) % 360) - 180);
      const apart = o.c > GREY && (t.c <= GREY || turn > SAME_HUE);
      return apart ? Number.POSITIVE_INFINITY : distance(tone, other);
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
  const colors = colorsOn(hex, stage);
  const edge = Math.min(...stage.surfaces.map((s) => contrast(colors.fill, s)));
  const warning = mistakenFor(colors, stage.warning);
  const danger = mistakenFor(colors, stage.destructive);
  const verdict: Verdict =
    stage.dark && edge < FAINT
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

/** The verdicts the picker warns about and offers a way out of. */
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

/**
 * The picker's sliders: hue, colourfulness and (dark only) lightness. On a
 * dark palette colourfulness is a share of what sRGB shows at that hue and
 * lightness, so every point of the slider is a real colour. On a light one
 * the pastel takes only hue and chroma, and its chroma stops changing at
 * `PASTEL_C`: lightness has no slider there.
 */
export interface Pick {
  h: number;
  /** 0–1. */
  s: number;
  l: number;
  /** A typed or stored colour, kept as it is until a slider moves. */
  hex?: string | undefined;
}

/** The lightness the dark slider spans: darker melts into the card, lighter is white. */
export const PICK_L = [0.45, 0.93] as const;
/** Above this chroma `pastelColors` no longer changes. */
export const PASTEL_C = 0.14;
/** The light slider's colours are drawn at this lightness (any would do: the pastel ignores it). */
const PASTEL_L = 0.64;

export function pickHex(q: Pick, dark: boolean): string {
  if (q.hex) return q.hex;
  return dark ? toHex({ l: q.l, c: q.s * maxChroma(q.l, q.h), h: q.h }) : toHex(fitted({ l: PASTEL_L, c: q.s * PASTEL_C, h: q.h }));
}

export function pickOf(hex: string, dark: boolean): Pick {
  const p = fromHex(hex);
  if (!dark) return { h: p.h, l: PASTEL_L, s: Math.min(1, p.c / PASTEL_C), hex };
  const l = Math.min(PICK_L[1], Math.max(PICK_L[0], p.l));
  const max = maxChroma(l, p.h);
  return { h: p.h, l, s: max > 0 ? Math.min(1, p.c / max) : 0, hex };
}
