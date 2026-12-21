/**
 * Writes `src/assets/ink/washi-edge.png`, the torn bottom edge of a cover picture: `pnpm ink:edge`.
 * A 1600 × 48 mask (opaque above, clear below) that repeats left to right without a seam: an
 * uneven tear, a thinner half-see-through lip just above it (washi thins where it parts) and short
 * fibres pulled out of it. Shown 1:1 under a soft fade by `tornEdge` (`InkArt.tsx`). Still: it never
 * moves.
 */
import { writeFileSync } from "node:fs";
import { fileURLToPath } from "node:url";
import { encodeMask, hash, loopNoise, noise } from "./ink-png.mjs";

const [W, H] = [1600, 48];

/** Where the paper ends, px from the top: about 11–21, in four sizes of wave. */
const tear = (x) =>
  11 + 10 * (0.45 * loopNoise(x, 9, W, 3) + 0.3 * loopNoise(x, 27, W, 5) + 0.17 * loopNoise(x, 80, W, 11) + 0.08 * loopNoise(x, 260, W, 13));

const alpha = new Float64Array(W * H);
for (let y = 0; y < H; y++) {
  for (let x = 0; x < W; x++) {
    const edge = tear(x);
    let a = Math.max(0, Math.min(1, edge - y + 0.5));
    if (y > edge - 4 && y <= edge) a *= 0.72 + 0.28 * noise(x, y, 3, 23);
    alpha[y * W + x] = a;
  }
}

// Fibres: short, thin, mostly hanging down; a fibre crossing the side comes back on the other.
for (let f = 0; f < 900; f++) {
  const random = (seed) => hash(f, 1, seed);
  const x0 = random(3) * W;
  const y0 = tear(x0) - 1;
  const angle = Math.PI / 2 + (random(5) - 0.5) * 2.2;
  const length = 3 + random(7) ** 2 * 16;
  const weight = 0.35 + random(11) * 0.5;
  const bend = (random(13) - 0.5) * 0.8;
  const steps = Math.ceil(length * 2);
  for (let s = 0; s <= steps; s++) {
    const t = s / steps;
    const a = angle + bend * t;
    const x = (((Math.round(x0 + Math.cos(a) * length * t)) % W) + W) % W;
    const y = Math.round(y0 + Math.sin(a) * length * t);
    if (y < 0 || y >= H) continue;
    alpha[y * W + x] = Math.min(1, alpha[y * W + x] + weight * (1 - t * 0.7) * 0.6);
  }
}

const png = encodeMask(W, H, alpha);
writeFileSync(fileURLToPath(new URL("../src/assets/ink/washi-edge.png", import.meta.url)), png);
console.log(`washi-edge.png: ${W}×${H}, ${(png.length / 1024).toFixed(1)} kB`);
