/**
 * Writes the masks of the mark inside the app, `src/assets/logo/{ring,dot}-<size>.png`: `pnpm logo:masks`.
 * Run it after the app icon or `src/lib/brush.ts` changes.
 *
 * The brush is the icon's own (`src-tauri/icons/source-1024.png`: cream ring, red drop, dark ink edge;
 * the edge is left out, the theme colours the mark). Each size gets its own picture: polar coordinates
 * bend the icon's ring to the shape `markShape` asks for, and what the shape gains in weight the dry
 * streaks lose. The files are four times the drawn size and a little soft at the rim, so the browser's
 * scaling leaves no steps on a 100 % screen.
 */
import { mkdirSync, writeFileSync } from "node:fs";
import { fileURLToPath } from "node:url";
import { markShape } from "../src/lib/brush.ts";
import { blur, decodeRgba, encodeMask, halve } from "./ink-png.mjs";

/** Drawn sizes; `LogoMark` and `VantaLoader` import exactly these. */
const RINGS = [14, 16, 20, 24, 28, 36];
const DOTS = [20, 24, 28];
/** File pixels per drawn pixel, and how much finer the drawing is before it is averaged down. */
const SCALE = 4;
const FINER = 4;

const path = (url) => fileURLToPath(new URL(url, import.meta.url));
const folder = path("../src/assets/logo/");
const icon = decodeRgba(path("../src-tauri/icons/source-1024.png"));

/** Measured on the icon: centre and outer radius of the ring, where its brush lifts off, and the drop. */
const RING = { x: 510.25, y: 513.2, outer: 466, to: -44 };
const DROP = { x: 678.6, y: 123.5, r: 72 };

const clamp = (v) => Math.min(1, Math.max(0, v));
const smooth = (v) => clamp(v) ** 2 * (3 - 2 * clamp(v));
const mix = (a, b, k) => a + (b - a) * k;

/** The icon's paint without its dark edge: red tells both the cream (~237) and the drop (~210) from the ink (~46). */
const paint = { ring: new Float64Array(icon.w * icon.h), dot: new Float64Array(icon.w * icon.h) };
for (let y = 0; y < icon.h; y++) {
  for (let x = 0; x < icon.w; x++) {
    const i = y * icon.w + x;
    const [red, alpha] = [icon.rgba[i * 4], icon.rgba[i * 4 + 3] / 255];
    const drop = Math.hypot(x - DROP.x, y - DROP.y) < DROP.r * 1.5;
    paint[drop ? "dot" : "ring"][i] = alpha * clamp((red - 60) / ((drop ? 200 : 225) - 60));
  }
}

/** Bilinear; nothing outside the picture. */
function sample(plane, x, y) {
  const [x0, y0] = [Math.floor(x), Math.floor(y)];
  const at = (px, py) => (px < 0 || py < 0 || px >= icon.w || py >= icon.h ? 0 : plane[py * icon.w + px]);
  const [u, v] = [x - x0, y - y0];
  return mix(mix(at(x0, y0), at(x0 + 1, y0), u), mix(at(x0, y0 + 1), at(x0 + 1, y0 + 1), u), v);
}

/** The shape without a brush, 0 or 1 at a point given from the centre, as a share of the size. */
function plain(s, dx, dy, r, angle) {
  const cap = (at, width) => {
    const middle = s.outer - width / 2;
    const a = (at * Math.PI) / 180;
    return Math.hypot(dx - middle * Math.cos(a), dy - middle * Math.sin(a)) <= width / 2;
  };
  if (cap(s.from, s.head) || cap(s.to, s.tip)) return 1;
  if (angle > s.from || angle < s.to) return 0;
  const way = (s.from - angle) / (s.from - s.to);
  const width = s.tip + (s.head - s.tip) * (0.5 + 0.5 * Math.cos(Math.PI * clamp((way - 0.45) / 0.55)));
  return r <= s.outer && r >= s.outer - width ? 1 : 0;
}

/** The icon's brush at that point, bent to the shape. */
function brushed(s, r, angle) {
  // The left half keeps its place; the right half is stretched to where the tail lifts off.
  const turn = angle >= 60 ? angle : 60 - ((60 - angle) * (60 - RING.to)) / (60 - s.to);
  if (turn < RING.to - 8) return 0;
  const heavier = 1 + 0.32 * s.weight + 0.45 * s.weight * smooth((60 - angle) / 90);
  const from = RING.outer + ((r - s.outer) * icon.w) / (r <= s.outer ? heavier : 1);
  const a = (turn * Math.PI) / 180;
  return sample(paint.ring, RING.x + from * Math.cos(a), RING.y + from * Math.sin(a));
}

function draw(size, value) {
  const side = size * SCALE * FINER;
  const alpha = new Float64Array(side * side);
  for (let y = 0; y < side; y++) {
    for (let x = 0; x < side; x++) {
      const [dx, dy] = [(x + 0.5) / side - 0.5, (y + 0.5) / side - 0.5];
      let angle = (Math.atan2(dy, dx) * 180) / Math.PI;
      if (angle < -75) angle += 360;
      alpha[y * side + x] = value(dx, dy, Math.hypot(dx, dy), angle);
    }
  }
  const rim = mix(0.12, 0.42, markShape(size).weight) * SCALE * FINER;
  const soft = blur(alpha, side, side, rim);
  const half = halve(soft, side, side);
  return halve(half.alpha, half.w, half.h);
}

function write(name, { w, h, alpha }) {
  const png = encodeMask(w, h, alpha);
  writeFileSync(`${folder}${name}.png`, png);
  console.log(`${name}.png: ${w}×${h}, ${(png.length / 1024).toFixed(1)} kB`);
}

mkdirSync(folder, { recursive: true });
for (const size of RINGS) {
  const s = markShape(size);
  write(`ring-${size}`, draw(size, (dx, dy, r, angle) => Math.max(brushed(s, r, angle), s.weight * plain(s, dx, dy, r, angle))));
}
for (const size of DOTS) {
  const s = markShape(size);
  const a = (s.dotAngle * Math.PI) / 180;
  const [cx, cy] = [s.dotOrbit * Math.cos(a), s.dotOrbit * Math.sin(a)];
  const grow = DROP.r / s.dotRadius;
  write(`dot-${size}`, draw(size, (dx, dy) => {
    const [px, py] = [dx - cx, dy - cy];
    return Math.max(sample(paint.dot, DROP.x + px * grow, DROP.y + py * grow), Math.hypot(px, py) <= s.dotRadius ? s.weight : 0);
  }));
}
