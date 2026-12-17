/**
 * Writes `src/assets/paper.png`, the "paper texture" of the light theme
 * (`.paper-ground` in `src/index.css`): `pnpm paper`. The same
 * cold-press sheet as the opening animation's (`features/splash/ink.ts`), as a
 * seamless 256 px tile. The relief is in the alpha of black (hollows) and white
 * (ridges), so one picture lies over every palette's canvas without a blend mode.
 */
import { mkdirSync, writeFileSync } from "node:fs";
import { fileURLToPath } from "node:url";
import { crc32, deflateSync } from "node:zlib";
import { makePaper, paperPixels, TILE } from "../src/features/splash/ink.ts";

/**
 * How strongly the relief shows: what a typical hollow takes off the canvas,
 * as a share of its light. FINE is the tooth and the fibres, COARSE the soft
 * dimples of cold-press paper, which are what the eye picks up at arm's length.
 */
const FINE = 0.02;
const COARSE = 0.014;
/** A ridge lights up by this much more: the canvas is nearly white already. */
const RIDGE = 5;
const MOST = { hollow: 0.14, ridge: 0.6 };

const wrap = (v) => v & (TILE - 1);

/** A box blur over the tile's edges, twice both ways. */
function blurred(source, r) {
  let from = source;
  for (const [dx, dy] of [[1, 0], [0, 1], [1, 0], [0, 1]]) {
    const to = new Float32Array(from.length);
    for (let y = 0; y < TILE; y++) {
      for (let x = 0; x < TILE; x++) {
        for (let d = -r; d <= r; d++) to[y * TILE + x] += from[wrap(y + d * dy) * TILE + wrap(x + d * dx)] / (2 * r + 1);
      }
    }
    from = to;
  }
  return from;
}

/** Around 0, with a typical deviation of 1. */
function normal(values) {
  const mean = values.reduce((sum, v) => sum + v, 0) / values.length;
  const deviation = Math.sqrt(values.reduce((sum, v) => sum + (v - mean) ** 2, 0) / values.length);
  return values.map((v) => (v - mean) / deviation);
}

const paper = makePaper();
const lit = paperPixels(paper);
const fine = normal(Float32Array.from({ length: TILE * TILE }, (_, i) => lit[i * 4]));
const height = blurred(paper.tooth, 2);
const coarse = normal(
  Float32Array.from({ length: TILE * TILE }, (_, i) => {
    const at = (dx, dy) => height[wrap((i >> 8) + dy) * TILE + wrap((i & 255) + dx)];
    // Lit from the top left, as the opening animation's paper is.
    return (at(-2, 0) - at(2, 0)) * 0.55 + (at(0, -2) - at(0, 2)) * 0.68;
  }),
);

// Grey and alpha, filter byte 0 in front of every row.
const rows = Buffer.alloc((TILE * 2 + 1) * TILE);
for (let i = 0; i < TILE * TILE; i++) {
  const relief = fine[i] * FINE + coarse[i] * COARSE;
  const at = (i >> 8) * (TILE * 2 + 1) + 1 + (i & 255) * 2;
  rows[at] = relief > 0 ? 255 : 0;
  rows[at + 1] = Math.round(255 * (relief > 0 ? Math.min(MOST.ridge, relief * RIDGE) : Math.min(MOST.hollow, -relief)));
}

function chunk(type, data) {
  const out = Buffer.alloc(12 + data.length);
  out.writeUInt32BE(data.length, 0);
  out.write(type, 4, "latin1");
  data.copy(out, 8);
  out.writeUInt32BE(crc32(out.subarray(4, 8 + data.length)), 8 + data.length);
  return out;
}

const header = Buffer.alloc(13);
header.writeUInt32BE(TILE, 0);
header.writeUInt32BE(TILE, 4);
header[8] = 8;
header[9] = 4;
const png = Buffer.concat([
  Buffer.from([137, 80, 78, 71, 13, 10, 26, 10]),
  chunk("IHDR", header),
  chunk("IDAT", deflateSync(rows, { level: 9 })),
  chunk("IEND", Buffer.alloc(0)),
]);
const folder = fileURLToPath(new URL("../src/assets/", import.meta.url));
mkdirSync(folder, { recursive: true });
writeFileSync(`${folder}paper.png`, png);
console.log(`paper.png: ${(png.length / 1024).toFixed(1)} kB`);
