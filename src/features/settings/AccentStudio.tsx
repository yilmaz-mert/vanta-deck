/**
 * The accent picker's panel ("Üç şerit"): the app's filled button and a link
 * in the pick's colours, and below them sliders for hue, colourfulness and
 * (dark only) lightness. Every slider's track shows the button the engine
 * would paint at each of its points (`colorsOn`: `accentColors` on a dark
 * palette, `pastelColors` on a light one), so the result is what is seen. A
 * light palette is pastel and its pastel ignores lightness: no slider for it.
 *
 * Dragging renders nothing in React. The pointer is captured, its moves are
 * folded into one per frame, and that frame writes the thumbs, the other
 * tracks, the preview's colours and the hex straight into the page (`paint`).
 * The pick becomes state on release (arrows: once they rest); only then does
 * the warning line follow, and only when the engine would have to fight the
 * palette.
 */
import { type FormEvent, type KeyboardEvent, type PointerEvent, useEffect, useLayoutEffect, useRef, useState } from "react";
import { useT } from "@/i18n";
import { colorsOn, fromHex, judge, nearestSafe, type Pick, PICK_L, pickHex, pickOf, type Stage, stageOf, toHex, type Verdict } from "@/lib/accent-space";
import { accentOverrides, isHexColor } from "@/lib/palette";
import type { DarkPalette, LightPalette } from "@/lib/tauri";
import { Button } from "@/components/ui/button";
import { PopoverTitle } from "@/components/ui/popover";

/** A track's width, px. */
const W = 292;
/** Arrows: the pick becomes state once the keys have rested this long. */
const KEY_REST = 160;

type Axis = "h" | "s" | "l";

/** Each slider as 0–1 of its track: where the pick sits, and the pick at a point. */
const AXES: Record<Axis, { of: (q: Pick) => number; at: (x: number) => number; value: (q: Pick) => string; step: number }> = {
  h: { of: (q) => q.h / 360, at: (x) => Math.min(359.9, x * 360), value: (q) => `${Math.round(q.h)}°`, step: 1 / 360 },
  s: { of: (q) => q.s, at: (x) => x, value: (q) => `%${Math.round(q.s * 100)}`, step: 0.01 },
  l: {
    of: (q) => (q.l - PICK_L[0]) / (PICK_L[1] - PICK_L[0]),
    at: (x) => PICK_L[0] + x * (PICK_L[1] - PICK_L[0]),
    value: (q) => `%${Math.round(q.l * 100)}`,
    step: 0.01,
  },
};

/** The card's palette as the panel sees it, read once. */
type Staged = Stage & { ownFill: string; download: string };

function readStage(el: HTMLElement, dark: boolean): Staged {
  const s = getComputedStyle(el);
  const token = (name: string) => s.getPropertyValue(name).trim();
  return {
    ...stageOf({
      surfaces: ["--canvas", "--surface", "--elevated"].map(token).filter(isHexColor),
      dark,
      warning: token("--warning"),
      destructive: token("--destructive"),
      own: token("--brand"),
    }),
    ownFill: token("--brand-strong"),
    download: token("--work-download"),
  };
}

/** A track: the engine's fill at evenly spaced points of one axis, the others held. */
function track(axis: Axis, q: Pick, stage: Staged): string {
  const n = axis === "h" ? 24 : 12;
  const stops = Array.from({ length: n + 1 }, (_, i) => {
    const x = i / n;
    const at = { ...q, [axis]: AXES[axis].at(x), hex: undefined };
    return `${colorsOn(pickHex(at, stage.dark), stage).fill} ${(x * 100).toFixed(1)}%`;
  });
  return `linear-gradient(to right, ${stops.join(", ")})`;
}

/** -1, +1 or 0 for an arrow key. */
const arrow = (key: string) => (key === "ArrowRight" || key === "ArrowUp" ? 1 : key === "ArrowLeft" || key === "ArrowDown" ? -1 : 0);

/**
 * Drag on a captured pointer: moves are folded into one per frame, `move`
 * gets the pointer as 0–1 of the track, `end` runs on release.
 */
function useFrameDrag(move: (x: number) => void, end: () => void) {
  const box = useRef<DOMRect | null>(null);
  const pending = useRef<number | null>(null);
  const frame = useRef(0);
  const handlers = useRef({ move, end });
  handlers.current = { move, end };
  useEffect(() => () => cancelAnimationFrame(frame.current), []);
  const at = (e: PointerEvent<HTMLElement>, r: DOMRect) => Math.min(1, Math.max(0, (e.clientX - r.left) / r.width));
  return {
    onPointerDown: (e: PointerEvent<HTMLElement>) => {
      if (e.button !== 0) return;
      e.currentTarget.setPointerCapture(e.pointerId);
      box.current = e.currentTarget.getBoundingClientRect();
      handlers.current.move(at(e, box.current));
    },
    onPointerMove: (e: PointerEvent<HTMLElement>) => {
      if (!box.current || !e.currentTarget.hasPointerCapture(e.pointerId)) return;
      pending.current = at(e, box.current);
      if (frame.current) return;
      frame.current = requestAnimationFrame(() => {
        frame.current = 0;
        if (pending.current !== null) handlers.current.move(pending.current);
      });
    },
    onLostPointerCapture: () => {
      cancelAnimationFrame(frame.current);
      frame.current = 0;
      if (pending.current !== null) handlers.current.move(pending.current);
      pending.current = null;
      box.current = null;
      handlers.current.end();
    },
  };
}

interface Rail {
  root: HTMLDivElement | null;
  bar: HTMLSpanElement | null;
  thumb: HTMLSpanElement | null;
  value: HTMLSpanElement | null;
}

const rail = (): Rail => ({ root: null, bar: null, thumb: null, value: null });

export function AccentStudio({
  theme,
  palette,
  paletteName,
  accent,
  onApply,
  onCancel,
}: {
  theme: "dark" | "light";
  palette: DarkPalette | LightPalette;
  paletteName: string;
  accent: string | null;
  onApply: (hex: string) => void;
  onCancel: () => void;
}) {
  const t = useT().settings.appearance.picker;
  const dark = theme === "dark";
  const axes: Axis[] = dark ? ["h", "s", "l"] : ["h", "s"];
  const label: Record<Axis, string> = { h: t.hue, s: t.chroma, l: t.light };
  const stageRef = useRef<HTMLSpanElement>(null);
  const [stage, setStage] = useState<Staged | null>(null);
  /** The pick as state: what the warning line is about. */
  const [p, setP] = useState<Pick | null>(null);
  /** The pick on screen: ahead of `p` while a drag or the arrows run. */
  const live = useRef<Pick | null>(null);
  const keyRest = useRef(0);
  const [nodes] = useState(() => ({
    rails: { h: rail(), s: rail(), l: rail() } as Record<Axis, Rail>,
    preview: null as HTMLDivElement | null,
    after: null as HTMLSpanElement | null,
    hex: null as HTMLInputElement | null,
  }));

  useLayoutEffect(() => {
    if (!stageRef.current) return;
    const s = readStage(stageRef.current, dark);
    setStage(s);
    setP((now) => now ?? pickOf(accent ?? s.own, dark));
  }, [dark, palette, accent]);

  useEffect(() => () => clearTimeout(keyRest.current), []);

  /** Writes the pick into the page; no React. `moving`: the slider under the pointer, whose own track stays. */
  const paint = (q: Pick, moving?: Axis) => {
    const was = live.current;
    live.current = q;
    if (!stage) return;
    const hex = pickHex(q, dark);
    const fill = colorsOn(hex, stage).fill;
    for (const axis of axes) {
      const r = nodes.rails[axis];
      const x = Math.min(1, Math.max(0, AXES[axis].of(q)));
      if (r.thumb) {
        r.thumb.style.transform = `translateX(${x * W - 8}px)`;
        r.thumb.style.backgroundColor = fill;
      }
      if (r.value) r.value.textContent = AXES[axis].value(q);
      r.root?.setAttribute("aria-valuenow", String(Math.round(x * 100)));
      r.root?.setAttribute("aria-valuetext", AXES[axis].value(q));
      // A track changes only when another slider moved.
      const changed = !was || axes.some((other) => other !== axis && was[other] !== q[other]);
      if (r.bar && axis !== moving && changed) r.bar.style.backgroundImage = track(axis, q, stage);
    }
    // As `paintAccent` would, without reading the page back: the palette was read once (`readStage`).
    if (nodes.preview) {
      for (const [name, value] of Object.entries(accentOverrides(hex, stage.surfaces, stage.download, dark))) {
        if (value) nodes.preview.style.setProperty(name, value);
        else nodes.preview.style.removeProperty(name);
      }
    }
    if (nodes.after) nodes.after.style.backgroundColor = fill;
    if (nodes.hex && document.activeElement !== nodes.hex) nodes.hex.value = hex;
  };

  useLayoutEffect(() => {
    if (p && stage) {
      live.current = null;
      paint(p);
    }
  }, [p, stage]);

  const commit = (q: Pick) => {
    clearTimeout(keyRest.current);
    setP(q);
  };
  const end = () => {
    if (live.current) commit(live.current);
  };
  const drags = {
    h: useFrameDrag((x) => live.current && paint({ ...live.current, h: AXES.h.at(x), hex: undefined }, "h"), end),
    s: useFrameDrag((x) => live.current && paint({ ...live.current, s: AXES.s.at(x), hex: undefined }, "s"), end),
    l: useFrameDrag((x) => live.current && paint({ ...live.current, l: AXES.l.at(x), hex: undefined }, "l"), end),
  };

  const stageSpan = <span ref={stageRef} data-palette={palette} hidden />;
  if (!stage || !p) return stageSpan;
  const hex = pickHex(p, dark);
  const apply = () => {
    clearTimeout(keyRest.current);
    onApply(pickHex(live.current ?? p, dark));
  };
  const before = accent ? colorsOn(accent, stage).fill : stage.ownFill;

  const onKey = (axis: Axis) => (e: KeyboardEvent) => {
    if (e.key === "Enter") return apply();
    const sign = arrow(e.key);
    const q = live.current;
    if (!sign || !q) return;
    e.preventDefault();
    const x = Math.min(1, Math.max(0, AXES[axis].of(q) + sign * AXES[axis].step * (e.shiftKey ? 10 : 1)));
    const next = { ...q, hex: undefined, [axis]: axis === "h" ? (q.h + sign * (e.shiftKey ? 10 : 1) + 360) % 360 : AXES[axis].at(x) };
    paint(next);
    clearTimeout(keyRest.current);
    keyRest.current = window.setTimeout(() => setP(next), KEY_REST);
  };

  return (
    <div className="w-[320px]">
      {stageSpan}
      <header className="flex items-center gap-3 border-b border-hairline px-3.5 py-2.5">
        <PopoverTitle className="min-w-0 flex-1 truncate text-[13px]">
          <span className="font-medium text-foreground">{t.title}</span>
          <span className="text-muted-foreground"> · {paletteName}</span>
        </PopoverTitle>
        <span role="img" aria-label={t.compare} title={t.compare} className="flex h-6 w-11 shrink-0 overflow-hidden rounded-[6px] border border-hairline">
          <span className="flex-1" style={{ backgroundColor: before }} />
          <span ref={(el) => void (nodes.after = el)} className="flex-1" />
        </span>
      </header>
      <div className="flex flex-col gap-3.5 p-3.5">
        {/* `data-repainting`: no colour transitions, it follows the drag frame by frame. */}
        <div
          ref={(el) => void (nodes.preview = el)}
          data-palette={palette}
          data-repainting=""
          inert
          aria-hidden
          className="card-edge flex items-center gap-3 rounded-[10px] border border-card-border bg-surface px-2.5 py-2"
        >
          <Button size="sm" variant="primary">
            {t.preview.button}
          </Button>
          <span className="text-[13px] font-medium text-brand">{t.preview.link}</span>
        </div>
        {axes.map((axis) => {
          const r = nodes.rails[axis];
          return (
            <div key={axis} className="flex flex-col gap-1.5">
              <div className="flex items-center justify-between">
                <span className="text-[12px] text-muted-foreground">{label[axis]}</span>
                <span ref={(el) => void (r.value = el)} className="numeric text-[11px] text-muted-foreground" />
              </div>
              <div
                ref={(el) => void (r.root = el)}
                role="slider"
                tabIndex={0}
                aria-label={label[axis]}
                aria-valuemin={0}
                aria-valuemax={100}
                onKeyDown={onKey(axis)}
                {...drags[axis]}
                className="relative flex h-4 cursor-ew-resize touch-none items-center rounded-[6px] outline-none select-none focus-visible:ring-2 focus-visible:ring-ring focus-visible:ring-offset-2 focus-visible:ring-offset-popover"
                style={{ width: W }}
              >
                <span ref={(el) => void (r.bar = el)} aria-hidden className="h-3 w-full rounded-[6px] border border-hairline" />
                <span
                  ref={(el) => void (r.thumb = el)}
                  aria-hidden
                  className="pointer-events-none absolute top-0 left-0 size-4 rounded-full border-2 border-white ring-1 ring-black/45"
                />
              </div>
            </div>
          );
        })}
        <Trouble hex={hex} stage={stage} onSnap={(to) => commit(pickOf(to, dark))} />
      </div>
      <form
        className="flex items-center gap-2 border-t border-hairline px-3.5 py-2.5"
        onSubmit={(e: FormEvent) => {
          // The accent card has a form of its own around the popover's anchor.
          e.preventDefault();
          e.stopPropagation();
          apply();
        }}
      >
        <input
          ref={(el) => void (nodes.hex = el)}
          aria-label={t.hex}
          defaultValue={hex}
          maxLength={7}
          spellCheck={false}
          autoComplete="off"
          onChange={(e) => {
            const v = e.target.value.trim();
            const full = (v.startsWith("#") ? v : `#${v}`).toLowerCase();
            if (isHexColor(full)) commit(pickOf(full, dark));
          }}
          onBlur={(e) => void (e.target.value = pickHex(live.current ?? p, dark))}
          className="numeric h-8 w-[92px] min-w-0 rounded-lg border border-hairline bg-canvas px-3 text-[13px] text-foreground outline-none transition-[border-color] duration-150 select-text hover:border-hairline-strong focus-visible:border-brand focus-visible:ring-2 focus-visible:ring-ring/40"
        />
        <span className="flex-1" />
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

/** One line, only when the engine would have to fight the palette; offers the nearest good tone. */
function Trouble({ hex, stage, onSnap }: { hex: string; stage: Staged; onSnap: (hex: string) => void }) {
  const t = useT().settings.appearance.picker;
  const verdict: Verdict = judge(hex, stage).verdict;
  if (verdict !== "faint" && verdict !== "warning" && verdict !== "danger") return null;
  const near = nearestSafe(fromHex(hex), stage);
  const safe = near ? toHex(near) : null;
  return (
    <p aria-live="polite" className="flex items-center gap-2 text-[12px] text-warning">
      <span className="min-w-0 flex-1 truncate">{t.trouble[verdict]}</span>
      {safe ? (
        <button
          type="button"
          onClick={() => onSnap(safe)}
          className="flex shrink-0 items-center gap-1.5 rounded-[5px] font-medium text-foreground outline-none hover:underline focus-visible:ring-2 focus-visible:ring-ring"
        >
          <span className="size-2.5 rounded-[3px] border border-hairline" style={{ backgroundColor: colorsOn(safe, stage).fill }} />
          {t.snap}
        </button>
      ) : null}
    </p>
  );
}
