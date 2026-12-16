/**
 * The opening animation on its canvas: the brush paints the mark, the drop
 * falls straight down onto its place, sends one wave outwards and soaks into
 * the paper (or stays wet). Everything slow is done in `prepare`, before the
 * first frame; `draw(t)` only depends on `t`.
 */
import {
  clamp,
  dome,
  type InkPalette,
  InkPool,
  lerp,
  makePaper,
  mix,
  paintStroke,
  type Paper,
  paperPixels,
  POOL,
  POOL_REACH,
  revealStroke,
  type Rgb,
  SHEEN,
  smoothstep,
  TILE,
} from "./ink";

/**
 * Seconds. The phases of the prototype, overlapped: the wave and the soaking
 * keep the most room. `hold`: how long the finished mark stands after `end`.
 */
export const TIMELINE = { drawn: 0.62, drop: 0.58, impact: 0.82, wordmark: 0.95, soak: 1.16, end: 1.78, hold: 0.62 } as const;

/** CSS px: the mark, and the room around it for the falling drop. */
const MARK = 196;
const PAD = 24;
export const STAGE = MARK + PAD * 2;

/** The wave crosses the drop in the time it has here, not in the prototype's. */
const WAVE_RATE = 1.7;

const rgba = (c: Rgb, a: number) => `rgb(${c[0]} ${c[1]} ${c[2]} / ${clamp(a, 0, 1)})`;

/** The brush sets off at once and slows into the lift-off. */
function brushEase(t: number): number {
  const x = clamp(t, 0, 1);
  const eased = x < 0.5 ? 2.15 * x * x : 1 - (2 - 2 * x) ** 2.3 / 2;
  return clamp(lerp(x, eased, 0.8), 0, 1);
}

function surface(side: number): CanvasRenderingContext2D {
  const canvas = document.createElement("canvas");
  canvas.width = side;
  canvas.height = side;
  const ctx = canvas.getContext("2d");
  if (!ctx) throw new Error("no 2d canvas");
  return ctx;
}

export interface SplashScene {
  draw: (t: number) => void;
  /** The paper's tooth as a repeating fill for the card. */
  grain: HTMLCanvasElement;
}

export function prepare(canvas: HTMLCanvasElement, palette: InkPalette, staysWet: boolean): SplashScene {
  const ctx = canvas.getContext("2d");
  if (!ctx) throw new Error("no 2d canvas");
  const scale = clamp(window.devicePixelRatio || 1, 1, 2);
  canvas.width = Math.round(STAGE * scale);
  canvas.height = canvas.width;

  const paper: Paper = makePaper();
  const grain = surface(TILE);
  grain.putImageData(new ImageData(paperPixels(paper), TILE, TILE), 0, 0);

  const side = Math.round(MARK * scale);
  const stroke = paintStroke(MARK, side, palette, paper);
  const strokeCtx = surface(side);
  const frame = new ImageData(side, side);
  const pool = new InkPool(palette, paper);
  const poolCtx = surface(POOL);
  const poolFrame = new ImageData(pool.pixels, POOL, POOL);
  // The first paintings are the slow ones (the engine compiles them): not during the wave.
  for (const absorbed of [0, 0.4, 1]) pool.paint(0.4, absorbed);

  const at = dome(MARK);
  const drop = { x: at.x + PAD, y: at.y + PAD, r: at.r };
  let painted = "";

  const brush = (t: number) => {
    const u = t < TIMELINE.drawn ? brushEase(t / TIMELINE.drawn) : 1 + (t - TIMELINE.drawn) * 1.4;
    // Dry after that: the picture on the canvas stays as it is.
    const key = u > 1.17 ? "dry" : "wet";
    if (painted !== "dry") {
      revealStroke(stroke, u, palette, frame.data);
      strokeCtx.putImageData(frame, 0, 0);
      painted = key;
    }
    ctx.drawImage(strokeCtx.canvas, PAD, PAD, MARK, MARK);
  };

  return {
    grain: grain.canvas,
    draw: (t) => {
      if (t < TIMELINE.drawn) painted = "";
      ctx.setTransform(scale, 0, 0, scale, 0, 0);
      ctx.clearRect(0, 0, STAGE, STAGE);
      if (t > 0) brush(t);
      if (t >= TIMELINE.impact) {
        const age = t - TIMELINE.impact;
        pool.paint(age * WAVE_RATE, staysWet ? 0 : clamp((t - TIMELINE.soak) / (TIMELINE.end - TIMELINE.soak), 0, 1));
        poolCtx.putImageData(poolFrame, 0, 0);
        const r = drop.r * POOL_REACH * lerp(0.94, 1, smoothstep(0, 0.085, age));
        ctx.drawImage(poolCtx.canvas, drop.x - r, drop.y - r, r * 2, r * 2);
      } else if (t > TIMELINE.drop) {
        fall(ctx, palette, drop, (t - TIMELINE.drop) / (TIMELINE.impact - TIMELINE.drop));
      }
    },
  };
}

/** The drop above its place: a little larger and out of focus, then sharp, with its shadow closing in under it. */
function fall(ctx: CanvasRenderingContext2D, p: InkPalette, drop: { x: number; y: number; r: number }, s: number): void {
  const height = 1 - s * s;
  const focus = 1 - height ** 0.82;
  const alpha = smoothstep(0, 0.72, s) ** 1.08;
  const r = drop.r * 0.95 * lerp(1, 1.28, height ** 0.88);
  const disc = (x: number, y: number, radius: number, fill: CanvasGradient) => {
    ctx.fillStyle = fill;
    ctx.beginPath();
    ctx.arc(x, y, radius, 0, Math.PI * 2);
    ctx.fill();
  };

  const [sx, sy, sr] = [drop.x + height * 1.6, drop.y + height * 2.4, drop.r * lerp(1.04, 1.48, height)];
  const dark = (p.dark ? 0.48 : 0.22) * lerp(1, 0.16, height ** 0.75) * alpha;
  const shade = ctx.createRadialGradient(sx, sy, sr * lerp(0.62, 0.16, height), sx, sy, sr * 1.14);
  shade.addColorStop(0, rgba(p.shadow, dark));
  shade.addColorStop(0.68, rgba(p.shadow, dark * 0.3));
  shade.addColorStop(1, rgba(p.shadow, 0));
  disc(sx, sy, sr * 1.14, shade);

  const blur = r * lerp(p.dark ? 0.14 : 0.18, 0.024, focus);
  const outer = r + blur * 0.45;
  const inner = r - blur * 0.55;
  const full = alpha * lerp(0.84, 1, focus);
  const body = ctx.createRadialGradient(drop.x - r * 0.14 * focus, drop.y - r * 0.18 * focus, inner * 0.06, drop.x, drop.y, outer);
  const middle = clamp((inner * 0.8) / outer, 0.12, 0.86);
  body.addColorStop(0, rgba(mix(p.core, p.sheen, 0.16 * SHEEN * focus), full));
  body.addColorStop(middle, rgba(p.core, full));
  body.addColorStop(clamp(inner / outer, middle + 0.02, 0.975), rgba(p.deep, full * 0.96));
  body.addColorStop(1, rgba(p.deep, 0));
  disc(drop.x, drop.y, outer, body);

  const [vx, vy] = [drop.x - r * 0.24, drop.y - r * 0.28];
  const veil = ctx.createRadialGradient(vx, vy, 0, vx, vy, r * 0.72);
  veil.addColorStop(0, rgba(p.sheen, 0.24 * SHEEN * focus * full));
  veil.addColorStop(1, rgba(p.sheen, 0));
  disc(drop.x, drop.y, inner, veil);
}
