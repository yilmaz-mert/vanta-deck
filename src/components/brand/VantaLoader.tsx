import { useId, useState } from "react";
import { brushGeometry, guideOffset } from "@/lib/brush";
import { useMotionGate } from "@/lib/motion";
import { cn } from "@/lib/utils";

/**
 * Vanta Deck's loader: the logo, really painted. The tapered stroke sits under
 * an SVG mask whose centre-line guide opens with `stroke-dashoffset`; then the
 * ink dot seeps through the paper from its centre outwards, and the stroke is
 * wiped in the direction it was drawn. `done` turns the mark into a tick: the
 * ring closes, the dot runs to where the tick starts. Hidden window: paused;
 * reduced motion: the resting logo, or the finished tick. See `.vl-*` in
 * `index.css`.
 */
export interface VantaLoaderProps {
  /** Rendered size in px; the geometry is tuned per size. */
  size?: number;
  /** 0..1 paints the stroke up to that share (the dot lands at 1). Omit for the looping stroke. */
  value?: number | null;
  /** It went well: the mark becomes a tick. Never for a failure or a cancelled job. */
  done?: boolean;
  /** `mono`: the stroke takes the text's colour (inside buttons); on a filled button the dot does too. */
  tone?: "brand" | "mono";
  /** Accessible name; without it the loader is decorative. */
  label?: string;
  className?: string;
}

/** Below this the soft rim of the seeping dot is not worth a gradient. */
const RIM_FROM = 18;

export function VantaLoader({ size = 16, value, done = false, tone = "brand", label, className }: VantaLoaderProps) {
  const g = brushGeometry(size);
  const id = `vl${useId().replace(/[^a-zA-Z0-9_-]/g, "")}`;
  const { reducedMotion } = useMotionGate();
  // Mounted as done: it turns into the tick from the whole logo, not from a loop that never ran.
  const [bornDone] = useState(done);

  const determinate = value !== undefined && value !== null;
  const progress = determinate ? Math.min(1, Math.max(0, value)) : 0;
  const looping = !reducedMotion && !determinate && !(bornDone && done);
  const masked = looping || determinate;
  const mono = tone === "mono";
  const stroke = mono ? "var(--ink-text)" : "var(--ink-stroke)";
  const dot = mono ? "var(--ink-text-dot)" : "var(--ink-dot)";
  const rim = looping && size >= RIM_FROM;
  const s = g.size;
  const maskPad = s * 0.12;
  const soft = size <= 28;

  return (
    <svg
      width={size}
      height={size}
      viewBox={`0 0 ${s} ${s}`}
      role={label ? "img" : undefined}
      aria-label={label}
      aria-hidden={label ? undefined : true}
      className={cn("shrink-0 overflow-visible", looping && "vl-anim", determinate && "vl-det", done && "vl-done", className)}
    >
      {masked || soft ? (
        <defs>
          {soft ? (
            <filter id={`${id}-aa`} filterUnits="userSpaceOnUse" x={-4} y={-4} width={s + 8} height={s + 8}>
              <feGaussianBlur stdDeviation={0.2} />
            </filter>
          ) : null}
          {masked ? (
            <mask id={`${id}-m`} maskUnits="userSpaceOnUse" x={-maskPad} y={-maskPad} width={s + maskPad * 2} height={s + maskPad * 2}>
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
          {masked && rim ? (
            <radialGradient id={`${id}-r`}>
              <stop offset="0.3" style={{ stopColor: dot }} />
              <stop offset="1" style={{ stopColor: dot, stopOpacity: 0 }} />
            </radialGradient>
          ) : null}
        </defs>
      ) : null}
      <g filter={soft ? `url(#${id}-aa)` : undefined}>
        {determinate && !done ? <path d={g.body} style={{ fill: "var(--hairline-strong)" }} /> : null}
        <g className="vl-stroke" mask={masked ? `url(#${id}-m)` : undefined}>
          <path d={g.body} style={{ fill: stroke }} />
        </g>
        {/* Its own origin at the dot's centre: it grows about (0, 0), never drifts. */}
        <g transform={`translate(${g.dotPoint[0]} ${g.dotPoint[1]})`}>
          <g className="vl-travel" style={done ? { transform: `translate(${0.3 * s - g.dotPoint[0]}px, ${0.51 * s - g.dotPoint[1]}px) scale(0.34)` } : undefined}>
            <g className="vl-seep" data-on={determinate && progress >= 1 ? "" : undefined}>
              {rim ? <circle className="vl-rim" r={g.dot * 1.25} fill={`url(#${id}-r)`} /> : null}
              <circle className="vl-dot" r={g.dot} style={{ fill: dot }} />
            </g>
          </g>
        </g>
        {done ? <Tick size={s} color={mono ? "currentColor" : stroke} /> : null}
      </g>
    </svg>
  );
}

/** The closed ring and the tick, in the ink of the stroke: what is done has no colour of its own. */
function Tick({ size, color }: { size: number; color: string }) {
  const c = size / 2;
  const r = size * 0.4;
  return (
    <g fill="none" strokeLinecap="round" strokeLinejoin="round" style={{ stroke: color }}>
      <circle className="vl-disc" cx={c} cy={c} r={r} stroke="none" style={{ fill: color }} />
      {/* Counter-clockwise from 12, as the brush went. */}
      <path className="vl-ring" pathLength={1} strokeWidth={Math.max(1.6, size * 0.088)} d={`M${c} ${c - r}A${r} ${r} 0 0 0 ${c} ${c + r}A${r} ${r} 0 0 0 ${c} ${c - r}`} />
      <path className="vl-tick" pathLength={1} strokeWidth={Math.max(1.85, size * 0.105)} d={`M${size * 0.3} ${size * 0.51}L${size * 0.44} ${size * 0.65}L${size * 0.71} ${size * 0.37}`} />
    </g>
  );
}
