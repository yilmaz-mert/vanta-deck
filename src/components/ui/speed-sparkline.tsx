import { type PointerEvent, useId, useState } from "react";
import { Figure } from "@/components/ui/figure";
import { formatSpeed } from "@/lib/format";
import { chartPoints, HISTORY_SECONDS, monotoneAreaPath, monotonePath, niceMax, peaks } from "@/lib/speed-history";
import type { SpeedSample } from "@/lib/tauri";
import { cn } from "@/lib/utils";
import { useT } from "@/i18n";

const WIDTH = 600;

/**
 * The last 60 s of download (↓, its work tone + soft fill) and upload
 * (↑, thin grey) speed as a monotone spline — it never overshoots, so 0 never dips
 * below the axis. Hovering shows a ruler snapped to the nearest second with
 * both speeds. `paused` mutes it but keeps its height (nothing below jumps).
 */
export function SpeedSparkline({
  samples,
  height = 116,
  paused = false,
  grid = false,
  scale = false,
  label,
  className,
}: {
  samples: readonly SpeedSample[];
  height?: number;
  paused?: boolean;
  /** Quarter lines behind the plot. */
  grid?: boolean;
  /** The top of the axis, written in the top-left corner. */
  scale?: boolean;
  label: string;
  className?: string;
}) {
  const t = useT();
  const fillId = `sp${useId().replace(/[^a-zA-Z0-9_-]/g, "")}`;
  const [hover, setHover] = useState<number | null>(null);

  const peak = peaks(samples);
  const max = niceMax(Math.max(peak.down, peak.up));
  const down = chartPoints(
    samples.map((s) => s.down),
    WIDTH,
    height,
    max,
  );
  const up = chartPoints(
    samples.map((s) => s.up),
    WIDTH,
    height,
    max,
  );
  const head = down[down.length - 1];

  const onMove = (e: PointerEvent<HTMLDivElement>) => {
    if (samples.length === 0) return;
    const box = e.currentTarget.getBoundingClientRect();
    const slot = Math.round(((e.clientX - box.left) / Math.max(1, box.width)) * (HISTORY_SECONDS - 1));
    setHover(Math.max(0, Math.min(samples.length - 1, slot)));
  };

  const at = hover !== null ? down[hover] : undefined;
  const sample = hover !== null ? samples[hover] : undefined;
  const xPercent = at ? (at[0] / WIDTH) * 100 : 0;
  const ago = hover !== null ? samples.length - 1 - hover : 0;

  return (
    <div
      className={cn("relative cursor-crosshair touch-none", className)}
      style={{ height }}
      onPointerMove={onMove}
      onPointerLeave={() => setHover(null)}
    >
      <svg
        viewBox={`0 0 ${WIDTH} ${height}`}
        preserveAspectRatio="none"
        role="img"
        aria-label={label}
        className={cn("size-full overflow-visible text-work-download transition-opacity duration-200", paused && "opacity-55")}
      >
        <defs>
          <linearGradient id={fillId} x1="0" y1="0" x2="0" y2="1">
            <stop offset="0" stopColor="currentColor" stopOpacity="0.22" />
            <stop offset="1" stopColor="currentColor" stopOpacity="0" />
          </linearGradient>
        </defs>
        {grid
          ? [0.25, 0.5, 0.75].map((y) => (
              <line key={y} x1="0" x2={WIDTH} y1={height * y} y2={height * y} stroke="var(--hairline)" strokeWidth="1" vectorEffect="non-scaling-stroke" />
            ))
          : null}
        <line x1="0" x2={WIDTH} y1={height - 0.5} y2={height - 0.5} stroke="var(--hairline-strong)" strokeWidth="1" vectorEffect="non-scaling-stroke" />
        {down.length > 1 ? (
          <>
            <path d={monotoneAreaPath(down, height)} fill={`url(#${fillId})`} />
            <path
              d={monotonePath(up)}
              fill="none"
              stroke="var(--muted-foreground)"
              strokeWidth="1"
              strokeOpacity={paused ? 0.3 : 0.6}
              strokeLinejoin="round"
              vectorEffect="non-scaling-stroke"
            />
            <path
              d={monotonePath(down)}
              fill="none"
              stroke={paused ? "var(--text-faint)" : "currentColor"}
              strokeWidth="1.75"
              strokeLinejoin="round"
              strokeLinecap="round"
              vectorEffect="non-scaling-stroke"
            />
          </>
        ) : null}
      </svg>
      {scale ? <span className="numeric pointer-events-none absolute top-0 left-0 text-[11px] text-faint"><Figure>{formatSpeed(max)}</Figure></span> : null}

      {/* The newest sample (an HTML dot: the stretched SVG would make it an ellipse). */}
      {head && hover === null ? (
        <span
          aria-hidden
          className={cn(
            "pointer-events-none absolute size-[7px] -translate-x-1/2 -translate-y-1/2 rounded-full ring-2 ring-surface",
            paused ? "bg-faint" : "bg-work-download",
          )}
          style={{ left: `${(head[0] / WIDTH) * 100}%`, top: head[1] }}
        />
      ) : null}

      {at && sample ? (
        <div aria-hidden className="pointer-events-none absolute inset-0">
          <span className="absolute inset-y-0 w-px bg-muted-foreground/55" style={{ left: `${xPercent}%` }} />
          <span
            className="absolute size-2 -translate-x-1/2 -translate-y-1/2 rounded-full bg-surface ring-[1.5px] ring-foreground"
            style={{ left: `${xPercent}%`, top: at[1] }}
          />
          <div
            className={cn(
              "numeric absolute top-0.5 rounded-md border border-hairline-strong bg-elevated px-2 py-1 text-[11px] leading-[1.45] whitespace-nowrap shadow-float",
              xPercent > 70 ? "-translate-x-[calc(100%+10px)]" : "translate-x-[10px]",
            )}
            style={{ left: `${xPercent}%` }}
          >
            <span className="block font-sans text-faint">{ago === 0 ? t.common.now : `−${t.common.seconds(ago)}`}</span>
            <span className="block text-foreground">↓ <Figure>{formatSpeed(sample.down)}</Figure></span>
            <span className="block text-muted-foreground">↑ <Figure>{formatSpeed(sample.up)}</Figure></span>
          </div>
        </div>
      ) : null}
    </div>
  );
}
