/** Small cloud-save visuals shared by the page, the game panel and the overview. */
import { motion } from "framer-motion";
import { CircleStop, CloudUpload, HardDriveDownload } from "lucide-react";
import { type ReactNode, type RefObject, useEffect, useState } from "react";
import { cancelBackup, type CloudFocus, isRestoreCut, saveErrorText, showCloudVersions, STATE_TONE, useCloud } from "@/app/cloud";
import { VantaLoader } from "@/components/brand/VantaLoader";
import { Button, type ButtonProps } from "@/components/ui/button";
import { ProgressBar } from "@/components/ui/progress-bar";
import { StatusDot } from "@/components/ui/status-dot";
import { useT } from "@/i18n";
import { isActivePhase, isCancellablePhase } from "@/lib/cloud-sync";
import { EASE_OUT } from "@/lib/motion";
import type { CloudGame, SyncProgress } from "@/lib/tauri";
import { useSteady } from "@/lib/use-steady";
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
      title={t.slots(keep, filled)}
      className={cn("inline-flex shrink-0 items-center", size === "lg" ? "gap-1.5" : "gap-1", className)}
    >
      {Array.from({ length: keep }, (_, i) => (
        <span
          key={i}
          className={cn(
            "rounded-[3px]",
            size === "lg" ? "h-7 w-3" : "h-3.5 w-1.5",
            i < filled ? (i === 0 ? "bg-foreground/80" : "bg-muted-foreground/45") : "border border-dashed border-hairline-strong",
          )}
        />
      ))}
    </span>
  );
}

/** How far a job is; sweeping through the phases without a byte count. */
export function JobBar({ job, className }: { job: SyncProgress | undefined; className?: string }) {
  const t = useT().cloud;
  return (
    <ProgressBar
      size="sm"
      label={job ? `${job.title}: ${t.phases[job.phase]}` : t.title}
      value={job?.progress ?? null}
      {...(className === undefined ? {} : { className })}
    />
  );
}

/**
 * A game's backup button. While its backup runs it is the button that stops
 * it, once it has run for a moment: an up-to-date save is through before that,
 * and only turns. A restore cannot be stopped, so it only turns too. A job that
 * went well leaves a tick for as long as it lingers in the store. The button is
 * as wide as its longer label the whole time.
 */
export function BackupButton({
  gameId,
  title,
  job,
  active,
  disabled,
  hint,
  onBackup,
  children,
  className,
  ...button
}: {
  gameId: string;
  title: string;
  job: SyncProgress | undefined;
  active: boolean;
  hint?: string | undefined;
  onBackup: () => void;
  children: ReactNode;
} & Omit<ButtonProps, "onClick" | "title" | "children">) {
  const cancel = useT().cloud.page.cancel;
  const steady = useSteady(active);
  const stoppable = steady && active && job !== undefined && isCancellablePhase(job.phase);
  const done = !active && (job?.phase === "done" || job?.phase === "restored" || job?.phase === "unchanged");
  return (
    <span className={cn("inline-grid", className)}>
      <Button size={button.size} tabIndex={-1} aria-hidden className={cn(PLACE, "invisible")}>
        <CloudUpload />
        {stoppable ? children : cancel}
      </Button>
      {stoppable ? (
        <CancelButton gameId={gameId} title={title} size={button.size} className={PLACE} />
      ) : (
        // A press while it turns is not a second backup. It dims only for work that lasts.
        <Button {...button} className={cn(PLACE, button.variant === "ghost" && QUIET)} title={hint} disabled={disabled || (active && steady)} aria-busy={active} onClick={() => (active ? undefined : onBackup())}>
          {active || done ? <VantaLoader tone="mono" done={done} /> : <CloudUpload />}
          {children}
        </Button>
      )}
    </span>
  );
}

const PLACE = "col-start-1 row-start-1";
/** The frame of the filled look, unseen, so neither is wider; and a hover that shows on a row that lights up itself. */
const QUIET = "border border-transparent hover:bg-elevated-hover";

/** Only such a row keeps the filled button: on the others a press would answer "up to date". */
export const needsBackup = (game: Pick<CloudGame, "state" | "lastError">): boolean =>
  game.state === "changed" || game.state === "neverBackedUp" || game.lastError !== null;

/** Mounted only while the backup runs: a press lasts until it has stopped. */
function CancelButton({ gameId, title, ...props }: { gameId: string; title: string } & Pick<ButtonProps, "className" | "size">) {
  const p = useT().cloud.page;
  const [stopping, setStopping] = useState(false);
  const stop = async () => {
    setStopping(true);
    if (!(await cancelBackup(gameId))) setStopping(false);
  };
  return (
    <Button {...props} aria-label={p.cancelOf(title)} disabled={stopping} onClick={() => void stop()}>
      {stopping ? <VantaLoader tone="mono" /> : <CircleStop />}
      {p.cancel}
    </Button>
  );
}

/** Brings what was asked for (`showCloudGame`, `showCloudVersions`) into view. */
export function useAskedFor(gameId: string, place: RefObject<HTMLElement | null>): CloudFocus | null {
  const focus = useCloud((s) => (s.focus?.gameId === gameId ? s.focus : null));
  useEffect(() => {
    if (focus === null) return;
    // After the page's own scroll to the top, and once the list is laid out.
    const frame = window.requestAnimationFrame(() => {
      const calm = window.matchMedia("(prefers-reduced-motion: reduce)").matches;
      place.current?.scrollIntoView({ block: "center", behavior: calm ? "auto" : "smooth" });
    });
    return () => window.cancelAnimationFrame(frame);
  }, [focus, place]);
  return focus;
}

/** Lights up once over it (a `relative` box): no size or place changes. */
export function Glow({ focus, className }: { focus: CloudFocus | null; className?: string }) {
  if (focus === null) return null;
  return (
    <motion.span
      key={focus.at}
      aria-hidden
      className={cn("pointer-events-none absolute inset-0 rounded-xl border border-brand bg-brand/10", className)}
      initial={{ opacity: 0 }}
      animate={{ opacity: [0, 1, 1, 0] }}
      transition={{ duration: 1.8, times: [0, 0.12, 0.6, 1], ease: EASE_OUT }}
    />
  );
}

/** One line under a row's state: what went wrong last. For a cut-off restore what to do; the tooltip and the game's page have the sentence. */
export function SaveErrorLine({ game }: { game: CloudGame }) {
  const t = useT();
  const text = saveErrorText(game, t);
  if (text === null) return null;
  return (
    <span className="truncate text-[12px] text-destructive" title={text}>
      {isRestoreCut(game) ? t.cloud.page.restoreAgain : text}
    </span>
  );
}

/** In the place of the backup button while a restore was cut off: a backup now would keep the mixed saves as the newest version. */
export function RestoreAgainButton({ game }: { game: CloudGame }) {
  const p = useT().cloud.page;
  return (
    <Button size="sm" className={CELL.action} aria-label={p.restoreAgainOf(game.title)} title={p.restoreAgainHint} onClick={() => showCloudVersions(game.gameId)}>
      <HardDriveDownload />
      {p.restore}
    </Button>
  );
}

/** A live job wins over the stored state, and a cut-off restore over what the files look like. */
export function SaveStateLabel({ game, job, className }: { game: Pick<CloudGame, "state" | "lastErrorCode">; job?: SyncProgress | undefined; className?: string }) {
  const t = useT();
  if (job) {
    const active = isActivePhase(job.phase);
    const tone = job.phase === "failed" || job.phase === "restoreCut" ? "warn" : active || job.phase === "cancelled" ? "idle" : "ok";
    return (
      <span className={cn("inline-flex items-center gap-1.5 text-[12px]", active ? "text-brand" : tone === "warn" ? "text-foreground" : "text-muted-foreground", className)}>
        {active ? <span aria-hidden className="live-dot size-1.5 rounded-full bg-brand" /> : <StatusDot tone={tone} />}
        {t.cloud.phases[job.phase]}
        {job.phase === "uploading" || job.phase === "downloading" ? (
          job.progress !== null ? <span className="numeric">{t.common.percent(Math.round(job.progress * 100))}</span> : null
        ) : null}
      </span>
    );
  }
  const cut = isRestoreCut(game);
  const tone = cut ? "warn" : STATE_TONE[game.state];
  return (
    <span className={cn("inline-flex items-center gap-1.5 text-[12px]", tone === "warn" ? "text-foreground" : "text-muted-foreground", className)}>
      <StatusDot tone={tone} />
      {cut ? t.cloud.phases.restoreCut : t.cloud.states[game.state]}
    </span>
  );
}
