/**
 * The little PNG and image maths the brush-mask generators share (`make-ink-wet.mjs`,
 * `make-washi-edge.mjs`): no dependencies. Masks are white with the ink in alpha,
 * as `InkArt` expects, so only an alpha plane goes in and out.
 */
import { readFileSync } from "node:fs";
import { crc32, deflateSync, inflateSync } from "node:zlib";

function chunk(type, data) {
  const out = Buffer.alloc(12 + data.length);
  out.writeUInt32BE(data.length, 0);
  out.write(type, 4, "latin1");
  data.copy(out, 8);
  out.writeUInt32BE(crc32(out.subarray(4, 8 + data.length)), 8 + data.length);
  return out;
}

/** An RGBA PNG of white ink whose alpha is `alpha` (0–1 per pixel). */
export function encodeMask(w, h, alpha) {
  const stride = w * 4 + 1;
  const rows = Buffer.alloc(stride * h);
  for (let y = 0; y < h; y++) {
    for (let x = 0; x < w; x++) {
      const at = y * stride + 1 + x * 4;
      rows[at] = rows[at + 1] = rows[at + 2] = 255;
      rows[at + 3] = Math.round(Math.max(0, Math.min(1, alpha[y * w + x])) * 255);
    }
  }
  const header = Buffer.alloc(13);
  header.writeUInt32BE(w, 0);
  header.writeUInt32BE(h, 4);
  header[8] = 8;
  header[9] = 6;
  return Buffer.concat([
    Buffer.from([137, 80, 78, 71, 13, 10, 26, 10]),
    chunk("IHDR", header),
    chunk("IDAT", deflateSync(rows, { level: 9 })),
    chunk("IEND", Buffer.alloc(0)),
  ]);
}

/** The alpha plane (0–1) of an 8-bit RGBA PNG that is not interlaced, as the masks are. */
export function decodeAlpha(file) {
  const buf = readFileSync(file);
  let at = 8;
  let w = 0;
  let h = 0;
  const data = [];
  while (at < buf.length) {
    const length = buf.readUInt32BE(at);
    const type = buf.toString("latin1", at + 4, at + 8);
    const body = buf.subarray(at + 8, at + 8 + length);
    if (type === "IHDR") {
      [w, h] = [body.readUInt32BE(0), body.readUInt32BE(4)];
      if (body[8] !== 8 || body[9] !== 6 || body[12] !== 0) throw new Error(`${file}: not an 8-bit RGBA PNG`);
    } else if (type === "IDAT") data.push(body);
    at += 12 + length;
  }
  const raw = inflateSync(Buffer.concat(data));
  const stride = w * 4;
  const line = Buffer.alloc(stride);
  const above = Buffer.alloc(stride);
  const alpha = new Float64Array(w * h);
  for (let y = 0; y < h; y++) {
    const filter = raw[y * (stride + 1)];
    for (let x = 0; x < stride; x++) {
      const left = x >= 4 ? line[x - 4] : 0;
      const up = above[x];
      const corner = x >= 4 ? above[x - 4] : 0;
      let v = raw[y * (stride + 1) + 1 + x];
      if (filter === 1) v += left;
      else if (filter === 2) v += up;
      else if (filter === 3) v += (left + up) >> 1;
      else if (filter === 4) {
        const [pa, pb, pc] = [Math.abs(up - corner), Math.abs(left - corner), Math.abs(left + up - 2 * corner)];
        v += pa <= pb && pa <= pc ? left : pb <= pc ? up : corner;
      }
      line[x] = v & 255;
    }
    for (let x = 0; x < w; x++) alpha[y * w + x] = line[x * 4 + 3] / 255;
    line.copy(above);
  }
  return { w, h, alpha };
}

/** A repeatable hash in [0, 1). */
export function hash(x, y, seed) {
  let h = Math.imul(x, 374761393) + Math.imul(y, 668265263) + Math.imul(seed, 1442695041);
  h = Math.imul(h ^ (h >>> 13), 1274126177);
  return ((h ^ (h >>> 16)) >>> 0) / 4294967296;
}

const ease = (f) => f * f * (3 - 2 * f);

/** Value noise with cells `cell` px wide. */
export function noise(x, y, cell, seed) {
  const [sx, sy] = [x / cell, y / cell];
  const [x0, y0] = [Math.floor(sx), Math.floor(sy)];
  const [u, v] = [ease(sx - x0), ease(sy - y0)];
  const top = hash(x0, y0, seed) + (hash(x0 + 1, y0, seed) - hash(x0, y0, seed)) * u;
  const bottom = hash(x0, y0 + 1, seed) + (hash(x0 + 1, y0 + 1, seed) - hash(x0, y0 + 1, seed)) * u;
  return top + (bottom - top) * v;
}

/** One-dimensional value noise that repeats every `period` px, with `cells` cells in it. */
export function loopNoise(x, cells, period, seed) {
  const s = (x / period) * cells;
  const i = Math.floor(s);
  const at = (k) => hash(((k % cells) + cells) % cells, 0, seed);
  return at(i) + (at(i + 1) - at(i)) * ease(s - i);
}

const FAR = 1e12;

/** Exact distance along one line (Felzenszwalb and Huttenlocher), squared. */
function line1d(g, n) {
  const d = new Float64Array(n);
  const v = new Int32Array(n);
  const z = new Float64Array(n + 1);
  let k = 0;
  z[0] = -FAR;
  z[1] = FAR;
  for (let q = 1; q < n; q++) {
    let s;
    do {
      const p = v[k];
      s = (g[q] + q * q - (g[p] + p * p)) / (2 * q - 2 * p);
      if (s <= z[k]) k--;
      else break;
    } while (k >= 0);
    k++;
    v[k] = q;
    z[k] = s;
    z[k + 1] = FAR;
  }
  k = 0;
  for (let q = 0; q < n; q++) {
    while (z[k + 1] < q) k++;
    d[q] = (q - v[k]) ** 2 + g[v[k]];
  }
  return d;
}

/** Distance in px from every pixel to the nearest one whose alpha is at least half. */
export function distanceToInk(alpha, w, h) {
  const f = Float64Array.from(alpha, (a) => (a >= 0.5 ? 0 : FAR));
  const column = new Float64Array(h);
  for (let x = 0; x < w; x++) {
    for (let y = 0; y < h; y++) column[y] = f[y * w + x];
    const d = line1d(column, h);
    for (let y = 0; y < h; y++) f[y * w + x] = d[y];
  }
  const row = new Float64Array(w);
  for (let y = 0; y < h; y++) {
    for (let x = 0; x < w; x++) row[x] = f[y * w + x];
    const d = line1d(row, w);
    for (let x = 0; x < w; x++) f[y * w + x] = Math.sqrt(d[x]);
  }
  return f;
}

/** A box blur of radius `r`, edges held. */
function box(a, w, h, r) {
  const across = new Float64Array(w * h);
  const out = new Float64Array(w * h);
  const n = 2 * r + 1;
  const clamp = (v, most) => Math.min(most, Math.max(0, v));
  for (let y = 0; y < h; y++) {
    let sum = 0;
    for (let k = -r; k <= r; k++) sum += a[y * w + clamp(k, w - 1)];
    for (let x = 0; x < w; x++) {
      across[y * w + x] = sum / n;
      sum += a[y * w + clamp(x + r + 1, w - 1)] - a[y * w + clamp(x - r, w - 1)];
    }
  }
  for (let x = 0; x < w; x++) {
    let sum = 0;
    for (let k = -r; k <= r; k++) sum += across[clamp(k, h - 1) * w + x];
    for (let y = 0; y < h; y++) {
      out[y * w + x] = sum / n;
      sum += across[clamp(y + r + 1, h - 1) * w + x] - across[clamp(y - r, h - 1) * w + x];
    }
  }
  return out;
}

/** Close to a Gaussian blur of `sigma` px: three box blurs. */
export function blur(a, w, h, sigma) {
  const r = Math.max(1, Math.round(Math.sqrt((12 * sigma * sigma) / 3 + 1) / 2 - 0.5));
  return box(box(box(a, w, h, r), w, h, r), w, h, r);
}

/** Half the size, each pixel the average of four. */
export function halve(a, w, h) {
  const [W, H] = [Math.floor(w / 2), Math.floor(h / 2)];
  const out = new Float64Array(W * H);
  for (let y = 0; y < H; y++) {
    for (let x = 0; x < W; x++) {
      const i = 2 * y * w + 2 * x;
      out[y * W + x] = (a[i] + a[i + 1] + a[i + w] + a[i + w + 1]) / 4;
    }
  }
  return { w: W, h: H, alpha: out };
}
