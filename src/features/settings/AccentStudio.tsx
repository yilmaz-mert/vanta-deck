/**
 * The accent picker's panel: OKLCH lightness × chroma plane and hue strip,
 * each showing where the engine (`accentColors`) would have to fight the
 * palette, the tones it derives, and the app's own controls painted with them.
 *
 * Dragging renders nothing in React. The pointer is captured, its moves are
 * folded into one per frame, and that frame writes the thumbs, the plane's
 * hue (CSS custom properties: the plane and the strip are CSS gradients), the
 * preview's colours and the hex straight into the page (`paint`). The pick
 * becomes state on release (arrows: once they rest), and only then do the
 * verdict, the ratios, the harmonies and the hatched margins follow.
 */
import { Check, Info, Pipette, TriangleAlert } from "lucide-react";
import { type FormEvent, type KeyboardEvent, type PointerEvent, type RefObject, useEffect, useLayoutEffect, useRef, useState } from "react";
import { useT } from "@/i18n";
import {
  avoided,
  cusp,
  FAINT,
  fitted,
  fromHex,
  gamutEdge,
  harmonies,
  inGamut,
  judge,
  type Lch,
  mistakenFor,
  nearestSafe,
  nudge,
  PLANE_L,
  planeLight,
  type Stage,
  stageOf,
  toHex,
  vivid,
} from "@/lib/accent-space";
import { distance } from "@/lib/contrast";
import { accentOverrides, isHexColor } from "@/lib/palette";
import type { DarkPalette, LightPalette } from "@/lib/tauri";
import { Button } from "@/components/ui/button";
import { KeyCombo } from "@/components/ui/kbd";
import { PopoverTitle } from "@/components/ui/popover";
import { ProgressBar } from "@/components/ui/progress-bar";
import { Switch } from "@/components/ui/switch";
import { cn } from "@/lib/utils";

const W = 300;
const PLANE_H = 196;
const HUE_H = 14;
/** The plane's margins are judged at every `CELL` px and blended between. */
const CELL = 8;
/** Arrows: the pick becomes state once the keys have rested this long. */
const KEY_REST = 160;

/**
 * The plane at any hue: 2 px rows, each a gradient from grey to the hue's
 * cusp chroma at its lightness (`--h`, `--edge`). Past sRGB it is clipped
 * (`gamutEdge`), so a hue turn is a restyle, not a redraw.
 */
const PLANE_ROWS = PLANE_H / 2;
const PLANE_BACKGROUND = Array.from({ length: PLANE_ROWS }, (_, i) => {
  const l = planeLight((2 * i + 1) / PLANE_H).toFixed(4);
  return `linear-gradient(to right in oklch, oklch(${l} 0 var(--h)), oklch(${l} var(--edge) var(--h))) 0 ${2 * i}px / 100% 2px no-repeat`;
}).join(", ");
const OUTLINE_ROWS = 49;

/** Every hue at its most telling, every 10°. */
const HUE_BACKGROUND = `linear-gradient(to right, ${Array.from({ length: 37 }, (_, i) => toHex(vivid(i * 10))).join(", ")})`;

interface EyeDropperApi {
  open(): Promise<{ sRGBHex: string }>;
}
const EyeDropper = (window as unknown as { EyeDropper?: new () => EyeDropperApi }).EyeDropper;

const lightAt = (y: number) => planeLight(y / PLANE_H);
const yOf = (l: number) => ((PLANE_L[0] - l) / (PLANE_L[0] - PLANE_L[1])) * PLANE_H;
const clamp = (v: number, max: number) => Math.min(max, Math.max(0, v));

/** How far a point is from each line the plane draws; < 0 is on the wrong side. */
function margins(p: Lch, stage: Stage): [avoid: number, exact: number] {
  const hex = toHex(fitted(p));
  const j = judge(hex, stage, p.c);
  const near = (other: string) => Math.min(mistakenFor(j.colors, other), 60) - stage.near;
  const avoid = Math.min((j.edge - FAINT) * 8, near(stage.warning), near(stage.destructive));
  const exact = 9 - Math.max(distance(j.colors.ink, hex), distance(j.colors.fill, hex));
  return [avoid, exact];
}

/** The card's palette as the picker judges it, its own filled tone (`--brand-strong`) and download colour. */
type Staged = Stage & { ownFill: string; download: string };

function readStage(el: HTMLElement, dark: boolean): Staged {
  const s = getComputedStyle(el);
  const token = (name: string) => s.getPropertyValue(name).trim();
  const stage = stageOf({
    surfaces: ["--canvas", "--surface", "--elevated"].map(token).filter(isHexColor),
    dark,
    warning: token("--warning"),
    destructive: token("--destructive"),
    own: token("--brand"),
  });
  return { ...stage, ownFill: token("--brand-strong"), download: token("--work-download") };
}

/** After the browser has shown the frame: the margins are costly, the pick itself must not wait for them. */
function afterPaint(run: () => void): () => void {
  let timer = 0;
  const frame = requestAnimationFrame(() => {
    timer = window.setTimeout(run);
  });
  return () => {
    cancelAnimationFrame(frame);
    clearTimeout(timer);
  };
}

/** The page nodes a drag frame writes to. */
interface Nodes {
  plane: HTMLDivElement | null;
  planeColour: HTMLDivElement | null;
  planeMarks: HTMLCanvasElement | null;
  planeThumb: HTMLSpanElement | null;
  hue: HTMLDivElement | null;
  hueMarks: HTMLCanvasElement | null;
  hueThumb: HTMLSpanElement | null;
  after: HTMLSpanElement | null;
  hex: HTMLInputElement | null;
  preview: HTMLDivElement | null;
}
type NodeRefs = { [K in keyof Nodes]: (el: Nodes[K]) => void };

/** The nodes, and one ref callback each that stays the same across renders. */
function useNodes(): [Nodes, NodeRefs] {
  const [both] = useState((): [Nodes, NodeRefs] => {
    const nodes: Nodes = {
      plane: null,
      planeColour: null,
      planeMarks: null,
      planeThumb: null,
      hue: null,
      hueMarks: null,
      hueThumb: null,
      after: null,
      hex: null,
      preview: null,
    };
    const refs = Object.fromEntries(
      Object.keys(nodes).map((key) => [
        key,
        (el: HTMLElement | null) => {
          Object.assign(nodes, { [key]: el });
        },
      ]),
    ) as NodeRefs;
    return [nodes, refs];
  });
  return both;
}

export function AccentStudio({
  theme,
  palette,
  pastel,
  paletteName,
  accent,
  onApply,
  onCancel,
}: {
  theme: "dark" | "light";
  palette: DarkPalette | LightPalette;
  /** Light palettes' pastel accents are on: the palette's own colour and the download's are theirs. */
  pastel: boolean;
  paletteName: string;
  accent: string | null;
  onApply: (hex: string) => void;
  onCancel: () => void;
}) {
  const t = useT().settings.appearance.picker;
  const dark = theme === "dark";
  const stageRef = useRef<HTMLSpanElement>(null);
  const [stage, setStage] = useState<Staged | null>(null);
  /** The pick as state: what the verdict, ratios and harmonies are about. */
  const [p, setP] = useState<Lch | null>(null);
  /** The pick on screen: ahead of `p` while a drag or the arrows run. */
  const live = useRef<Lch | null>(null);
  /** The plane's hue and chroma at its right side, as last painted. */
  const shown = useRef({ h: Number.NaN, edge: 1 });
  /** What the hatched margins were drawn for; hidden while the pick has left it. */
  const marked = useRef({ h: Number.NaN, l: Number.NaN, c: Number.NaN });
  const keyRest = useRef(0);
  const [nodes, ref] = useNodes();

  useLayoutEffect(() => {
    if (!stageRef.current) return;
    const s = readStage(stageRef.current, dark);
    setStage(s);
    setP((now) => now ?? fromHex(accent ?? s.own));
  }, [dark, palette, pastel, accent]);

  useEffect(() => () => clearTimeout(keyRest.current), []);

  /** Writes the pick into the page; no React. */
  const paint = (q: Lch) => {
    live.current = q;
    const n = nodes;
    const at = fitted(q);
    const hex = toHex(at);
    // As `paintAccent` would, without reading the page back: the palette was read once (`readStage`).
    if (n.preview && stage) {
      for (const [name, value] of Object.entries(accentOverrides(hex, stage.surfaces, stage.download, dark))) {
        if (value) n.preview.style.setProperty(name, value);
        else n.preview.style.removeProperty(name);
      }
    }
    if (q.h !== shown.current.h) {
      const edge = cusp(q.h).c;
      shown.current = { h: q.h, edge };
      if (n.planeColour) {
        const outline = gamutEdge(q.h, edge, OUTLINE_ROWS - 1)
          .map((share, i) => `${(share * W).toFixed(1)}px ${((i / (OUTLINE_ROWS - 1)) * PLANE_H).toFixed(1)}px`)
          .join(", ");
        n.planeColour.style.setProperty("--h", q.h.toFixed(2));
        n.planeColour.style.setProperty("--edge", edge.toFixed(4));
        n.planeColour.style.clipPath = `polygon(0 0, ${outline}, 0 ${PLANE_H}px)`;
      }
    }
    const { edge } = shown.current;
    const m = marked.current;
    if (n.planeMarks) n.planeMarks.style.opacity = q.h === m.h ? "1" : "0";
    if (n.hueMarks) n.hueMarks.style.opacity = q.l === m.l && q.c === m.c ? "1" : "0";
    if (n.planeThumb) {
      n.planeThumb.style.transform = `translate(${(at.c / edge) * W + 1 - 8}px, ${yOf(at.l) + 1 - 8}px)`;
      n.planeThumb.style.backgroundColor = hex;
    }
    if (n.hueThumb) {
      n.hueThumb.style.transform = `translateX(${(q.h / 360) * W + 1 - 3}px)`;
      n.hueThumb.style.backgroundColor = toHex(vivid(q.h));
    }
    if (n.plane) {
      n.plane.setAttribute("aria-valuenow", String(Math.round(at.l * 100)));
      n.plane.setAttribute("aria-valuetext", t.planeValue(Math.round(at.l * 100), at.c.toFixed(3)));
    }
    n.hue?.setAttribute("aria-valuenow", String(Math.round(q.h)));
    if (n.after) n.after.style.backgroundColor = hex;
    // Not under the user's typing.
    if (n.hex && document.activeElement !== n.hex) n.hex.value = hex;
  };

  /** Arrows: on screen at once, state once they rest. */
  const step = (q: Lch) => {
    paint(q);
    clearTimeout(keyRest.current);
    keyRest.current = window.setTimeout(() => setP(q), KEY_REST);
  };

  const pick = (q: Lch) => {
    clearTimeout(keyRest.current);
    setP(q);
  };

  // Every new state is painted before the browser shows it.
  useLayoutEffect(() => {
    if (p && stage) paint(p);
  }, [p, stage]);

  // The hatched margins: only for a pick that has come to rest.
  const h = p?.h;
  useEffect(() => {
    const canvas = nodes.planeMarks;
    if (h === undefined || !stage || !canvas) return;
    return afterPaint(() => {
      drawPlaneMarks(canvas, h, cusp(h).c, stage);
      marked.current.h = h;
      if (live.current) canvas.style.opacity = live.current.h === h ? "1" : "0";
    });
  }, [h, stage, nodes]);
  const l = p?.l;
  const c = p?.c;
  useEffect(() => {
    const canvas = nodes.hueMarks;
    if (l === undefined || c === undefined || !stage || !canvas) return;
    return afterPaint(() => {
      drawHueMarks(canvas, l, c, stage);
      marked.current.l = l;
      marked.current.c = c;
      if (live.current) canvas.style.opacity = live.current.l === l && live.current.c === c ? "1" : "0";
    });
  }, [l, c, stage, nodes]);

  const stageSpan = <span ref={stageRef} data-palette={palette} data-pastel={pastel ? "" : undefined} hidden />;
  if (!stage || !p) return stageSpan;
  const hex = toHex(p);
  // Pastel: the palette's soft fill is what the app shows (as in the palette cards).
  const before = accent ?? (pastel ? stage.ownFill : stage.own);
  const apply = () => {
    clearTimeout(keyRest.current);
    onApply(toHex(live.current ?? p));
  };

  return (
    <div className="w-[584px]">
      {stageSpan}
      <header className="flex items-center gap-2 border-b border-hairline px-3.5 py-2.5">
        <PopoverTitle className="min-w-0 flex-1 truncate text-[13px]">
          <span className="font-medium text-foreground">{t.title}</span>
          <span className="text-muted-foreground"> · {t.on(paletteName)}</span>
        </PopoverTitle>
        {EyeDropper ? (
          <Button
            size="icon"
            variant="ghost"
            aria-label={t.eyedropper}
            title={t.eyedropper}
            onClick={() => {
              new EyeDropper()
                .open()
                .then(({ sRGBHex }) => {
                  if (isHexColor(sRGBHex)) pick(fromHex(sRGBHex.toLowerCase(), live.current?.h ?? p.h));
                })
                .catch(() => {});
            }}
          >
            <Pipette aria-hidden />
          </Button>
        ) : null}
        <span role="img" aria-label={t.compare} title={t.compare} className="flex h-8 w-14 shrink-0 overflow-hidden rounded-[7px] border border-hairline">
          <span className="flex-1" style={{ backgroundColor: before }} />
          <span ref={ref.after} className="flex-1" />
        </span>
      </header>
      <div className="flex gap-4 p-3.5">
        <div className="flex shrink-0 flex-col gap-2.5">
          <Plane refs={ref} label={t.plane} live={live} shown={shown} paint={paint} pick={pick} step={step} apply={apply} />
          <HueStrip refs={ref} label={t.hue} live={live} paint={paint} pick={pick} step={step} apply={apply} />
          <Legend />
        </div>
        <div className="flex min-w-0 flex-1 flex-col gap-3">
          <Verdict p={p} hex={hex} stage={stage} onSnap={pick} />
          <Preview previewRef={ref.preview} palette={palette} pastel={pastel} />
          <Harmonies p={p} stage={stage} onPick={(to) => pick(fromHex(to, p.h))} />
        </div>
      </div>
      <form
        className="flex items-center gap-2 border-t border-hairline px-3.5 py-2.5"
        onSubmit={(e: FormEvent) => {
          // Portalled, but React bubbles it to the accent card's own form.
          e.preventDefault();
          e.stopPropagation();
          apply();
        }}
      >
        <p className="flex min-w-0 flex-1 flex-wrap items-center gap-x-3 gap-y-1 text-[11px] text-faint">
          <span className="inline-flex items-center gap-1">
            <KeyCombo keys={["←", "→"]} /> {t.keys.chroma}
          </span>
          <span className="inline-flex items-center gap-1">
            <KeyCombo keys={["↑", "↓"]} /> {t.keys.light}
          </span>
          <span className="inline-flex items-center gap-1">
            <KeyCombo keys={["Shift"]} /> {t.keys.big}
          </span>
        </p>
        <input
          ref={ref.hex}
          data-studio-hex
          aria-label={t.hex}
          defaultValue={hex}
          maxLength={7}
          spellCheck={false}
          autoComplete="off"
          onChange={(e) => {
            const v = e.target.value.trim();
            const full = v.startsWith("#") ? v : `#${v}`;
            if (isHexColor(full)) pick(fromHex(full.toLowerCase(), live.current?.h ?? p.h));
          }}
          onBlur={(e) => {
            e.target.value = toHex(live.current ?? p);
          }}
          className="numeric h-8 w-[92px] min-w-0 rounded-lg border border-hairline bg-canvas px-3 text-[13px] text-foreground outline-none transition-[border-color] duration-150 select-text hover:border-hairline-strong focus-visible:border-brand focus-visible:ring-2 focus-visible:ring-ring/40"
        />
        <Button size="sm" variant="ghost" onClick={onCancel}>
          {t.cancel}
        </Button>
        <Button size="sm" variant="primary" type="submit">
          {t.apply}
        </Button>
      </form>
    </div>
  );
}

/** What the plane's two marks mean. */
function Legend() {
  const t = useT().settings.appearance.picker.legend;
  return (
    <p className="flex items-center gap-3 text-[11px] text-muted-foreground">
      <span className="inline-flex items-center gap-1.5">
        <span aria-hidden className="w-4 border-t border-dashed border-foreground" />
        {t.exact}
      </span>
      <span className="inline-flex items-center gap-1.5">
        <span aria-hidden className="bg-hatch size-3 rounded-[2px] border border-hairline" />
        {t.avoided}
      </span>
    </p>
  );
}

interface SliderProps {
  refs: NodeRefs;
  label: string;
  live: RefObject<Lch | null>;
  paint: (q: Lch) => void;
  pick: (q: Lch) => void;
  step: (q: Lch) => void;
  apply: () => void;
}

/**
 * Drag on a captured pointer: every move is kept, one per frame is painted,
 * and the pick becomes state when the pointer lets go (or is taken away).
 */
function useDrag(at: (x: number, y: number) => Lch | null, { live, paint, pick }: Pick<SliderProps, "live" | "paint" | "pick">) {
  const box = useRef<DOMRect | null>(null);
  const pending = useRef<[number, number] | null>(null);
  const frame = useRef(0);
  useEffect(() => () => cancelAnimationFrame(frame.current), []);
  const point = (e: PointerEvent<HTMLElement>): [number, number] => {
    const r = box.current ?? e.currentTarget.getBoundingClientRect();
    // The 1 px border lies outside the area the pick maps.
    return [clamp(e.clientX - r.left - 1, r.width - 2), clamp(e.clientY - r.top - 1, r.height - 2)];
  };
  const show = (x: number, y: number) => {
    const q = at(x, y);
    if (q) paint(q);
  };
  return {
    onPointerDown: (e: PointerEvent<HTMLElement>) => {
      if (e.button !== 0) return;
      // The press itself focuses the slider (no ring for a mouse), so the arrows go on from there.
      e.currentTarget.setPointerCapture(e.pointerId);
      box.current = e.currentTarget.getBoundingClientRect();
      show(...point(e));
    },
    onPointerMove: (e: PointerEvent<HTMLElement>) => {
      if (!e.currentTarget.hasPointerCapture(e.pointerId)) return;
      pending.current = point(e);
      if (frame.current) return;
      frame.current = requestAnimationFrame(() => {
        frame.current = 0;
        if (pending.current) show(...pending.current);
      });
    },
    onLostPointerCapture: () => {
      cancelAnimationFrame(frame.current);
      frame.current = 0;
      if (pending.current) show(...pending.current);
      pending.current = null;
      box.current = null;
      if (live.current) pick(live.current);
    },
  };
}

function Plane({ refs, label, live, shown, paint, pick, step, apply }: SliderProps & { shown: RefObject<{ h: number; edge: number }> }) {
  const drag = useDrag((x, y) => (live.current ? { l: lightAt(y), c: (x / W) * shown.current.edge, h: live.current.h } : null), { live, paint, pick });
  const onKeyDown = (e: KeyboardEvent) => {
    if (e.key === "Enter") return apply();
    const next = live.current && nudge(live.current, e.key, e.shiftKey, "plane", shown.current.edge);
    if (!next) return;
    e.preventDefault();
    step(next);
  };

  return (
    <div
      ref={refs.plane}
      role="slider"
      tabIndex={0}
      aria-label={label}
      aria-valuemin={Math.round(PLANE_L[1] * 100)}
      aria-valuemax={Math.round(PLANE_L[0] * 100)}
      onKeyDown={onKeyDown}
      {...drag}
      className="relative cursor-crosshair touch-none rounded-[9px] border border-hairline outline-none select-none focus-visible:ring-2 focus-visible:ring-ring focus-visible:ring-offset-2 focus-visible:ring-offset-popover"
      style={{ width: W + 2, height: PLANE_H + 2 }}
    >
      <div aria-hidden className="absolute inset-0 overflow-hidden rounded-sm">
        <div ref={refs.planeColour} className="absolute inset-0" style={{ background: PLANE_BACKGROUND }} />
        <canvas ref={refs.planeMarks} width={W} height={PLANE_H} className="absolute inset-0 opacity-0 transition-opacity duration-150" />
      </div>
      <span ref={refs.planeThumb} aria-hidden className="pointer-events-none absolute top-0 left-0 size-4 rounded-full border-2 border-white ring-1 ring-black/45" />
    </div>
  );
}

/** Each hue vivid; hatched where the pick's lightness and chroma would read as the warning or the error. */
function HueStrip({ refs, label, live, paint, pick, step, apply }: SliderProps) {
  const drag = useDrag((x) => (live.current ? { ...live.current, h: (x / W) * 359.9 } : null), { live, paint, pick });
  const onKeyDown = (e: KeyboardEvent) => {
    if (e.key === "Enter") return apply();
    const next = live.current && nudge(live.current, e.key, e.shiftKey, "hue", 0);
    if (!next) return;
    e.preventDefault();
    step(next);
  };
  return (
    <div
      ref={refs.hue}
      role="slider"
      tabIndex={0}
      aria-label={label}
      aria-valuemin={0}
      aria-valuemax={360}
      onKeyDown={onKeyDown}
      {...drag}
      className="relative cursor-ew-resize touch-none rounded-[7px] border border-hairline outline-none select-none focus-visible:ring-2 focus-visible:ring-ring focus-visible:ring-offset-2 focus-visible:ring-offset-popover"
      style={{ width: W + 2, height: HUE_H + 2 }}
    >
      <div aria-hidden className="absolute inset-0 overflow-hidden rounded-[6px]" style={{ backgroundImage: HUE_BACKGROUND }}>
        <canvas ref={refs.hueMarks} width={W} height={HUE_H} className="absolute inset-0 opacity-0 transition-opacity duration-150" />
      </div>
      <span
        ref={refs.hueThumb}
        aria-hidden
        className="pointer-events-none absolute top-[-3px] left-0 h-[22px] w-[6px] rounded-[3px] border-2 border-white ring-1 ring-black/45"
      />
    </div>
  );
}

type Rgb = [number, number, number];

/** The hatching's colours: the popover's own surface washes, its faint text lines; the edge of "as picked" is dotted in text. */
function markTones(el: HTMLElement): { wash: Rgb; line: Rgb; text: Rgb } {
  const s = getComputedStyle(el);
  const rgbOf = (name: string, fallback: Rgb): Rgb => {
    const hex = s.getPropertyValue(name).trim();
    return isHexColor(hex) ? ([1, 3, 5].map((i) => Number.parseInt(hex.slice(i, i + 2), 16)) as Rgb) : fallback;
  };
  return { wash: rgbOf("--popover", [17, 17, 20]), line: rgbOf("--text-faint", [133, 133, 143]), text: rgbOf("--text", [250, 250, 250]) };
}

/** A hatched pixel over the colour: washed, every 6th diagonal a line. */
function hatchAt(data: Uint8ClampedArray, o: number, x: number, y: number, { wash, line }: { wash: Rgb; line: Rgb }) {
  const on = (x + y) % 6 < 1.5;
  const [to, alpha] = on ? [line, 0.75] : [wash, 0.55];
  data[o] = to[0];
  data[o + 1] = to[1];
  data[o + 2] = to[2];
  data[o + 3] = Math.round(alpha * 255);
}

/** The plane's marks at one hue: hatching where the engine fights the palette, a dotted line where it stops painting as picked. */
function drawPlaneMarks(canvas: HTMLCanvasElement, h: number, edge: number, stage: Stage) {
  const ctx = canvas.getContext("2d");
  if (!ctx) return;
  const gx = Math.ceil(W / CELL) + 1;
  const gy = Math.ceil(PLANE_H / CELL) + 1;
  const field: Array<[number, number]> = [];
  for (let j = 0; j < gy; j++) for (let i = 0; i < gx; i++) field.push(margins({ l: lightAt(j * CELL), c: ((i * CELL) / W) * edge, h }, stage));
  const at = (x: number, y: number, k: 0 | 1) => {
    const i = Math.min(gx - 2, Math.floor(x / CELL));
    const j = Math.min(gy - 2, Math.floor(y / CELL));
    const fx = x / CELL - i;
    const fy = y / CELL - j;
    const v = (a: number, b: number) => field[(j + b) * gx + i + a]![k];
    return (v(0, 0) * (1 - fx) + v(1, 0) * fx) * (1 - fy) + (v(0, 1) * (1 - fx) + v(1, 1) * fx) * fy;
  };
  const tones = markTones(canvas);
  const img = ctx.createImageData(W, PLANE_H);
  const exactRow: boolean[] = [];
  for (let y = 0; y < PLANE_H; y++) {
    let leftExact: boolean | null = null;
    for (let x = 0; x < W; x++) {
      const o = (y * W + x) * 4;
      if (!inGamut({ l: lightAt(y), c: (x / W) * edge, h })) {
        leftExact = null;
        exactRow[x] = false;
        continue;
      }
      const exact = at(x, y, 1) >= 0;
      if (at(x, y, 0) < 0) hatchAt(img.data, o, x, y, tones);
      else if ((leftExact !== null && leftExact !== exact) || (y > 0 && exactRow[x] !== undefined && exactRow[x] !== exact)) {
        if ((x + y) % 4 < 2) {
          img.data.set(tones.text, o);
          img.data[o + 3] = 255;
        }
      }
      leftExact = exact;
      exactRow[x] = exact;
    }
  }
  ctx.putImageData(img, 0, 0);
}

/** The hue strip's marks: hatched where the pick's lightness and chroma at that hue would be avoided. */
function drawHueMarks(canvas: HTMLCanvasElement, l: number, c: number, stage: Stage) {
  const ctx = canvas.getContext("2d");
  if (!ctx) return;
  const bad: boolean[] = [];
  for (let x = 0; x <= W; x += 4) {
    const q = fitted({ l, c, h: (x / W) * 360 });
    bad[x / 4] = avoided(judge(toHex(q), stage, q.c).verdict);
  }
  const tones = markTones(canvas);
  const img = ctx.createImageData(W, HUE_H);
  for (let x = 0; x < W; x++) {
    if (!(bad[Math.round(x / 4)] ?? false)) continue;
    for (let y = 0; y < HUE_H; y++) hatchAt(img.data, (y * W + x) * 4, x, y, tones);
  }
  ctx.putImageData(img, 0, 0);
}

/** What the engine makes of the pick, in words and in the three ratios that decide it. */
function Verdict({ p, hex, stage, onSnap }: { p: Lch; hex: string; stage: Stage; onSnap: (p: Lch) => void }) {
  const t = useT().settings.appearance.picker;
  const j = judge(hex, stage, fitted(p).c);
  const warn = avoided(j.verdict);
  const Icon = warn ? TriangleAlert : j.verdict === "exact" ? Check : Info;
  const safe = warn ? nearestSafe(p, stage) : null;
  const ratios: Array<[string, number, number]> = [
    [t.ratios.label, j.label, 4.5],
    [t.ratios.ink, j.ink, stage.dark ? 3 : 4.5],
    [t.ratios.edge, j.edge, FAINT],
  ];
  return (
    <div className="flex flex-col gap-2">
      <div aria-live="polite" className={cn("flex items-start gap-2 text-[12px] leading-snug", warn ? "text-warning" : "text-muted-foreground")}>
        <Icon className="mt-px size-3.5 shrink-0" aria-hidden />
        <span className="min-w-0 flex-1">
          {j.verdict === "shifted" ? (
            <>
              {t.verdict.shifted} <Tone hex={j.colors.fill} label={t.fill} /> <Tone hex={j.colors.ink} label={t.ink} />
            </>
          ) : (
            t.verdict[j.verdict]
          )}
          {safe ? (
            <button
              type="button"
              onClick={() => onSnap(safe)}
              className="mt-1 flex items-center gap-1.5 rounded-[5px] text-[12px] font-medium text-foreground outline-none hover:underline focus-visible:ring-2 focus-visible:ring-ring"
            >
              <span className="size-2.5 rounded-[3px] border border-hairline" style={{ backgroundColor: toHex(safe) }} />
              {t.snap}
              <span className="numeric text-[11px] text-muted-foreground">{toHex(safe)}</span>
            </button>
          ) : null}
        </span>
      </div>
      <dl className="grid grid-cols-3 gap-1.5">
        {ratios.map(([name, value, min]) => (
          <div key={name} className="flex flex-col rounded-[7px] border border-hairline px-2 py-1">
            <dt className="text-[11px] text-muted-foreground">{name}</dt>
            <dd className={cn("numeric text-[13px]", value < min ? "text-warning" : "text-foreground")}>{value.toFixed(1)}:1</dd>
          </div>
        ))}
      </dl>
    </div>
  );
}

function Tone({ hex, label }: { hex: string; label: string }) {
  return (
    <span className="inline-flex items-center gap-1 align-middle whitespace-nowrap">
      <span className="size-2.5 rounded-[3px] border border-hairline" style={{ backgroundColor: hex }} />
      <span className="text-[11px]">{label}</span>
      <span className="numeric text-[11px] text-foreground">{hex}</span>
    </span>
  );
}

/** The app's controls on the card's palette (pastel too), in the engine's colours (`accentOverrides`): `paint` writes them. */
function Preview({ previewRef, palette, pastel }: { previewRef: (el: HTMLDivElement | null) => void; palette: DarkPalette | LightPalette; pastel: boolean }) {
  const t = useT().settings.appearance.picker.preview;
  return (
    // `data-repainting`: no colour transitions, it follows the drag frame by frame.
    <div
      ref={previewRef}
      data-palette={palette}
      data-pastel={pastel ? "" : undefined}
      data-repainting=""
      inert
      aria-hidden
      className="card-edge flex flex-col gap-2.5 rounded-[10px] border border-card-border bg-surface p-2.5"
    >
      <div className="flex items-center gap-2.5">
        <Button size="sm" variant="primary">
          {t.button}
        </Button>
        <Switch checked onCheckedChange={() => {}} />
        <span className="ml-auto text-[13px] font-medium text-brand">{t.link}</span>
      </div>
      <div className="flex items-end gap-3 border-b border-hairline text-[12px] font-medium">
        <span className="-mb-px border-b-2 border-brand pb-1.5 text-foreground">{t.tabOn}</span>
        <span className="-mb-px border-b-2 border-transparent pb-1.5 text-muted-foreground">{t.tabOff}</span>
      </div>
      <div className="flex items-center gap-2.5">
        <ProgressBar value={0.62} label={t.progress} className="flex-1" />
        <span className="numeric text-[11px] text-muted-foreground">62%</span>
      </div>
    </div>
  );
}

/** Hue turns of the pick, each moved to a tone the engine paints well (a few ms: once per settled pick). */
function Harmonies({ p, stage, onPick }: { p: Lch; stage: Stage; onPick: (hex: string) => void }) {
  const t = useT().settings.appearance.picker;
  const swatches = [{ key: "own", hex: stage.own, name: t.own }, ...harmonies(p, stage).map((h) => ({ key: String(h.turn), hex: h.hex, name: t.turn(h.turn) }))];
  return (
    <div className="flex flex-col gap-1.5">
      <span className="text-[11px] text-muted-foreground">{t.harmonies}</span>
      <div className="flex items-center gap-1.5">
        {swatches.map((s, i) => (
          <button
            key={s.key}
            type="button"
            title={`${s.name} · ${s.hex}`}
            aria-label={`${s.name} ${s.hex}`}
            onClick={() => onPick(s.hex)}
            style={{ backgroundColor: s.hex }}
            className={cn(
              "size-6 rounded-full border border-hairline outline-none focus-visible:ring-2 focus-visible:ring-ring focus-visible:ring-offset-2 focus-visible:ring-offset-popover",
              i === 0 && "mr-1.5",
            )}
          />
        ))}
      </div>
    </div>
  );
}
