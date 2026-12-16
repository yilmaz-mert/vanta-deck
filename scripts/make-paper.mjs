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

/** How strongly the relief shows: hollows a few of 255 steps, never enough to disturb text. */
const HOLLOW = 0.12;
const RIDGE = 0.45;

const lit = paperPixels(makePaper());
let mean = 0;
for (let i = 0; i < lit.length; i += 4) mean += lit[i] / (TILE * TILE);

// Grey and alpha, filter byte 0 in front of every row.
const rows = Buffer.alloc((TILE * 2 + 1) * TILE);
for (let y = 0; y < TILE; y++) {
  for (let x = 0; x < TILE; x++) {
    const relief = lit[(y * TILE + x) * 4] - mean;
    const at = y * (TILE * 2 + 1) + 1 + x * 2;
    rows[at] = relief > 0 ? 255 : 0;
    rows[at + 1] = Math.round(Math.abs(relief) * (relief > 0 ? RIDGE : HOLLOW));
  }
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
