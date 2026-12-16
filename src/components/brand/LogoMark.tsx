import { brushGeometry } from "@/lib/brush";
import { cn } from "@/lib/utils";

/**
 * Vanta Deck's mark, drawn for its size: the brush stroke and the ink dot in
 * the two ink tones (`--ink-stroke`, `--ink-dot`). `live`: something is going
 * on in the background, and the dot breathes very lightly (`.ink-live`, paused
 * with the window).
 */
export function LogoMark({ size = 24, live = false, className }: { size?: number; live?: boolean; className?: string }) {
  const g = brushGeometry(size);
  return (
    <svg aria-hidden shapeRendering="geometricPrecision" width={size} height={size} viewBox={`0 0 ${g.size} ${g.size}`} className={cn("shrink-0 overflow-visible", className)}>
      <path d={g.body} style={{ fill: "var(--ink-stroke)" }} />
      {/* Its own origin at the dot's centre: the breath scales about (0, 0). */}
      <g transform={`translate(${g.dotPoint[0]} ${g.dotPoint[1]})`} className={live ? "ink-live" : undefined} style={{ fill: "var(--ink-dot)", stroke: "var(--ink-dot)" }}>
        {live ? <circle className="ink-ring" r={g.dot} fill="none" strokeWidth={1} /> : null}
        <circle className="ink-dot" r={g.dot} stroke="none" />
      </g>
    </svg>
  );
}
