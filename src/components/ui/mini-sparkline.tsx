import { type PointerEvent, useState } from "react";
import { useT } from "@/i18n";
import { linePieces } from "@/lib/hardware-telemetry";
import { HISTORY_SECONDS, monotoneAreaPath, monotonePath } from "@/lib/speed-history";
import { cn } from "@/lib/utils";
import { Figure } from "./figure";

const WIDTH = 240;

/**
 * The last minute of one value on a fixed scale. The number itself stands next
 * to it; this only shows where it comes from. Hovering reads any second.
 */
export function MiniSparkline({
  values,
  range,
  format,
  label,
  height = 40,
  mark,
  className,
}: {
  /** One per second, oldest first; `null` = not known then. */
  values: ReadonlyArray<number | null>;
  range: readonly [number, number];
  format: (value: number) => string;
  label: string;
  height?: number;
  /** A value worth a thin dashed line. */
  mark?: number;
  className?: string;
}) {
  const t = useT();
  const [hover, setHover] = useState<number | null>(null);
  const pieces = linePieces(values, WIDTH, height, range);
  const last = values.length - 1;
  const shown = hover === null ? last : Math.min(hover, last);
  const value = values[shown] ?? null;
  const point = value === null ? undefined : linePieces(values.slice(0, shown + 1), WIDTH, height, range).at(-1)?.at(-1);

  const onMove = (e: PointerEvent<HTMLDivElement>) => {
    const box = e.currentTarget.getBoundingClientRect();
    setHover(Math.max(0, Math.round(((e.clientX - box.left) / Math.max(1, box.width)) * (HISTORY_SECONDS - 1))));
  };

  return (
    <div className={cn("relative cursor-crosshair", className)} style={{ height }} onPointerMove={onMove} onPointerLeave={() => setHover(null)}>
      <svg viewBox={`0 0 ${WIDTH} ${height}`} preserveAspectRatio="none" role="img" aria-label={label} className="size-full overflow-visible text-brand">
        <line x1="0" x2={WIDTH} y1={height - 0.5} y2={height - 0.5} stroke="var(--hairline-strong)" strokeWidth="1" vectorEffect="non-scaling-stroke" />
        {mark === undefined ? null : (
          <line
            x1="0"
            x2={WIDTH}
            y1={height * (1 - (mark - range[0]) / (range[1] - range[0]))}
            y2={height * (1 - (mark - range[0]) / (range[1] - range[0]))}
            stroke="var(--text-faint)"
            strokeOpacity="0.6"
            strokeWidth="1"
            strokeDasharray="3 4"
            vectorEffect="non-scaling-stroke"
          />
        )}
        {pieces.map((piece) => (
          <g key={piece[0]?.[0]}>
            <path d={monotoneAreaPath(piece, height)} fill="currentColor" fillOpacity="0.1" />
            <path d={monotonePath(piece)} fill="none" stroke="currentColor" strokeWidth="1.75" strokeLinejoin="round" strokeLinecap="round" vectorEffect="non-scaling-stroke" />
          </g>
        ))}
      </svg>
      {/* HTML, because the stretched SVG would make the dot an ellipse. */}
      {point ? (
        <div aria-hidden className="pointer-events-none absolute inset-0">
          {hover === null ? null : <span className="absolute inset-y-0 w-px bg-muted-foreground/55" style={{ left: `${(point[0] / WIDTH) * 100}%` }} />}
          <span
            className="absolute size-2 -translate-x-1/2 -translate-y-1/2 rounded-full bg-brand ring-2 ring-surface"
            style={{ left: `${(point[0] / WIDTH) * 100}%`, top: point[1] }}
          />
          {hover !== null && value !== null ? (
            <span
              className={cn(
                "numeric absolute -top-1 z-10 rounded-md border border-hairline-strong bg-elevated px-2 py-1 text-[11px] leading-[1.45] whitespace-nowrap",
                point[0] > WIDTH * 0.6 ? "-translate-x-[calc(100%+10px)]" : "translate-x-[10px]",
              )}
              style={{ left: `${(point[0] / WIDTH) * 100}%` }}
            >
              <span className="text-foreground"><Figure>{format(value)}</Figure></span>
              <span className="ml-2 font-sans text-faint">{shown === last ? t.common.now : `−${t.common.seconds(last - shown)}`}</span>
            </span>
          ) : null}
        </div>
      ) : null}
    </div>
  );
}
