import { type PointerEvent, useState } from "react";
import { formatCount, type Messages, useT } from "@/i18n";
import { Dot } from "@/i18n/rich";
import { cn } from "@/lib/utils";

/** Mirrors `torrent::pieces::BINS`. */
const BINS = 96;

/** Pieces `[start, end)` that bin `bin` covers; mirrors `torrent::pieces::range`. */
function pieceRange(bin: number, total: number): [number, number] {
  const start = Math.floor((bin * total) / BINS);
  const end = Math.min(total, Math.max(Math.floor(((bin + 1) * total) / BINS), start + 1));
  return [start, end];
}

/**
 * Where a download's pieces are (of the files that were chosen): 96 sharp
 * cells, each as bright as the share of its pieces already here (0 = none,
 * 100 = all, Rust never rounds into either). A thin companion under the
 * progress bar; hover names the piece range and its fill. Maps of a download
 * that is not running keep their shape in a muted ink.
 */
export function PieceMapBar({
  bins,
  pieceCount,
  muted = false,
  className,
}: {
  bins: readonly number[];
  pieceCount: number;
  muted?: boolean;
  className?: string;
}) {
  const t = useT();
  const [hover, setHover] = useState<number | null>(null);
  const count = bins.length;
  if (count === 0) return null;

  const full = bins.filter((b) => b === 100).length;
  const partial = bins.filter((b) => b > 0 && b < 100).length;
  const onMove = (e: PointerEvent<HTMLDivElement>) => {
    const box = e.currentTarget.getBoundingClientRect();
    const at = Math.floor(((e.clientX - box.left) / Math.max(1, box.width)) * count);
    setHover(Math.min(count - 1, Math.max(0, at)));
  };
  const hovered = hover === null ? undefined : bins[hover];

  return (
    // Three pixels are hard to point at: the hover area reaches past them.
    <div className={cn("relative -my-1 cursor-crosshair py-1", className)} onPointerMove={onMove} onPointerLeave={() => setHover(null)}>
      <svg
        role="img"
        aria-label={t.torrent.pieces.map(count, full, partial)}
        viewBox={`0 0 ${count} 1`}
        preserveAspectRatio="none"
        shapeRendering="crispEdges"
        className="block h-[3px] w-full"
      >
        <rect x={0} y={0} width={count} height={1} className="fill-track" />
        {bins.map((fill, i) =>
          fill === 0 ? null : (
            <rect
              key={i}
              x={i}
              y={0}
              // A hair of overlap keeps neighbouring full cells one solid run.
              width={1.02}
              height={1}
              className={muted ? "fill-muted-foreground" : "fill-work-download"}
              fillOpacity={fill === 100 ? 1 : 0.22 + (fill / 100) * 0.56}
            />
          ),
        )}
        {hover !== null ? <rect x={hover} y={0} width={1} height={1} className="fill-foreground" fillOpacity={0.35} /> : null}
      </svg>
      {hover !== null && hovered !== undefined ? (
        <span
          role="status"
          className="tabular-nums pointer-events-none absolute bottom-full mb-1.5 -translate-x-1/2 rounded-md border border-card-border bg-surface px-1.5 py-0.5 text-[11px] whitespace-nowrap text-foreground shadow-[inset_0_1px_0_var(--card-rim)]"
          style={{ left: `${Math.min(92, Math.max(8, ((hover + 0.5) / count) * 100))}%` }}
        >
          {rangeText(t.torrent.pieces, hover, pieceCount)}
          <Dot />
          <span className="numeric">{t.common.percent(hovered)}</span>
        </span>
      ) : null}
    </div>
  );
}

function rangeText(t: Messages["torrent"]["pieces"], bin: number, total: number): string {
  if (total <= 0) return t.bin(bin + 1);
  const [start, end] = pieceRange(bin, total);
  return end - start === 1 ? t.piece(formatCount(start + 1)) : t.pieces(formatCount(start + 1), formatCount(end));
}
