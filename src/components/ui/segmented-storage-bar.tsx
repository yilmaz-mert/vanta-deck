import { cn } from "@/lib/utils";
import { Figure } from "./figure";

/**
 * Segment colours: games = accent, downloads = the download tone, app data / Cloud Save =
 * neutral grey, everything else = hatched. Amber is never a segment colour —
 * it is reserved for the ≥ 85 % warning on the card around the bar.
 */
export type StorageTone = "brand" | "download" | "neutral" | "hatched";

export interface StorageSegment {
  key: string;
  label: string;
  /** Bytes (or any unit shared with `total`). */
  value: number;
  tone: StorageTone;
}

const TONE: Record<StorageTone, string> = {
  brand: "bg-brand",
  download: "bg-work-download",
  neutral: "bg-muted-foreground/75",
  hatched: "bg-hatch",
};

export function StorageSwatch({ tone, className }: { tone: StorageTone; className?: string }) {
  return <span aria-hidden className={cn("size-2 shrink-0 rounded-[2px]", TONE[tone], tone === "hatched" && "ring-1 ring-faint/50 ring-inset", className)} />;
}

/** The used part of a whole, segment by segment; the free part is the track. */
export function SegmentedStorageBar({
  segments,
  total,
  label,
  className,
}: {
  segments: readonly StorageSegment[];
  total: number;
  label: string;
  className?: string;
}) {
  const shown = segments.filter((s) => s.value > 0 && total > 0);
  return (
    <div role="img" aria-label={label} className={cn("flex h-1.5 w-full overflow-hidden rounded-full bg-elevated", className)}>
      {shown.map((s) => (
        <span
          key={s.key}
          className={cn("h-full shrink-0 border-r-2 border-surface last:border-r-0", TONE[s.tone])}
          style={{ width: `${Math.min(100, (s.value / total) * 100)}%` }}
        />
      ))}
    </div>
  );
}

/**
 * Legend: swatch, label, and the value right-aligned in mono. Two columns when
 * a whole label fits in each, else one, so labels are not cut.
 */
export function StorageLegend({
  segments,
  format,
  className,
}: {
  segments: readonly StorageSegment[];
  format: (value: number) => string;
  className?: string;
}) {
  return (
    <ul className={cn("grid grid-cols-[repeat(auto-fill,minmax(min(100%,13.5rem),1fr))] gap-x-6 gap-y-1.5 text-[12px]", className)}>
      {segments.map((s) => (
        <li key={s.key} className="flex min-w-0 items-center gap-2 text-muted-foreground">
          <StorageSwatch tone={s.tone} />
          <span className="min-w-0 truncate" title={s.label}>
            {s.label}
          </span>
          <span className="numeric ml-auto shrink-0 text-right font-medium text-foreground"><Figure>{s.value > 0 ? format(s.value) : "—"}</Figure></span>
        </li>
      ))}
    </ul>
  );
}
