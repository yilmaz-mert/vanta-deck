import type { ReactNode } from "react";
import { inkMask } from "@/components/brand/InkArt";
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

/** `flat`: a round bar. `brush`: the sidebar's drawn progress ("Fırçalı menü"): dry ink for an install, wet for a download. */
export type ProgressLook = "flat" | "brush";

const WORK: Record<ProgressWork, string> = { download: "bg-work-download", install: "bg-work-install" };
const FILL: Record<ProgressState, string> = {
  normal: "bg-brand",
  neutral: "bg-muted-foreground",
  muted: "bg-muted-foreground/45",
  error: "bg-destructive",
};
const HEIGHT = { md: "h-1.5", sm: "h-1" } as const;
const BRUSH_HEIGHT = { md: "h-3", sm: "h-1.5" } as const;

/**
 * The app's one progress bar: a filled share of a track that stays visible in
 * every palette (`--track`). `value` is 0–1; `null` = nobody knows how far:
 * running work sweeps, a stopped one shows its colour at rest.
 *
 * The flat fill slides (`translateX`) instead of being stretched, so its round
 * end stays round at every length. The brush look draws the same share with
 * the sidebar's stroke (`Drawn`): the stroke stays where it is, the window
 * over it opens.
 */
export function ProgressBar({
  value,
  label,
  state = "normal",
  work,
  size = "md",
  look = "flat",
  valueText,
  className,
}: {
  value: number | null;
  /** What is progressing, for screen readers. */
  label: string;
  state?: ProgressState;
  work?: ProgressWork;
  size?: keyof typeof HEIGHT;
  look?: ProgressLook;
  /** Read instead of the percentage (a countdown in seconds). */
  valueText?: string;
  className?: string;
}) {
  const share = value === null || !Number.isFinite(value) ? null : Math.min(1, Math.max(0, value));
  const running = state === "normal" || state === "neutral";
  const fill = state === "normal" && work !== undefined ? WORK[work] : FILL[state];
  const brush = look === "brush";
  // Its own ink, the same in the track and the fill: the stroke keeps its brush ends.
  const stroke = brush ? inkMask(work === "install" ? "strokeDry" : "strokeWet") : undefined;
  return (
    <span
      role="progressbar"
      aria-label={label}
      aria-valuemin={0}
      aria-valuemax={100}
      aria-valuenow={share === null ? undefined : Math.floor(share * 1000) / 10}
      aria-valuetext={valueText}
      data-state={share === null && running ? "indeterminate" : state}
      className={cn("relative block w-full overflow-hidden", brush ? BRUSH_HEIGHT[size] : ["rounded-full bg-track", HEIGHT[size]], className)}
    >
      {brush ? (
        <>
          <span className="absolute inset-0 bg-track" style={stroke} />
          {share === null ? (
            running ? (
              <span className="absolute inset-0 overflow-hidden" style={stroke}>
                <span data-fill className={cn("progress-indeterminate absolute inset-y-0 left-0 w-2/5", fill)} />
              </span>
            ) : state === "error" ? (
              <span data-fill className={cn("absolute inset-0 opacity-40", FILL.error)} style={stroke} />
            ) : null
          ) : (
            <Drawn ratio={share} className="inset-0">
              <span data-fill className={cn("absolute inset-0", fill)} style={stroke} />
            </Drawn>
          )}
        </>
      ) : share === null ? (
        running ? (
          <span data-fill className={cn("progress-indeterminate absolute inset-y-0 left-0 w-2/5 rounded-full", fill)} />
        ) : state === "error" ? (
          <span data-fill className={cn("absolute inset-0 rounded-full opacity-40", FILL.error)} />
        ) : null
      ) : (
        <span
          data-fill
          className={cn("absolute inset-0 rounded-full transition-transform duration-500 ease-out", fill)}
          style={{ transform: `translateX(${(share - 1) * 100}%)` }}
        />
      )}
    </span>
  );
}

const MOVE = "absolute inset-0 transition-transform duration-500 ease-out motion-reduce:transition-none";
const WET_FRONT = { maskImage: "linear-gradient(to right, #000 calc(100% - 22px), transparent)" };

/**
 * Ink drawn by a brush: what is drawn stays where it is and new ink appears at
 * the front. A window opens over a stroke that does not move (the window
 * slides right while the stroke inside slides back by the same amount, on the
 * same timing; transform only). Its front edge is soft, the wet front of the
 * brush. The sidebar's "İndirmeler" row and the brush look above draw with it.
 */
export function Drawn({ ratio, className, children }: { ratio: number; className: string; children: ReactNode }) {
  return (
    <span className={cn("absolute overflow-hidden", className)}>
      <span className={MOVE} style={{ ...WET_FRONT, transform: `translateX(${(ratio - 1) * 100}%)` }}>
        <span className={MOVE} style={{ transform: `translateX(${(1 - ratio) * 100}%)` }}>
          {children}
        </span>
      </span>
    </span>
  );
}
