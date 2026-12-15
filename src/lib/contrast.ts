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

/** Black or white, whichever reads better on `hex` (one of them is always ≥4.5:1). */
export const readableOn = (hex: string): string => (contrast("#ffffff", hex) >= contrast("#000000", hex) ? "#ffffff" : "#000000");

/**
 * `hex`, darkened (same hue) just until it reads as text on every one of the
 * light `backgrounds`; unchanged when it already does.
 */
export function darkenedFor(hex: string, backgrounds: readonly string[], min = 4.5): string {
  const base = channels(hex);
  const behind = backgrounds.map(channels);
  for (let keep = 100; keep > 0; keep -= 2) {
    const shade = base.map((v) => Math.round((v * keep) / 100)) as Rgb;
    if (behind.every((b) => ratio(shade, b) >= min)) return `#${shade.map((v) => v.toString(16).padStart(2, "0")).join("")}`;
  }
  return "#000000";
}
