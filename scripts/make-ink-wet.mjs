/**
 * Writes the wet state of the empty-page drawings, `src/assets/ink/<name>-wet.png`: `pnpm ink:wet`.
 * `InkArt settle` lays it over the dry drawing the first time a drawing shows in a session and lets
 * it fade (docs/DESIGN.md, "ıslaktan kuruya"): the ink looks freshly laid, then dries.
 *
 * Wet ink has run a little into the paper: the strokes swell by up to about 5 px (more along some
 * fibres than others, so the swell wanders with noise), the rim is soft and grainy rather than a
 * smooth glow (a smooth one read as a glow on dark themes). Half the size of the dry file: it is
 * soft anyway, and the ink budget (`scripts/ink-assets.test.mjs`) is shared.
 */
import { writeFileSync } from "node:fs";
import { fileURLToPath } from "node:url";
import { blur, decodeAlpha, distanceToInk, encodeMask, halve, noise } from "./ink-png.mjs";

/** The drawings an `EmptyState` (or the empty Downloads page) shows. */
const NAMES = ["empty-library", "empty-downloads", "empty-backups", "empty-network", "empty-media", "error-blot", "enso-open"];

const folder = fileURLToPath(new URL("../src/assets/ink/", import.meta.url));

for (const name of NAMES) {
  const { w, h, alpha } = decodeAlpha(`${folder}${name}.png`);
  const distance = distanceToInk(alpha, w, h);
  // File pixels are twice the drawn size: a reach of 2–11 here is 1–5.5 px on screen.
  const swollen = new Float64Array(w * h);
  for (let y = 0; y < h; y++) {
    for (let x = 0; x < w; x++) {
      const i = y * w + x;
      const reach = 2 + 9 * (0.55 * noise(x, y, 18, 31) + 0.45 * noise(x, y, 5, 37));
      swollen[i] = Math.max(alpha[i], Math.max(0, Math.min(1, reach + 0.5 - distance[i])) * 0.7);
    }
  }
  const soft = blur(swollen, w, h, 4);
  const wet = new Float64Array(w * h);
  for (let y = 0; y < h; y++) {
    for (let x = 0; x < w; x++) {
      const i = y * w + x;
      // Only the rim is grainy: the stroke itself stays whole.
      const grain = alpha[i] > 0.5 ? 1 : 0.55 + 0.45 * (0.6 * noise(x, y, 2, 41) + 0.4 * noise(x, y, 1.3, 43));
      wet[i] = Math.min(1, Math.max(soft[i] * grain, alpha[i] * 0.92));
    }
  }
  const half = halve(wet, w, h);
  const png = encodeMask(half.w, half.h, half.alpha);
  writeFileSync(`${folder}${name}-wet.png`, png);
  console.log(`${name}-wet.png: ${half.w}×${half.h}, ${(png.length / 1024).toFixed(1)} kB`);
}
