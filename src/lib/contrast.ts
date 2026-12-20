/**
 * WCAG contrast of the colours the user may pick (`#rrggbb`). Pure: also run
 * by Node's test runner.
 */

type Rgb = [number, number, number];

const channels = (hex: string): Rgb => {
  const at = (i: number) => Number.parseInt(hex.slice(i, i + 2), 16);
  return [at(1), at(3), at(5)];
};

/** The light of one channel, 0–1. */
const linear = (v: number): number => {
  const c = v / 255;
  return c <= 0.04045 ? c / 12.92 : ((c + 0.055) / 1.055) ** 2.4;
};

function luminance([r, g, b]: Rgb): number {
  return 0.2126 * linear(r) + 0.7152 * linear(g) + 0.0722 * linear(b);
}

function ratio(a: Rgb, b: Rgb): number {
  const [x, y] = [luminance(a), luminance(b)];
  return (Math.max(x, y) + 0.05) / (Math.min(x, y) + 0.05);
}

export const contrast = (a: string, b: string): number => ratio(channels(a), channels(b));

const BLACK: Rgb = [0, 0, 0];
const WHITE: Rgb = [255, 255, 255];

const toHex = (c: Rgb): string => `#${c.map((v) => v.toString(16).padStart(2, "0")).join("")}`;

/** `keep` percent of `base`, the rest `toward`. */
const mixed = (base: Rgb, toward: Rgb, keep: number): Rgb => base.map((v, i) => Math.round((v * keep + toward[i]! * (100 - keep)) / 100)) as Rgb;

function shifted(hex: string, toward: Rgb, backgrounds: readonly string[], min: number): string {
  const base = channels(hex);
  const behind = backgrounds.map(channels);
  for (let keep = 100; keep > 0; keep -= 2) {
    const shade = mixed(base, toward, keep);
    if (behind.every((b) => ratio(shade, b) >= min)) return toHex(shade);
  }
  return toHex(toward);
}

/**
 * `hex`, darkened (same hue) just until it reads as text on every one of the
 * light `backgrounds`; unchanged when it already does.
 */
export const darkenedFor = (hex: string, backgrounds: readonly string[], min = 4.5): string => shifted(hex, BLACK, backgrounds, min);

/** The same for dark `backgrounds`: mixed with white. */
export const lightenedFor = (hex: string, backgrounds: readonly string[], min = 4.5): string => shifted(hex, WHITE, backgrounds, min);

export interface AccentColors {
  /** Text, icons, gauges, the focus ring. */
  ink: string;
  /** A filled button, its hover and the label on it. */
  fill: string;
  fillHover: string;
  onFill: string;
  /** The fill, or the nearest tone seen against the surfaces (≥3:1): a switch's edge, a checkbox. */
  control: string;
}

/**
 * What a picked accent looks like on a palette's `surfaces`: two tones. What
 * lies on the page (`ink`) is fitted to the surfaces; what is filled (`fill`)
 * only to its own label, so on a light palette an amber button stays bright
 * while amber text is deep.
 * A label is white when white is close to readable: the fill is then darkened
 * until it is (4.5:1). Brighter colours (amber, green) keep their fill and take
 * a near-black of their own hue; light palettes do so a little earlier, since
 * darkening a warm colour there turns it brown.
 */
export function accentColors(accent: string, surfaces: readonly string[], dark: boolean): AccentColors {
  const white = contrast("#ffffff", accent) >= (dark ? 3 : 3.4);
  const fill = white ? darkenedFor(accent, ["#ffffff"]) : accent.toLowerCase();
  const visible = dark ? lightenedFor : darkenedFor;
  const base = channels(fill);
  return {
    ink: visible(accent, surfaces, dark ? 3 : 4.5),
    fill,
    // Towards white a bright fill would fade into a light page.
    fillHover: toHex(white ? mixed(base, BLACK, 86) : dark ? mixed(base, WHITE, 86) : mixed(base, BLACK, 93)),
    onFill: white ? "#ffffff" : toHex(mixed(base, BLACK, 10)),
    control: visible(fill, surfaces, 3),
  };
}

/** OKLab: equal steps look equally different. */
function oklab(hex: string): [number, number, number] {
  const [r, g, b] = channels(hex).map(linear) as Rgb;
  const l = Math.cbrt(0.4122214708 * r + 0.5363325363 * g + 0.0514459929 * b);
  const m = Math.cbrt(0.2119034982 * r + 0.6806995451 * g + 0.1073969566 * b);
  const s = Math.cbrt(0.0883024619 * r + 0.2817188376 * g + 0.6299787005 * b);
  return [
    0.2104542553 * l + 0.793617785 * m - 0.0040720468 * s,
    1.9779984951 * l - 2.428592205 * m + 0.4505937099 * s,
    0.0259040371 * l + 0.7827717662 * m - 0.808675766 * s,
  ];
}

/** How different two colours look; black and white are 100 apart. */
export function distance(a: string, b: string): number {
  const [x, y] = [oklab(a), oklab(b)];
  return 100 * Math.hypot(x[0] - y[0], x[1] - y[1], x[2] - y[2]);
}

/** From here on two bars beside each other are told apart at a glance. */
export const APART = 13;

/** Ai blue, violet, teal: never near the amber of a warning. */
const SPARE = { dark: ["#5c9ac4", "#a78bfa", "#2dd4bf"], light: ["#2c668c", "#6d28d9", "#0e6f67"] } as const;

/**
 * The colour of a download beside a picked accent, which installs wear: the
 * palette's `own` one, unless the accent comes too close to it.
 */
export function companionTone(ink: string, own: string, surfaces: readonly string[], dark: boolean): string {
  const seen = (c: string) => surfaces.every((b) => contrast(c, b) >= 3);
  return [own, ...SPARE[dark ? "dark" : "light"]].find((c) => distance(c, ink) >= APART && seen(c)) ?? own;
}
