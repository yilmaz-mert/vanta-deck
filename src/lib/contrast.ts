/**
 * WCAG contrast of the colours the user may pick (`#rrggbb`). Pure: also run
 * by Node's test runner.
 */

type Rgb = [number, number, number];

const channels = (hex: string): Rgb => {
  const at = (i: number) => Number.parseInt(hex.slice(i, i + 2), 16);
  return [at(1), at(3), at(5)];
};

function luminance([r, g, b]: Rgb): number {
  const linear = (v: number) => {
    const c = v / 255;
    return c <= 0.04045 ? c / 12.92 : ((c + 0.055) / 1.055) ** 2.4;
  };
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
  /** A filled control without a label (switch, checkbox). */
  control: string;
}

/**
 * What a picked accent looks like on a palette's `surfaces`.
 * A label stays white when white is close to readable (≥3:1): the fill is
 * darkened until it is (4.5:1). Bright colours (amber, green) keep their fill
 * and take black. Hover always moves away from the label's colour.
 */
export function accentColors(accent: string, surfaces: readonly string[], dark: boolean): AccentColors {
  const white = contrast("#ffffff", accent) >= 3;
  const fill = white ? darkenedFor(accent, ["#ffffff"]) : accent.toLowerCase();
  const visible = dark ? lightenedFor : darkenedFor;
  return {
    ink: visible(accent, surfaces, dark ? 3 : 4.5),
    fill,
    fillHover: toHex(mixed(channels(fill), white ? BLACK : WHITE, 86)),
    onFill: white ? "#ffffff" : "#000000",
    control: visible(fill, surfaces, 3),
  };
}
