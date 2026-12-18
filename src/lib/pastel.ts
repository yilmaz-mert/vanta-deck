/**
 * A picked accent on a light palette: the same shape as the light palettes'
 * own pastel accents (`index.css`), drawn from the picked
 * colour's hue. A soft fill with a deep label of its own hue, and an ink deep
 * enough to read as text on the page. Pure: also run by Node's test runner.
 */
import { fromHex, toHex } from "./accent-space.ts";
import { type AccentColors, contrast, darkenedFor } from "./contrast.ts";

/** The pastel tones of `accent` on a light palette's `surfaces`. */
export function pastelColors(accent: string, surfaces: readonly string[]): AccentColors {
  const { c, h } = fromHex(accent.toLowerCase());
  // A grey stays grey; a loud colour is calmed, like the palettes' own pastels.
  const soft = Math.min(0.085, c * 0.55 + 0.015);
  const deep = Math.min(0.12, c);
  const fill = toHex({ l: 0.85, c: soft, h });
  const fillHover = toHex({ l: 0.81, c: soft, h });
  const ink = darkenedFor(toHex({ l: 0.5, c: deep, h }), surfaces, 4.5);
  const control = darkenedFor(toHex({ l: 0.62, c: deep, h }), surfaces, 3);
  const label = toHex({ l: 0.25, c: Math.min(0.05, c * 0.4), h });
  const onFill = contrast(label, fill) >= 4.5 && contrast(label, fillHover) >= 4.5 ? label : darkenedFor(label, [fill, fillHover], 4.5);
  return { ink, fill, fillHover, onFill, control };
}
