/** Small cloud-save visuals shared by the page, the game panel and the overview. */
import { isActivePhase, STATE_TONE } from "@/app/cloud";
import { StatusDot } from "@/components/ui/status-dot";
import { useT } from "@/i18n";
import type { SaveState, SyncProgress } from "@/lib/tauri";
import { cn } from "@/lib/utils";

/**
 * One column template for every backup list, so status, versions and buttons
 * line up row to row. Narrow: the status drops under the name.
 */
export const ROW_GRID =
  "grid grid-cols-[minmax(0,1fr)_128px_104px] items-center gap-x-4 gap-y-1.5 @2xl:grid-cols-[minmax(0,1fr)_136px_128px_104px]";
export const CELL = {
  name: "col-start-1 row-start-1 min-w-0",
  status: "col-start-1 row-start-2 flex min-w-0 flex-col gap-1.5 @2xl:col-start-2 @2xl:row-start-1",
  versions: "col-start-2 row-start-1 flex min-w-0 flex-col items-start gap-1.5 @2xl:col-start-3",
  action: "col-start-3 row-start-1 justify-self-end @2xl:col-start-4",
} as const;

/**
 * The rotation made visible: one slot per kept version, filled for each
 * snapshot on Drive. Newest on the left.
 */
export function SnapshotSlots({
  count,
  keep,
  size = "sm",
  className,
}: {
  count: number;
  keep: number;
  size?: "sm" | "lg";
  className?: string;
}) {
  const t = useT().cloud;
  const filled = Math.min(count, keep);
  return (
    <span
      role="img"
      aria-label={t.slots(keep, filled)}
      className={cn("inline-flex shrink-0 items-center", size === "lg" ? "gap-1.5" : "gap-1", className)}
    >
      {Array.from({ length: keep }, (_, i) => (
        <span
          key={i}
          className={cn(
            "rounded-[3px]",
            size === "lg" ? "h-7 w-3" : "h-3.5 w-1.5",
            i < filled ? (i === 0 ? "bg-brand-alt" : "bg-brand-alt/45") : "border border-dashed border-hairline-strong",
          )}
        />
      ))}
    </span>
  );
}

/** Determinate when `value` is known, a sweeping bar otherwise. */
export function ProgressBar({ value, className }: { value: number | null; className?: string }) {
  return (
    <span
      role="progressbar"
      aria-valuemin={0}
      aria-valuemax={100}
      aria-valuenow={value === null ? undefined : Math.round(value * 100)}
      className={cn("relative block h-1 overflow-hidden rounded-full bg-elevated", className)}
    >
      {value === null ? (
        <span className="progress-indeterminate absolute inset-y-0 left-0 w-2/5 rounded-full bg-brand" />
      ) : (
        <span
          className="absolute inset-0 origin-left rounded-full bg-brand transition-transform duration-300 ease-out"
          style={{ transform: `scaleX(${Math.max(0.02, Math.min(1, value))})` }}
        />
      )}
    </span>
  );
}

/** A live job wins over the stored state. */
export function SaveStateLabel({ state, job, className }: { state: SaveState; job?: SyncProgress | undefined; className?: string }) {
  const t = useT();
  if (job) {
    const active = isActivePhase(job.phase);
    const tone = job.phase === "failed" ? "warn" : active ? "idle" : "ok";
    return (
      <span className={cn("inline-flex items-center gap-1.5 text-[12px]", active ? "text-brand" : "text-muted-foreground", className)}>
        {active ? <span aria-hidden className="live-dot size-1.5 rounded-full bg-brand" /> : <StatusDot tone={tone} />}
        {t.cloud.phases[job.phase]}
        {job.phase === "uploading" || job.phase === "downloading" ? (
          job.progress !== null ? <span className="numeric">{t.common.percent(Math.round(job.progress * 100))}</span> : null
        ) : null}
      </span>
    );
  }
  return (
    <span className={cn("inline-flex items-center gap-1.5 text-[12px] text-muted-foreground", className)}>
      <StatusDot tone={STATE_TONE[state]} />
      {t.cloud.states[state]}
    </span>
  );
}
