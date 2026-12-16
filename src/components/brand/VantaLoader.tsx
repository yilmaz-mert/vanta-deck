import { useEffect, useId, useRef } from "react";
import { brushGeometry, GUIDE_HIDDEN, guideOffset, MINI_MAX } from "@/lib/brush";
import { useMotionGate } from "@/lib/motion";
import { cn } from "@/lib/utils";

/**
 * Vanta Deck's loader: the logo's brush stroke, really drawn. A tapered body
 * (12 o'clock → counter-clockwise → lift-off near 1:30) sits under an SVG
 * mask whose centre-line guide opens with `stroke-dashoffset`, so the stroke
 * is painted from nothing; the brush then lifts and drops the logo's dot,
 * breathes, and the stroke is wiped in the same direction. ≤ 16 px keeps
 * the stroke + dot signature, a little bolder and with a flat dot. Hidden window or reduced motion: no animation at all (the
 * resting logo pose). See `.vl-*` in `index.css`.
 */
export interface VantaLoaderProps {
  /** Rendered size in px; the geometry is tuned per size. */
  size?: number;
  /** 0..1 paints the stroke up to that share (the dot lands at 1). Omit for the looping stroke. */
  value?: number | null;
  /** Paused / done: the stroke completes, drops its dot and rests in the logo pose. */
  settled?: boolean;
  /** `mono` paints in `currentColor` (inside filled buttons, on tinted chips). */
  tone?: "brand" | "mono";
  /** Accessible name; without it the loader is decorative. */
  label?: string;
  className?: string;
}

const PARTS = ".vl-guide, .vl-ink, .vl-dot";
/** The dot's press (`vl-dot` in index.css): 0 → 0.55 → 1.12 → 1, ease-in-out. */
const PRESS_EASE = "cubic-bezier(0.45, 0, 0.55, 1)";
const PRESS: Keyframe[] = [
  { opacity: 0, transform: "scale(0)", easing: PRESS_EASE },
  { opacity: 0.75, transform: "scale(0.55)", offset: 0.3, easing: PRESS_EASE },
  { opacity: 1, transform: "scale(1.12)", offset: 0.7, easing: PRESS_EASE },
  { opacity: 1, transform: "scale(1)" },
];
/** Resuming continues from the wipe (80 % of the cycle) instead of snapping to an empty canvas. */
const RESUME_DELAY = "calc(var(--vl-duration, 1.8s) * -0.8)";

function settle(svg: SVGSVGElement): void {
  const visible = svg.getClientRects().length > 0;
  let drawMs = 0;
  let redraw = false;
  for (const el of svg.querySelectorAll<SVGElement>(PARTS)) {
    if (el.style.animationName === "none") continue;
    const cs = getComputedStyle(el);
    const transform = cs.transform;
    const opacity = cs.opacity;
    const offset = Number.parseFloat(cs.strokeDashoffset) || 0;
    el.style.animationName = "none";
    if (!visible) continue;
    if (el.classList.contains("vl-guide")) {
      // Stopped while wiping: paint the stroke again, then rest.
      redraw = offset < 0;
      const from = redraw ? GUIDE_HIDDEN : offset;
      drawMs = 220 + from * 1000;
      el.animate([{ strokeDashoffset: `${from}px` }, { strokeDashoffset: "0px" }], {
        duration: drawMs,
        easing: "cubic-bezier(0.45, 0.05, 0.35, 1)",
      });
    } else if (el.classList.contains("vl-dot")) {
      // Already on the canvas: just settle. Otherwise the brush presses it in (see `vl-dot` in index.css).
      const shown = !redraw && Number.parseFloat(opacity) >= 0.95;
      const frames: Keyframe[] = shown
        ? [{ opacity, transform }, { opacity: 1, transform: "none" }]
        : redraw
          ? PRESS
          : [
              { opacity, transform, easing: PRESS_EASE },
              { opacity: 1, transform: "scale(1.12)", offset: 0.6, easing: PRESS_EASE },
              { opacity: 1, transform: "scale(1)" },
            ];
      el.animate(frames, {
        duration: shown ? 300 : 360,
        delay: Math.max(0, drawMs - 80),
        fill: "backwards",
        easing: shown ? PRESS_EASE : "linear",
      });
    } else {
      el.animate([{ transform }, { transform: "none" }], { duration: 300, easing: "cubic-bezier(0.2, 0.7, 0.2, 1)" });
    }
  }
}

function resume(svg: SVGSVGElement): void {
  for (const el of svg.querySelectorAll<SVGElement>(PARTS)) {
    for (const running of el.getAnimations()) if (!(running instanceof CSSAnimation)) running.cancel();
    if (el.style.animationName === "none") {
      el.style.animationName = "";
      el.style.animationDelay = RESUME_DELAY;
    }
  }
}

export function VantaLoader({ size = 16, value, settled = false, tone = "brand", label, className }: VantaLoaderProps) {
  const g = brushGeometry(size);
  const id = `vl${useId().replace(/[^a-zA-Z0-9_-]/g, "")}`;
  const { canAnimate } = useMotionGate();
  const ref = useRef<SVGSVGElement>(null);

  const determinate = value !== undefined && value !== null;
  const progress = determinate ? Math.min(1, Math.max(0, value)) : 0;
  const looping = canAnimate && !determinate;
  const masked = looping || determinate;
  const mono = tone === "mono";
  const fill = mono ? "currentColor" : `url(#${id}-g)`;
  const shaded = !mono && g.size > MINI_MAX;

  useEffect(() => {
    const svg = ref.current;
    if (!svg || !looping) return;
    if (settled) settle(svg);
    else resume(svg);
  }, [looping, settled]);

  const rimOuter = g.radius + g.head / 2 + 0.5;
  // The stroke gradient's colour where the dot sits (a userSpaceOnUse gradient would shift inside the dot's own group).
  const brandShare = Math.round(Math.min(1, Math.max(0, (g.dotPoint[0] - (g.c - g.radius)) / (2 * g.radius))) * 100);
  const flatDot = `color-mix(in srgb, var(--brand) ${brandShare}%, var(--brand-alt))`;
  return (
    <svg
      ref={ref}
      width={size}
      height={size}
      viewBox={`0 0 ${g.size} ${g.size}`}
      role={label ? "img" : undefined}
      aria-label={label}
      aria-hidden={label ? undefined : true}
      className={cn("shrink-0 overflow-visible", looping && "vl-anim", determinate && "vl-det", className)}
    >
      <defs>
        {mono ? null : (
          <>
            {/* Cyan on the left, accent on the right — like the app icon. */}
            <linearGradient id={`${id}-g`} gradientUnits="userSpaceOnUse" x1={g.c - g.radius} y1={g.c} x2={g.c + g.radius} y2={g.c}>
              <stop offset="0" style={{ stopColor: "var(--brand-alt)" }} />
              <stop offset="1" style={{ stopColor: "var(--brand)" }} />
            </linearGradient>
            {/* A faint tube: shading fades back to 0 at both rims so it never fringes anti-aliased edge pixels. */}
            <radialGradient id={`${id}-s`} gradientUnits="userSpaceOnUse" cx={g.c} cy={g.c} r={rimOuter}>
              <stop offset={Math.max(0, (g.radius - g.head / 2) / rimOuter)} style={{ stopColor: "#000", stopOpacity: 0 }} />
              <stop offset={Math.max(0, (g.radius - g.head * 0.34) / rimOuter)} style={{ stopColor: "#000", stopOpacity: 0.14 }} />
              <stop offset={g.radius / rimOuter} style={{ stopColor: "#000", stopOpacity: 0 }} />
              <stop offset={Math.min(0.96, (g.radius + g.head * 0.28) / rimOuter)} style={{ stopColor: "#fff", stopOpacity: 0.14 }} />
              <stop offset="1" style={{ stopColor: "#fff", stopOpacity: 0 }} />
            </radialGradient>
            {/* The dot is a small sphere, lit from the top left. */}
            <radialGradient id={`${id}-d`} cx="0.36" cy="0.32" r="0.72">
              <stop offset="0" style={{ stopColor: "color-mix(in srgb, var(--brand-alt) 40%, white)" }} />
              <stop offset="0.55" style={{ stopColor: "color-mix(in srgb, var(--brand-alt) 55%, var(--brand))" }} />
              <stop offset="1" style={{ stopColor: "color-mix(in srgb, var(--brand) 78%, black)" }} />
            </radialGradient>
          </>
        )}
        {masked ? (
          <mask id={`${id}-m`} maskUnits="userSpaceOnUse" x={-4} y={-4} width={g.size + 8} height={g.size + 8}>
            <path
              className="vl-guide"
              d={g.guide}
              pathLength={1}
              fill="none"
              stroke="#fff"
              strokeWidth={g.guideWidth}
              strokeLinecap="round"
              style={determinate ? { strokeDashoffset: guideOffset(g, progress) } : undefined}
            />
          </mask>
        ) : null}
      </defs>
      {determinate ? <path d={g.body} style={{ fill: "var(--hairline-strong)" }} /> : null}
      <g mask={masked ? `url(#${id}-m)` : undefined}>
        <path d={g.body} fill={fill} />
        {shaded ? <path d={g.body} fill={`url(#${id}-s)`} /> : null}
        {looping ? <circle className="vl-ink" cx={g.headPoint[0]} cy={g.headPoint[1]} r={g.head / 2} fill={fill} /> : null}
      </g>
      {g.dot > 0 ? (
        // Its own local origin at the dot's centre: the press scales about (0, 0), never drifts.
        <g transform={`translate(${g.dotPoint[0]} ${g.dotPoint[1]})`}>
          <circle
            className="vl-dot"
            data-on={determinate && progress >= 1 ? "" : undefined}
            r={g.dot}
            fill={mono ? "currentColor" : shaded ? `url(#${id}-d)` : undefined}
            style={mono || shaded ? undefined : { fill: flatDot }}
          />
        </g>
      ) : null}
    </svg>
  );
}
