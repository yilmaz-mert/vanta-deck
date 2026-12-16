/**
 * Draws the app icon from the mark's own geometry (`src/lib/brush.ts`) and
 * writes every file in `src-tauri/icons`: `pnpm icon`. `tauri icon` turns the
 * SVGs into pictures; the small layers of `icon.ico` are each drawn for their
 * size (bolder stroke, tighter tile), not scaled down from the big one.
 */
import { spawnSync } from "node:child_process";
import { copyFileSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { createRequire } from "node:module";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import { inflateSync } from "node:zlib";
import { brushGeometry } from "../src/lib/brush.ts";

/** The ink dot. Ruby would be "#f43f5e". */
const DOT = "#f59e0b";
const PAPER = { from: "#1b1d24", to: "#0b0c10", edge: "#ffffff" };
const BRUSH = "#f4f2ee";

/** Windows picks the first layer for the window and the tray (32 px), the rest by size. */
const LAYERS = [32, 16, 20, 24, 40, 48, 64, 256];

const ICONS = fileURLToPath(new URL("../src-tauri/icons/", import.meta.url));
const CLI = createRequire(import.meta.url).resolve("@tauri-apps/cli/tauri.js");

/** The icon as it should look at `size` px, on a square of that side. */
function drawing(size) {
  const small = size <= 48;
  const margin = small ? 0 : size * 0.04;
  const tile = size - margin * 2;
  const radius = tile * (size <= 24 ? 0.2 : 0.225);
  const share = size <= 24 ? 0.84 : size <= 48 ? 0.78 : 0.68;
  const mark = tile * share;
  // The outline for the size it is seen at; anything above 96 px has its proportions.
  const g = brushGeometry(Math.min(96, mark));
  const scale = mark / g.size;
  const at = (size - mark) / 2;
  const line = Math.max(size / 256, 0.5);
  return `<svg xmlns="http://www.w3.org/2000/svg" width="${size}" height="${size}" viewBox="0 0 ${size} ${size}">
  <defs><linearGradient id="t" x1="0.2" y1="0" x2="0.8" y2="1"><stop offset="0" stop-color="${PAPER.from}"/><stop offset="1" stop-color="${PAPER.to}"/></linearGradient></defs>
  <rect x="${margin}" y="${margin}" width="${tile}" height="${tile}" rx="${radius}" fill="url(#t)"/>
  <rect x="${margin + line / 2}" y="${margin + line / 2}" width="${tile - line}" height="${tile - line}" rx="${radius - line / 2}" fill="none" stroke="${PAPER.edge}" stroke-opacity="0.14" stroke-width="${line}"/>
  <g transform="translate(${at} ${at}) scale(${scale})"><path d="${g.body}" fill="${BRUSH}"/><circle cx="${g.dotPoint[0]}" cy="${g.dotPoint[1]}" r="${g.dot}" fill="${DOT}"/></g>
</svg>`;
}

function tauriIcon(...args) {
  const run = spawnSync(process.execPath, [CLI, "icon", ...args], { encoding: "utf8" });
  if (run.status !== 0) throw new Error(`tauri icon ${args.join(" ")}: ${run.stderr || run.stdout}`);
}

/** RGBA rows of an 8-bit, non-interlaced RGBA PNG (what `tauri icon` writes). */
function pixels(png) {
  const size = png.readUInt32BE(16);
  if (png[24] !== 8 || png[25] !== 6 || png[28] !== 0) throw new Error("expected an 8-bit RGBA PNG");
  const parts = [];
  for (let at = 8; at < png.length; ) {
    const length = png.readUInt32BE(at);
    if (png.toString("latin1", at + 4, at + 8) === "IDAT") parts.push(png.subarray(at + 8, at + 8 + length));
    at += length + 12;
  }
  const data = inflateSync(Buffer.concat(parts));
  const stride = size * 4;
  const rows = [];
  let above = Buffer.alloc(stride);
  for (let y = 0; y < size; y++) {
    const filter = data[y * (stride + 1)];
    const row = Buffer.from(data.subarray(y * (stride + 1) + 1, (y + 1) * (stride + 1)));
    for (let x = 0; x < stride; x++) {
      const a = x >= 4 ? row[x - 4] : 0;
      const b = above[x];
      const c = x >= 4 ? above[x - 4] : 0;
      const p = a + b - c;
      const [pa, pb, pc] = [Math.abs(p - a), Math.abs(p - b), Math.abs(p - c)];
      const guess = [0, a, b, (a + b) >> 1, pa <= pb && pa <= pc ? a : pb <= pc ? b : c][filter];
      row[x] = (row[x] + guess) & 255;
    }
    rows.push(row);
    above = row;
  }
  return rows;
}

/** A 32-bit bitmap layer: only the 256 px layer of an ICO may be a PNG everywhere. */
function bitmap(png) {
  const rows = pixels(png);
  const size = rows.length;
  const header = Buffer.alloc(40);
  header.writeUInt32LE(40, 0);
  header.writeInt32LE(size, 4);
  header.writeInt32LE(size * 2, 8);
  header.writeUInt16LE(1, 12);
  header.writeUInt16LE(32, 14);
  const body = rows.toReversed().map((row) => {
    const bgra = Buffer.from(row);
    for (let x = 0; x < bgra.length; x += 4) [bgra[x], bgra[x + 2]] = [bgra[x + 2], bgra[x]];
    return bgra;
  });
  // The mask is ignored where there is alpha, but it has to be there.
  const mask = Buffer.alloc(Math.ceil(size / 32) * 4 * size);
  return Buffer.concat([header, ...body, mask]);
}

function ico(layers) {
  const head = Buffer.alloc(6 + layers.length * 16);
  head.writeUInt16LE(1, 2);
  head.writeUInt16LE(layers.length, 4);
  let offset = head.length;
  layers.forEach(({ size, data }, i) => {
    const at = 6 + i * 16;
    head[at] = size % 256;
    head[at + 1] = size % 256;
    head.writeUInt16LE(1, at + 4);
    head.writeUInt16LE(32, at + 6);
    head.writeUInt32LE(data.length, at + 8);
    head.writeUInt32LE(offset, at + 12);
    offset += data.length;
  });
  return Buffer.concat([head, ...layers.map((l) => l.data)]);
}

const work = mkdtempSync(join(tmpdir(), "vanta-icon-"));
try {
  const svg = (size) => {
    const file = join(work, `${size}.svg`);
    writeFileSync(file, drawing(size));
    return file;
  };
  const all = join(work, "all");
  mkdirSync(all);
  tauriIcon(svg(1024), "-o", all);
  // Desktop only: the files that are already there, nothing for phones.
  const names = ["icon.png", "icon.icns", "32x32.png", "64x64.png", "128x128.png", "128x128@2x.png", "StoreLogo.png"];
  for (const side of [30, 44, 71, 89, 107, 142, 150, 284, 310]) names.push(`Square${side}x${side}Logo.png`);
  for (const name of names) copyFileSync(join(all, name), join(ICONS, name));

  const layers = LAYERS.map((size) => {
    const out = join(work, `png${size}`);
    mkdirSync(out);
    tauriIcon(svg(size), "-p", String(size), "-o", out);
    const png = readFileSync(join(out, `${size}x${size}.png`));
    if (size === 32 || size === 64) writeFileSync(join(ICONS, `${size}x${size}.png`), png);
    return { size, data: size === 256 ? png : bitmap(png) };
  });
  writeFileSync(join(ICONS, "icon.ico"), ico(layers));
  console.log(`icons written: ${names.length} pictures, icon.ico with ${LAYERS.join(", ")} px`);
} finally {
  rmSync(work, { recursive: true, force: true });
}
