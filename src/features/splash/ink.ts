/**
 * The ink of the opening animation, as pixels: cold-press paper, the brush
 * stroke of 76 bristles, and the drop that lands, sends one wave outwards and
 * soaks in. Pure: no DOM and no imports, it only fills RGBA buffers
 * (`splash-scene.ts` puts them on a canvas). The arc is the splash's own: the
 * mark inside the app follows the icon (`lib/brush.ts`).
 */

export type Rgb = readonly [number, number, number];

export const clamp = (v: number, lo: number, hi: number) => (v < lo ? lo : v > hi ? hi : v);
export const lerp = (a: number, b: number, t: number) => a + (b - a) * t;
export const smoothstep = (from: number, to: number, x: number) => {
  const t = clamp((x - from) / (to - from), 0, 1);
  return t * t * (3 - 2 * t);
};
export const mix = (a: Rgb, b: Rgb, t: number): Rgb => [lerp(a[0], b[0], t), lerp(a[1], b[1], t), lerp(a[2], b[2], t)];

/** How the approved prototype was tuned (its sliders, 0–1). */
const DRYNESS = 0.6;
const GRAIN = 0.58;
export const SHEEN = 0.68;
const WAVE = 0.92 + 0.72 * 0.74;

// ── Colours ───────────────────────────────────────────────────────────────

export interface InkPalette {
  dark: boolean;
  /** The stroke, from full to thin ink. */
  dense: Rgb;
  mid: Rgb;
  wash: Rgb;
  bleed: Rgb;
  /** The light on ink that is still wet. */
  flash: Rgb;
  /** The drop while it is a dome. */
  core: Rgb;
  deep: Rgb;
  trough: Rgb;
  sheen: Rgb;
  rim: Rgb;
  scatter: Rgb;
  shadow: Rgb;
  /** The drop once it has soaked in. */
  stain: Rgb;
  stainRim: Rgb;
  stainBleed: Rgb;
  stainLift: Rgb;
}

function toHsl([r8, g8, b8]: Rgb): [number, number, number] {
  const [r, g, b] = [r8 / 255, g8 / 255, b8 / 255];
  const max = Math.max(r, g, b);
  const min = Math.min(r, g, b);
  const l = (max + min) / 2;
  const d = max - min;
  if (d === 0) return [0, 0, l];
  const s = l > 0.5 ? d / (2 - max - min) : d / (max + min);
  const h = max === r ? (g - b) / d + (g < b ? 6 : 0) : max === g ? (b - r) / d + 2 : (r - g) / d + 4;
  return [h / 6, s, l];
}

function fromHsl(h: number, s: number, l: number): Rgb {
  const a = s * Math.min(l, 1 - l);
  const channel = (n: number) => {
    const k = (n + (((h % 1) + 1) % 1) * 12) % 12;
    return (l - a * Math.max(-1, Math.min(k - 3, 9 - k, 1))) * 255;
  };
  return [channel(0), channel(8), channel(4)];
}

/**
 * The inks for what the theme shows: `stroke` and `dot` are the logo's own
 * two tones (`--ink-stroke`, `--ink-dot`), `paper` the card they lie on. The
 * wet drop is a deeper, more concentrated form of the dot.
 */
export function inkPalette(stroke: Rgb, dot: Rgb, paper: Rgb, dark: boolean): InkPalette {
  const [h, s, l] = toHsl(dot);
  // A grey accent stays grey.
  const sat = s < 0.08 ? s : clamp(s, 0.26, 0.96);
  const tone = (shift: number, share: number, light: number) => fromHsl(h + shift, clamp(sat * share, 0, 0.94), light);
  const yellow = h > 0.08 && h < 0.2;
  const coreLight = dark ? (yellow ? 0.35 : 0.31) : yellow ? 0.28 : 0.24;
  const sky: Rgb = dark ? [216, 222, 232] : paper[0] > paper[2] ? [232, 224, 212] : [224, 230, 238];
  const deep = tone(-0.014, 0.88, coreLight * 0.52);
  return {
    dark,
    dense: stroke,
    mid: mix(stroke, paper, 0.09),
    wash: mix(stroke, paper, 0.3),
    bleed: mix(stroke, paper, 0.18),
    flash: dark ? [255, 255, 255] : sky,
    core: tone(0, 0.92, coreLight),
    deep,
    trough: tone(-0.018, 0.8, coreLight * 0.26),
    sheen: mix(sky, tone(0.012, 0.65, dark ? 0.76 : 0.7), 0.5),
    rim: mix(sky, tone(0, 0.72, dark ? 0.78 : 0.66), 0.46),
    scatter: tone(yellow ? 0.025 : 0.018, 0.92, dark ? 0.48 : 0.4),
    shadow: dark ? [0, 0, 0] : mix([18, 20, 26], deep, 0.45),
    stain: dot,
    stainRim: tone(-0.012, 1, l * 0.72),
    stainBleed: tone(0, 0.76, dark ? l * 0.74 : Math.min(0.9, l + 0.09)),
    stainLift: tone(0, 0.76, dark ? l * 0.78 : Math.min(0.92, l + 0.14)),
  };
}

// ── Paper ─────────────────────────────────────────────────────────────────

/** Side of the seamless paper tile. */
export const TILE = 256;

function hash(x: number, y: number, seed: number): number {
  let h = Math.imul(x & 255, 374761393) + Math.imul(y & 255, 668265263) + Math.imul(seed | 0, 1442695041);
  h = (h ^ (h >>> 13)) | 0;
  h = Math.imul(h, 1274126177);
  return ((h ^ (h >>> 16)) >>> 0) / 4294967296;
}

function noise(x: number, seed: number): number {
  const i = Math.floor(x);
  const f = x - i;
  return lerp(hash(i & 255, seed, 3), hash((i + 1) & 255, seed, 3), f * f * (3 - 2 * f));
}

function tileNoise(x: number, y: number, period: number, seed: number): number {
  const sx = (x / TILE) * period;
  const sy = (y / TILE) * period;
  const x0 = Math.floor(sx);
  const y0 = Math.floor(sy);
  const fx = sx - x0;
  const fy = sy - y0;
  const ux = fx * fx * (3 - 2 * fx);
  const uy = fy * fy * (3 - 2 * fy);
  const wrap = period - 1;
  const at = (dx: number, dy: number) => hash((x0 + dx) & wrap, (y0 + dy) & wrap, seed);
  return lerp(lerp(at(0, 0), at(1, 0), ux), lerp(at(0, 1), at(1, 1), ux), uy);
}

export interface Paper {
  /** Height of the paper's tooth, 0–1. */
  tooth: Float32Array;
  /** How readily ink runs along the fibres, 0–1. */
  bleed: Float32Array;
  fibers: Float32Array;
}

/** A seamless tile of cold-press paper with 520 fine fibres. */
export function makePaper(): Paper {
  const tooth = new Float32Array(TILE * TILE);
  const bleed = new Float32Array(TILE * TILE);
  const fibers = new Float32Array(TILE * TILE);
  for (let y = 0; y < TILE; y++) {
    for (let x = 0; x < TILE; x++) {
      const i = y * TILE + x;
      const n32 = tileNoise(x, y, 32, 29);
      const n64 = tileNoise(x, y, 64, 53);
      const n128 = tileNoise(x, y, 128, 97);
      const fine = hash(x, y, 131);
      tooth[i] = tileNoise(x, y, 16, 11) * 0.12 + n32 * 0.24 + n64 * 0.32 + n128 * 0.22 + fine * 0.1;
      bleed[i] = n32 * 0.22 + n64 * 0.34 + n128 * 0.28 + fine * 0.16;
    }
  }
  for (let f = 0; f < 520; f++) {
    const random = (seed: number) => hash(f & 255, f >> 8, seed);
    const x = random(211) * TILE;
    const y = random(223) * TILE;
    const angle = random(227) * Math.PI * 2;
    const length = 7 + random(229) * 20;
    const bend = (random(233) - 0.5) * 0.55;
    const weight = 0.09 + random(239) * 0.11;
    const steps = Math.ceil(length * 1.4);
    for (let s = 0; s <= steps; s++) {
      const t = s / steps;
      const a = angle + bend * t;
      const i = ((y + Math.sin(a) * length * t) & 255) * TILE + ((x + Math.cos(a) * length * t) & 255);
      fibers[i] = Math.min(0.45, fibers[i]! + weight * Math.sin(t * Math.PI));
    }
  }
  let low = Number.POSITIVE_INFINITY;
  let high = Number.NEGATIVE_INFINITY;
  for (let i = 0; i < tooth.length; i++) {
    const v = tooth[i]! + fibers[i]! * 0.42;
    tooth[i] = v;
    low = Math.min(low, v);
    high = Math.max(high, v);
  }
  for (let i = 0; i < tooth.length; i++) {
    tooth[i] = smoothstep(0.06, 0.94, (tooth[i]! - low) / (high - low || 1));
    bleed[i] = clamp(bleed[i]! * 0.72 + fibers[i]! * 1.15, 0, 1);
  }
  return { tooth, bleed, fibers };
}

/** The tile lit from the top left, grey around the middle: laid over the card at a few percent. */
export function paperPixels({ tooth, fibers }: Paper): Uint8ClampedArray<ArrayBuffer> {
  const out = new Uint8ClampedArray(TILE * TILE * 4);
  for (let y = 0; y < TILE; y++) {
    for (let x = 0; x < TILE; x++) {
      const at = (dx: number, dy: number) => tooth[((y + dy) & 255) * TILE + ((x + dx) & 255)]!;
      const lit = 0.5 - ((at(1, 0) - at(-1, 0)) * 0.55 + (at(0, 1) - at(0, -1)) * 0.68) * 1.1;
      const i = y * TILE + x;
      const v = clamp(lit * 0.76 + (1 - fibers[i]!) * 0.24, 0, 1) * 255;
      out.fill(v, i * 4, i * 4 + 3);
      out[i * 4 + 3] = 255;
    }
  }
  return out;
}

function sample(map: Float32Array, x: number, y: number): number {
  const fx = Math.floor(x);
  const fy = Math.floor(y);
  const x0 = fx & 255;
  const y0 = (fy & 255) << 8;
  const x1 = (x0 + 1) & 255;
  const y1 = (y0 + 256) & 65535;
  const u = x - fx;
  const v = y - fy;
  const a = map[y0 | x0]!;
  const b = map[y0 | x1]!;
  const c = map[y1 | x0]!;
  const d = map[y1 | x1]!;
  return a + (b - a) * u + (c - a + (a - b - c + d) * u) * v;
}

// ── The mark ──────────────────────────────────────────────────────────────

const rad = (degrees: number) => (degrees * Math.PI) / 180;
const START = rad(3);
const SWEEP = rad(285);
/** Shares of the mark's size. */
const RADIUS = 0.348;
const HEAD = 0.184;
const DOME_ANGLE = rad(315.5);

/** Where the drop lands, and its radius, for a mark of `size`. */
export function dome(size: number): { x: number; y: number; r: number } {
  const orbit = size * RADIUS * 0.985;
  return { x: size / 2 - orbit * Math.sin(DOME_ANGLE), y: size / 2 - orbit * Math.cos(DOME_ANGLE), r: size * 0.118 };
}

/** Width of the stroke along its way (0 = touchdown, 1 = lift-off), as a share of the head's. */
function pressure(u: number): number {
  const press = 0.62 + 0.44 * Math.sin(Math.PI * 0.5 * smoothstep(0, 0.075, u));
  const swell = 1 + 0.055 * Math.sin(Math.PI * smoothstep(0.02, 0.24, u));
  const lift = smoothstep(0.72, 1, u);
  return (0.11 + 0.89 * (1 - u) ** 1.06) * press * swell * lerp(1, 0.42, lift * lift);
}

interface Bristle {
  /** Place across the brush, -1 to 1. */
  across: number;
  load: number;
  deplete: number;
  from: number;
  to: number;
  width: number;
  splay: number;
  seed: number;
}

/** 76 bristles in nine tufts, each with its own share of ink. Always the same brush. */
function makeBristles(): Bristle[] {
  const centers = [-0.88, -0.66, -0.45, -0.24, -0.04, 0.16, 0.37, 0.6, 0.85];
  const loads = [0.58, 1.1, 0.44, 1.34, 1.26, 0.46, 1.12, 0.62, 0.48];
  const ends = [0.68, 0.9, 0.72, 1, 0.97, 0.75, 0.91, 0.78, 0.65];
  return Array.from({ length: 76 }, (_, i) => {
    const s = i + 1;
    const tuft = Math.min(centers.length - 1, Math.floor(((i + 0.5) / 76) * centers.length));
    const center = centers[tuft]!;
    const load = loads[tuft]!;
    const r2 = hash(s, 23, 73);
    const r3 = hash(s, 37, 79);
    const across = clamp(center + (hash(s, 11, 71) - 0.5) * 0.165, -1, 1);
    const off = Math.abs(across);
    const heart = off < 0.28;
    return {
      across,
      load: load * (0.86 + r2 * 0.28) * (1 - 0.18 * off * off),
      deplete: (0.72 + Math.max(0, 1.22 - load) * 0.62) * (0.88 + r3 * 0.24) * (heart ? 0.74 : 1),
      from: clamp((across + 1) * 0.011 + hash(s, 53, 83) * 0.014, 0, 0.036),
      to: clamp(ends[tuft]! + (hash(s, 67, 89) - 0.36) * (heart ? 0.08 : 0.14), 0.56, 1),
      width: lerp(1.18, 0.62, off) * (0.82 + r2 * 0.36),
      splay: center * (0.14 + r3 * 0.18),
      seed: (s * 7) & 255,
    };
  });
}

export interface Stroke {
  /** Side in pixels. */
  side: number;
  rgba: Uint8ClampedArray<ArrayBuffer>;
  /** When along the stroke (0–1) the brush reaches a pixel. */
  reached: Float32Array;
  /** The pixels that carry ink. */
  inked: Uint32Array;
}

/** Paints the whole stroke of a mark of `size` CSS px once, at `side` pixels. */
export function paintStroke(size: number, side: number, palette: InkPalette, paper: Paper): Stroke {
  const scale = side / size;
  const ink = new Float32Array(side * side);
  const wet = new Float32Array(side * side);
  const reached = new Float32Array(side * side).fill(2);
  const c = side / 2;
  const headHalf = (size * HEAD * scale) / 2;
  const steps = Math.round(size * 2.15);
  const grid = 1.15 / scale;

  const stamp = (sx: number, sy: number, r: number, deposit: number, threshold: number, u: number, wetness: number, edge: number) => {
    const reach = Math.ceil(r + 0.5);
    const x1 = Math.min(side - 1, Math.ceil(sx + reach));
    const y1 = Math.min(side - 1, Math.ceil(sy + reach));
    const r2 = r * r;
    for (let y = Math.max(0, Math.floor(sy - reach)); y <= y1; y++) {
      const dy = y + 0.5 - sy;
      for (let x = Math.max(0, Math.floor(sx - reach)); x <= x1; x++) {
        const dx = x + 0.5 - sx;
        const d2 = dx * dx + dy * dy;
        if (d2 >= r2) continue;
        const fall = 1 - d2 / Math.max(0.25, r2);
        const height = sample(paper.tooth, x * grid + 17.3, y * grid + 43.1);
        const least = threshold + (1 - fall) * (0.14 + 0.36 * GRAIN) * edge;
        const soft = 0.24 + 0.14 * (1 - GRAIN * 0.5);
        const transfer = fall * deposit * smoothstep(least - soft, least + soft, height);
        if (transfer <= 0.004) continue;
        const i = y * side + x;
        const before = ink[i]!;
        ink[i] = Math.min(1.48, before + transfer * (1 - before * 0.48));
        if (wetness > 0) wet[i] = Math.min(1, wet[i]! + transfer * wetness);
        if (u < reached[i]!) reached[i] = u;
      }
    }
  };

  // The way of the brush: a point, the direction outwards, the pressure.
  const way = Array.from({ length: steps + 1 }, (_, i) => {
    const u = i / steps;
    const a = START + SWEEP * u;
    const sway = (noise(u * 4 + 1.2, 7) - 0.5) * 0.01 * (0.4 + 0.6 * GRAIN);
    const r = (RADIUS + sway - smoothstep(0.8, 1, u) ** 1.8 * 0.009) * size * scale;
    const [nx, ny] = [-Math.sin(a), -Math.cos(a)];
    return { u, nx, ny, x: c + r * nx, y: c + r * ny, p: pressure(u) };
  });
  const head = way[0]!;

  // The belly of the brush: the wet, closed opening of the stroke.
  const bellyEnd = lerp(0.86, 0.26, DRYNESS);
  for (const { u, nx, ny, x, y, p } of way) {
    const fade = 1 - smoothstep(bellyEnd * 0.52, bellyEnd, u);
    if (fade <= 0.01) continue;
    const jitter = (noise(u * 18 + 3.1, 41) - 0.5) * 0.045 * headHalf * GRAIN;
    stamp(
      x + nx * jitter,
      y + ny * jitter,
      Math.max(1, headHalf * p * lerp(0.9, 0.72, DRYNESS)),
      0.28 * fade * (1 + 0.36 * (1 - smoothstep(0, 0.16, u))),
      lerp(-0.18, 0.3, smoothstep(bellyEnd * 0.35, bellyEnd, u)) * (0.4 + 0.6 * GRAIN),
      u * 0.98 + 0.012 * (1 - fade),
      (1 - smoothstep(0.08, 0.62, u)) * fade * 0.52,
      1,
    );
  }

  // Every bristle on its own: it runs dry, splays and lifts off.
  const dryRate = lerp(0.18, 1.52, DRYNESS);
  makeBristles().forEach((b, index) => {
    const off = Math.abs(b.across);
    const last = Math.min(steps, Math.floor(b.to * steps));
    for (let i = Math.floor(b.from * steps); i <= last; i++) {
      const { u, nx, ny, x, y, p } = way[i]!;
      const load = b.load * (1 - b.deplete * dryRate * u ** 0.9);
      if (load <= -0.18) continue;
      const along = (u - b.from) / Math.max(0.01, b.to - b.from);
      const lift = 1 - smoothstep(0.8, 1, along);
      const wander = (noise(u * 14 + index * 0.37, b.seed) - 0.5) * 0.14 * GRAIN;
      const offset = (b.across + b.splay * DRYNESS * smoothstep(0.22, 0.88, u) + wander) * headHalf * p;
      const left = load * (0.45 + 0.55 * lift);
      stamp(
        x + nx * offset,
        y + ny * offset,
        Math.max(0.62, Math.max(0.75, 1.18 * scale) * b.width * (0.48 + 0.52 * Math.sqrt(p)) * (0.38 + 0.62 * lift)),
        clamp((0.52 + left * 0.55) * smoothstep(0, 0.04, along) * (0.35 + 0.65 * lift), 0.06, 0.92),
        clamp((0.62 - left) * 1.18 + off * 0.12 * DRYNESS, -0.22, 0.9),
        u,
        u < 0.55 ? (1 - u / 0.55) * 0.45 : 0,
        off > 0.76 ? 1.18 : 0.88,
      );
    }
  });

  const spread = blurred(wet, side, Math.max(1, Math.round(lerp(1.2, 3.6, GRAIN) * scale)));
  const rgba = new Uint8ClampedArray(side * side * 4);
  const inked: number[] = [];
  const { dense, mid, wash, bleed } = palette;
  const bleedShare = (palette.dark ? 0.24 : 0.44) * GRAIN;
  for (let y = 0; y < side; y++) {
    for (let x = 0; x < side; x++) {
      const i = y * side + x;
      const amount = ink[i]!;
      let run = 0;
      if (spread[i]! > 0.015) run = clamp(spread[i]! * sample(paper.bleed, x * grid * 1.55 + 71, y * grid * 1.55 + 29) ** 1.3 * bleedShare, 0, 0.55);
      if (amount <= 0.018 && run <= 0.01) continue;

      let u = reached[i]!;
      if (u > 1.5) {
        // Only bleed: it comes a moment after the brush went by.
        const turn = Math.PI * 2;
        u = clamp((((Math.atan2(c - x, c - y) - START) % turn) + turn) % turn / SWEEP + 0.025, 0.01, 0.99);
      } else if (u < 0.05) {
        u = clamp(u + (Math.hypot(x - head.x, y - head.y) / (headHalf * 1.45)) * 0.032, 0, 0.08);
      }
      reached[i] = u;

      const thin = amount < 0.78;
      const k = thin ? smoothstep(0.08, 0.78, amount) : smoothstep(0.78, 1.32, amount);
      const [from, to] = thin ? [wash, mid] : [mid, dense];
      const tail = smoothstep(0.55, 0.98, u) * (1 - clamp(amount, 0, 1)) * 0.35;
      const alpha = smoothstep(0.02, 0.52, amount);
      const under = run * (1 - alpha);
      const total = alpha + under;
      for (let ch = 0 as 0 | 1 | 2; ch < 3; ch++) {
        const v = lerp(lerp(from[ch], to[ch], k), wash[ch], tail);
        rgba[i * 4 + ch] = (v * alpha + bleed[ch] * under) / total;
      }
      rgba[i * 4 + 3] = total * 255;
      inked.push(i);
    }
  }
  return { side, rgba, reached, inked: Uint32Array.from(inked) };
}

/** A box blur, both ways. */
function blurred(source: Float32Array, side: number, r: number): Float32Array {
  const pass = (from: Float32Array, step: number, line: number): Float32Array => {
    const to = new Float32Array(from.length);
    for (let l = 0; l < side; l++) {
      const at = (k: number) => from[l * line + clamp(k, 0, side - 1) * step]!;
      let sum = 0;
      for (let k = -r; k <= r; k++) sum += at(k);
      for (let k = 0; k < side; k++) {
        to[l * line + k * step] = sum / (r * 2 + 1);
        sum += at(k + r + 1) - at(k - r);
      }
    }
    return to;
  };
  return pass(pass(source, 1, side), side, 1);
}

/** The stroke as far as the brush has come (`u`), with the light on the ink it has just left. */
export function revealStroke(stroke: Stroke, u: number, palette: InkPalette, out: Uint8ClampedArray): void {
  const { rgba, reached, inked } = stroke;
  const { flash } = palette;
  const gain = (palette.dark ? 0.14 : 0.16) * SHEEN;
  out.fill(0);
  for (const i of inked) {
    const at = reached[i]!;
    if (at > u + 0.048) continue;
    const shown = smoothstep(u + 0.0216, u - 0.048, at);
    if (shown <= 0.004) continue;
    const age = u - at;
    const light = age < 0.16 ? (1 - smoothstep(0.01, 0.16, age)) * gain : 0;
    const o = i * 4;
    out[o] = lerp(rgba[o]!, flash[0], light);
    out[o + 1] = lerp(rgba[o + 1]!, flash[1], light);
    out[o + 2] = lerp(rgba[o + 2]!, flash[2], light);
    out[o + 3] = rgba[o + 3]! * shown;
  }
}

// ── The drop on the paper ─────────────────────────────────────────────────

/** Side of the drop's own picture, in pixels. */
export const POOL = 128;
/** That picture reaches this far beyond the drop's radius (shadow, fibres). */
export const POOL_REACH = 1.36;

const coord = (i: number) => ((i + 0.5 - POOL / 2) / (POOL / 2)) * POOL_REACH;

/** The drop after it has landed: a wet dome, one wave, then flat ink in the paper. */
export class InkPool {
  readonly pixels = new Uint8ClampedArray(POOL * POOL * 4);
  private readonly palette: InkPalette;
  private readonly height = new Float32Array(POOL * POOL);
  /** Distance from the middle, 1 at the drop's uneven edge. */
  private readonly reach = new Float32Array(POOL * POOL);
  private readonly tooth = new Float32Array(POOL * POOL);
  private readonly fiber = new Float32Array(POOL * POOL);
  private readonly shade = new Float32Array(POOL * POOL);
  private readonly surface = new Float32Array(POOL * POOL);

  constructor(palette: InkPalette, paper: Paper) {
    this.palette = palette;
    const g = 0.26 + 0.74 * GRAIN;
    for (let y = 0; y < POOL; y++) {
      for (let x = 0; x < POOL; x++) {
        const i = y * POOL + x;
        const [px, py] = [coord(x), coord(y)];
        const a = Math.atan2(py, px);
        const tooth = sample(paper.tooth, x * 1.35 + 91, y * 1.35 + 37);
        const edge = 1 + g * (0.013 * Math.sin(a * 2 + 0.65) + 0.009 * Math.cos(a * 3 - 1.15) + 0.005 * Math.sin(a * 5 + 2.05) + 0.003 * Math.cos(a * 7 - 0.35)) + (tooth - 0.5) * 0.018 * GRAIN;
        const rn = Math.hypot(px, py) / edge;
        this.tooth[i] = tooth;
        this.fiber[i] = sample(paper.bleed, x * 1.75 + 51, y * 1.75 + 113);
        this.reach[i] = rn;
        this.height[i] = rn < 1 ? (1 - rn ** 4.1) ** 0.52 * 0.3 : 0;
        this.shade[i] = smoothstep(1.2, 0.86, Math.hypot(px - 0.05, py - 0.07));
      }
    }
  }

  /** The dome's surface, with the wave `age` after the drop landed. */
  private raise(age: number, wet: number): void {
    const { surface, height, reach } = this;
    const life = smoothstep(0, 0.08, age) * (1 - smoothstep(0.55, 1.6, age)) * WAVE * 0.145;
    const r1 = age * 0.86;
    const s1 = 0.095 + age * 0.068;
    const s2 = 0.085 + age * 0.062;
    const second = age > 0.2 ? smoothstep(0.2, 0.42, age) * 0.22 : 0;
    for (let y = 0; y < POOL; y++) {
      for (let x = 0; x < POOL; x++) {
        const i = y * POOL + x;
        const rn = reach[i]!;
        if (rn >= 1.02) {
          surface[i] = 0;
          continue;
        }
        let z = height[i]!;
        // The wave dies at the edge; nothing comes back.
        const open = life > 0.0001 ? 1 - smoothstep(0.56, 0.98, rn) : 0;
        if (open > 0.001) {
          const d = Math.hypot(coord(x), coord(y));
          const crest = (d - r1) / s1;
          const trail = (d - (r1 - s1 * 1.55)) / (s1 * 1.2);
          let wave = Math.exp(-0.5 * crest * crest) - 0.34 * Math.exp(-0.5 * trail * trail);
          if (second > 0) wave += second * Math.exp(-0.5 * ((d - Math.max(0, r1 - 0.34)) / s2) ** 2);
          z += wave * life * open;
        }
        surface[i] = z * wet;
      }
    }
  }

  /** Paints the drop `age` (in wave time) after the impact, `absorbed` 0 (a dome) to 1 (flat ink). */
  paint(age: number, absorbed: number): void {
    const { pixels: data, reach, tooth, fiber, shade, palette: p } = this;
    const wet = 1 - smoothstep(0, 0.92, absorbed);
    const stainMix = smoothstep(0.06, 0.95, absorbed);
    const bloom = (1 - (1 - absorbed) ** 2.2) * 0.046;
    const gloss = SHEEN * wet;
    if (wet > 0.002) this.raise(age, wet);

    const aa = ((POOL_REACH * 2) / POOL) * 1.12;
    const gain = POOL * 0.44;
    const sheenGain = (p.dark ? 0.45 : 0.38) * gloss;
    const rimGain = (p.dark ? 0.42 : 0.3) * gloss;
    const shadow = (p.dark ? 0.54 : 0.22) * (0.25 + 0.75 * SHEEN) * (1 - smoothstep(0, 0.78, absorbed));
    const grain = GRAIN * stainMix;
    const color: [number, number, number] = [0, 0, 0];
    const toward = (to: Rgb, t: number) => {
      color[0] = lerp(color[0], to[0], t);
      color[1] = lerp(color[1], to[1], t);
      color[2] = lerp(color[2], to[2], t);
    };

    for (let y = 0; y < POOL; y++) {
      for (let x = 0; x < POOL; x++) {
        const i = y * POOL + x;
        const o = i * 4;
        const rn = reach[i]!;
        const f = fiber[i]!;
        // The ink creeps outwards along the fibres as it soaks in.
        const edge = 1 + bloom * (0.42 + 1.08 * f * (0.35 + 0.65 * GRAIN));
        const feather = aa + (0.042 + 0.054 * f) * grain;
        const outside = rn - edge;
        const under = shade[i]! * shadow;

        if (outside >= feather) {
          const wick = smoothstep(edge + 0.12 * GRAIN, edge, rn) * f ** 1.38 * (p.dark ? 0.14 : 0.34) * (0.28 + 0.72 * stainMix) * GRAIN * (1 - under);
          const alpha = under + wick;
          data[o + 3] = alpha * 255;
          if (alpha <= 0.002) continue;
          for (let ch = 0 as 0 | 1 | 2; ch < 3; ch++) data[o + ch] = (p.shadow[ch] * under + p.stainBleed[ch] * wick) / alpha;
          continue;
        }

        // Flat ink: the pigment gathers at the edge, the paper's tooth shows through.
        const edgePool = smoothstep(edge * 0.74, edge * 0.97, rn) * (0.2 + 0.28 * GRAIN) * (0.72 + 0.45 * f) * stainMix;
        [color[0], color[1], color[2]] = p.stain;
        toward(p.stainRim, clamp(edgePool, 0, 0.55));
        toward(p.stainLift, (1 - tooth[i]!) * (0.22 + 0.14 * smoothstep(0.65, 1, rn)) * grain);
        const [sr, sg, sb] = color;

        if (wet > 0.002) {
          const depth = smoothstep(0.55, 0.99, rn);
          [color[0], color[1], color[2]] = p.core;
          toward(p.deep, depth * (0.28 + 0.72 * gloss));
          if (rn < 1.01) this.light(x, y, rn, depth, gain, gloss, sheenGain, rimGain, color, toward);
          toward([sr, sg, sb], stainMix);
        }

        const cover = smoothstep(feather, -feather, outside);
        const kept = cover < 0.99 && grain > 0.05 ? clamp(cover * lerp(1, 0.72 + 0.46 * tooth[i]!, grain), 0, 1) : cover;
        const below = under * (1 - kept);
        const alpha = kept + below;
        data[o + 3] = alpha * 255;
        if (alpha <= 0.002) continue;
        for (let ch = 0 as 0 | 1 | 2; ch < 3; ch++) data[o + ch] = (color[ch] * kept + p.shadow[ch] * below) / alpha;
      }
    }
  }

  /** Light from the top left on the dome: a soft sky, dips, the bright shoulder of the edge. */
  private light(
    x: number,
    y: number,
    rn: number,
    depth: number,
    gain: number,
    gloss: number,
    sheenGain: number,
    rimGain: number,
    color: [number, number, number],
    toward: (to: Rgb, t: number) => void,
  ): void {
    const { surface, palette: p } = this;
    const z = (dx: number, dy: number) => surface[clamp(y + dy, 0, POOL - 1) * POOL + clamp(x + dx, 0, POOL - 1)]!;
    const gx = (z(1, 0) - z(-1, 0)) * 0.5 * gain;
    const gy = (z(0, 1) - z(0, -1)) * 0.5 * gain;
    const nz = 1 / Math.sqrt(gx * gx + gy * gy + 1);
    const nx = -gx * nz;
    const ny = -gy * nz;
    const rx = 2 * nz * nx;
    const ry = 2 * nz * ny;
    const slope = nx * -0.52 + ny * -0.78;
    const sky = rx * -0.52 + ry * -0.78;
    const band = smoothstep(0.86, 0.12, Math.abs(rx * 0.56 + ry * 0.82 + 0.42)) * smoothstep(1.05, 0.2, Math.abs(rx * -0.82 + ry * 0.56)) * smoothstep(-0.12, 0.38, sky);
    toward(p.trough, smoothstep(0.04, 0.68, -slope) * (0.26 + 0.22 * depth) * gloss);
    const crest = smoothstep(0.03, 0.7, slope) * 0.64 + band * 0.44 + smoothstep(-0.22, 0.85, sky) * 0.14;
    toward(p.sheen, clamp(crest * sheenGain, 0, p.dark ? 0.54 : 0.46));
    const shoulder = Math.max(0, 1 - nz) ** 2.4 * smoothstep(0.66, 0.96, rn);
    toward(p.rim, clamp(shoulder * smoothstep(-0.25, 0.68, slope) * rimGain * 1.45, 0, p.dark ? 0.62 : 0.44));
    toward(p.scatter, smoothstep(0.2, 0.9, -slope) * shoulder * (p.dark ? 0.16 : 0.12) * gloss);
    const crease = 1 - smoothstep(0.9, 1, rn) * (p.dark ? 0.24 : 0.32) * (0.35 + 0.65 * gloss);
    color[0] *= crease;
    color[1] *= crease;
    color[2] *= crease;
  }
}
