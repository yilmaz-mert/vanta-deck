/**
 * Writes `src/assets/paper.png`, the "paper texture" of the light theme
 * (`.paper-ground` in `src/index.css`): `pnpm paper`. A seamless 512 px tile
 * shown at 256 px, so it is always scaled down: the interface scale and a
 * scaled screen would blur one drawn 1:1. The relief is in the alpha of black
 * (hollows) and white (ridges), so one picture lies over every palette's canvas
 * without a blend mode.
 *
 * Its grain is finer than that of the opening animation's sheet
 * (`features/splash/ink.ts`): text lies on this one, and dimples as wide as the
 * strokes of a letter compete with it.
 */
import { mkdirSync, writeFileSync } from "node:fs";
import { fileURLToPath } from "node:url";
import { crc32, deflateSync } from "node:zlib";

/** Twice the side it is shown at; a power of two. */
const TILE = 512;

/**
 * How strongly the relief shows: what a typical hollow takes off the canvas,
 * as a share of its light. FINE is the tooth and the fibres (1–2 px on
 * screen), SOFT the gentle dimples under them (about 4 px).
 */
const FINE = 0.017;
const SOFT = 0.007;
/** A ridge lights up by this much more: the canvas is nearly white already. */
const RIDGE = 4;
const MOST = { hollow: 0.07, ridge: 0.4 };

const wrap = (v) => v & (TILE - 1);

function hash(x, y, seed) {
  let h = Math.imul(x, 374761393) + Math.imul(y, 668265263) + Math.imul(seed, 1442695041);
  h = Math.imul(h ^ (h >>> 13), 1274126177);
  return ((h ^ (h >>> 16)) >>> 0) / 4294967296;
}

const mix = (a, b, t) => a + (b - a) * t;

/** Value noise with `period` cells over the tile. */
function noise(x, y, period, seed) {
  const [sx, sy] = [(x / TILE) * period, (y / TILE) * period];
  const [x0, y0] = [Math.floor(sx), Math.floor(sy)];
  const ease = (f) => f * f * (3 - 2 * f);
  const [u, v] = [ease(sx - x0), ease(sy - y0)];
  const at = (dx, dy) => hash((x0 + dx) & (period - 1), (y0 + dy) & (period - 1), seed);
  return mix(mix(at(0, 0), at(1, 0), u), mix(at(0, 1), at(1, 1), u), v);
}

const pixels = (value) => Float32Array.from({ length: TILE * TILE }, (_, i) => value(i % TILE, Math.floor(i / TILE), i));

const fibres = new Float32Array(TILE * TILE);
for (let f = 0; f < 1500; f++) {
  const random = (seed) => hash(f, 0, seed);
  const [x, y, angle] = [random(211) * TILE, random(223) * TILE, random(227) * Math.PI * 2];
  const length = 10 + random(229) * 30;
  const bend = (random(233) - 0.5) * 0.6;
  const weight = 0.08 + random(239) * 0.1;
  const steps = Math.ceil(length * 1.4);
  for (let s = 0; s <= steps; s++) {
    const t = s / steps;
    const a = angle + bend * t;
    const i = wrap(y + Math.sin(a) * length * t) * TILE + wrap(x + Math.cos(a) * length * t);
    fibres[i] = Math.min(0.4, fibres[i] + weight * Math.sin(t * Math.PI));
  }
}
const tooth = pixels((x, y, i) => noise(x, y, 128, 53) * 0.3 + noise(x, y, 256, 97) * 0.36 + hash(x, y, 131) * 0.1 + fibres[i] * 0.4);
const dimples = pixels((x, y) => noise(x, y, 64, 11) * 0.6 + noise(x, y, 128, 29) * 0.4);

/** A height map lit from the top left, as the opening animation's paper is; around 0, with a typical deviation of 1. */
function relief(height, reach) {
  const lit = pixels((x, y) => {
    const at = (dx, dy) => height[wrap(y + dy) * TILE + wrap(x + dx)];
    return (at(-reach, 0) - at(reach, 0)) * 0.55 + (at(0, -reach) - at(0, reach)) * 0.68;
  });
  const mean = lit.reduce((sum, v) => sum + v, 0) / lit.length;
  const deviation = Math.sqrt(lit.reduce((sum, v) => sum + (v - mean) ** 2, 0) / lit.length);
  return lit.map((v) => (v - mean) / deviation);
}

const fine = relief(tooth, 1);
const soft = relief(dimples, 2);

// Grey and alpha, filter byte 0 in front of every row.
const rows = Buffer.alloc((TILE * 2 + 1) * TILE);
for (let i = 0; i < TILE * TILE; i++) {
  const light = fine[i] * FINE + soft[i] * SOFT;
  const at = Math.floor(i / TILE) * (TILE * 2 + 1) + 1 + (i % TILE) * 2;
  rows[at] = light > 0 ? 255 : 0;
  rows[at + 1] = Math.round(255 * (light > 0 ? Math.min(MOST.ridge, light * RIDGE) : Math.min(MOST.hollow, -light)));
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
