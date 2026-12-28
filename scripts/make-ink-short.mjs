/**
 * Writes the short brush strokes of the collapsed sidebar, `src/assets/ink/stroke-{wet,dry}-short.png`:
 * `pnpm ink:short`.
 *
 * The long strokes are 233 px on screen and the collapsed row has 53: squeezed into it, their dry end
 * shrank to a frayed edge and the rest read as a box. The short one is the end of the same drawing,
 * where the brush runs dry, drawn together only a little (1.6 times, not 4). It starts at the window's edge.
 */
import { writeFileSync } from "node:fs";
import { fileURLToPath } from "node:url";
import { decodeAlpha, encodeMask } from "./ink-png.mjs";

/** Twice the 53 px it is drawn at. */
const WIDTH = 106;
/** Pixels of the long file in one of the short one. */
const STEP = 1.6;
/**
 * `head`: the dry stroke has little ink left near its end, too little to show how far an install is.
 * So it begins with a fuller piece (from px `at` of the long file) that turns into the end between
 * the px `from` and `to` of the short one.
 */
const STROKES = [
  { name: "stroke-wet", head: null },
  { name: "stroke-dry", head: { at: 60, from: 40, to: 80 } },
];

const folder = fileURLToPath(new URL("../src/assets/ink/", import.meta.url));

for (const { name, head } of STROKES) {
  const { w, h, alpha } = decodeAlpha(`${folder}${name}.png`);
  /** The average ink of the `STEP` px from `start` on, parts of pixels counted as parts. */
  const inkAt = (y, start) => {
    const end = Math.min(w, start + STEP);
    let ink = 0;
    for (let i = Math.floor(start); i < end; i++) ink += (Math.min(i + 1, end) - Math.max(i, start)) * alpha[y * w + i];
    return ink / STEP;
  };
  const short = new Float64Array(WIDTH * h);
  for (let y = 0; y < h; y++) {
    for (let x = 0; x < WIDTH; x++) {
      const end = inkAt(y, w - (WIDTH - x) * STEP);
      if (!head) {
        short[y * WIDTH + x] = end;
        continue;
      }
      const f = Math.max(0, Math.min(1, (x - head.from) / (head.to - head.from)));
      const share = f * f * (3 - 2 * f);
      short[y * WIDTH + x] = inkAt(y, head.at + x * STEP) * (1 - share) + end * share;
    }
  }
  const png = encodeMask(WIDTH, h, short);
  writeFileSync(`${folder}${name}-short.png`, png);
  console.log(`${name}-short.png: ${WIDTH}×${h}, ${(png.length / 1024).toFixed(1)} kB`);
}
