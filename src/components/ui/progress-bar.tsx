import { cn } from "@/lib/utils";

/**
 * - `normal`: work going on.
 * - `neutral`: files being checked or verified, nothing gained yet.
 * - `muted`: paused, or stopping because the user asked.
 * - `error`: it stopped on its own.
 */
export type ProgressState = "normal" | "neutral" | "muted" | "error";

/** What kind of work runs; the app's two tones for it. Without one: the accent. */
export type ProgressWork = "download" | "install";

const WORK: Record<ProgressWork, string> = { download: "bg-work-download", install: "bg-work-install" };
const FILL: Record<ProgressState, string> = {
  normal: "bg-brand",
  neutral: "bg-muted-foreground",
  muted: "bg-muted-foreground/45",
  error: "bg-destructive",
};
const HEIGHT = { md: "h-1.5", sm: "h-1" } as const;

/**
 * The app's one progress bar: a filled share of a track that stays visible in
 * every palette (`--track`). `value` is 0–1; `null` = nobody knows how far:
 * running work sweeps, a stopped one shows its colour at rest.
 *
 * The fill slides (`translateX`) instead of being stretched, so its round end
 * stays round at every length.
 */
export function ProgressBar({
  value,
  label,
  state = "normal",
  work,
  size = "md",
  valueText,
  className,
}: {
  value: number | null;
  /** What is progressing, for screen readers. */
  label: string;
  state?: ProgressState;
  work?: ProgressWork;
  size?: keyof typeof HEIGHT;
  /** Read instead of the percentage (a countdown in seconds). */
  valueText?: string;
  className?: string;
}) {
  const share = value === null || !Number.isFinite(value) ? null : Math.min(1, Math.max(0, value));
  const running = state === "normal" || state === "neutral";
  const fill = state === "normal" && work !== undefined ? WORK[work] : FILL[state];
  return (
    <span
      role="progressbar"
      aria-label={label}
      aria-valuemin={0}
      aria-valuemax={100}
      aria-valuenow={share === null ? undefined : Math.floor(share * 1000) / 10}
      aria-valuetext={valueText}
      data-state={share === null && running ? "indeterminate" : state}
      className={cn("relative block w-full overflow-hidden rounded-full bg-track", HEIGHT[size], className)}
    >
      {share === null ? (
        running ? (
          <span className={cn("progress-indeterminate absolute inset-y-0 left-0 w-2/5 rounded-full", fill)} />
        ) : state === "error" ? (
          <span className={cn("absolute inset-0 rounded-full opacity-40", FILL.error)} />
        ) : null
      ) : (
        <span
          className={cn("absolute inset-0 rounded-full transition-transform duration-500 ease-out", fill)}
          style={{ transform: `translateX(${(share - 1) * 100}%)` }}
        />
      )}
    </span>
  );
}
