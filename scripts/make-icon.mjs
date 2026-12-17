/**
 * Draws the transparent Classic Vanta Blue app icon using the optical 14-cubic
 * mark geometry (`viewBox="0 0 100 100"`) and writes every file in
 * `src-tauri/icons`: `pnpm icon`. Zero dark outline halo so it reads cleanly
 * on both dark and light Windows 11 taskbars.
 */
import { spawnSync } from "node:child_process";
import { copyFileSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { createRequire } from "node:module";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import { inflateSync } from "node:zlib";

const VANTA_RING_PATH =
  "M45.558 7.733C28.328 9.544 13.922 21.632 9.146 38.285C4.371 54.939 10.182 72.824 23.834 83.49C37.486 94.157 56.246 95.468 71.25 86.806C86.254 78.144 94.498 61.241 92.086 44.085C91.794 42.007 89.873 40.559 87.795 40.851C85.716 41.143 84.268 43.065 84.56 45.143C85.841 54.258 82.971 63.881 77.153 70.71C71.335 77.54 62.569 81.576 54.097 81.837C45.626 82.099 37.45 78.586 31.961 73.089C26.472 67.591 23.671 60.108 23.679 53.076C23.687 46.045 26.505 39.464 30.909 34.724C35.314 29.983 41.306 27.083 47.523 26.43C52.686 25.887 56.431 21.262 55.889 16.099C55.346 10.936 50.721 7.19 45.558 7.733Z";
const VANTA_DOT = { cx: 72.627, cy: 27.373, r: 10.6 };
const CLASSIC_VANTA_BLUE = { ringFrom: "#3b82f6", ringTo: "#1d4ed8", dot: "#60a5fa" };

/** Windows picks the first layer for the window and the tray (32 px), the rest by size. */
const LAYERS = [32, 16, 20, 24, 40, 48, 64, 256];

const ICONS = fileURLToPath(new URL("../src-tauri/icons/", import.meta.url));
const CLI = createRequire(import.meta.url).resolve("@tauri-apps/cli/tauri.js");

/** Transparent Classic Vanta Blue SVG at `size` px (`viewBox="4 4 92 92"` for full taskbar presence). */
function drawing(size) {
  return `<svg xmlns="http://www.w3.org/2000/svg" width="${size}" height="${size}" viewBox="4 4 92 92">
  <defs>
    <linearGradient id="vanta-ring" gradientUnits="userSpaceOnUse" x1="20" y1="8" x2="86" y2="82">
      <stop offset="0%" stop-color="${CLASSIC_VANTA_BLUE.ringFrom}"/>
      <stop offset="100%" stop-color="${CLASSIC_VANTA_BLUE.ringTo}"/>
    </linearGradient>
  </defs>
  <path d="${VANTA_RING_PATH}" fill="url(#vanta-ring)"/>
  <circle cx="${VANTA_DOT.cx}" cy="${VANTA_DOT.cy}" r="${VANTA_DOT.r}" fill="${CLASSIC_VANTA_BLUE.dot}"/>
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
