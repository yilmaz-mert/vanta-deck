import { CircleAlert, MonitorPlay, RotateCcw } from "lucide-react";
import { refreshWatchCatalog, useWatchCatalog } from "@/app/watch-catalog";
import { EnsoProgress } from "@/components/brand/EnsoProgress";
import { BusyButton } from "@/components/ui/busy-button";
import { EmptyState } from "@/components/ui/empty-state";
import { Growing } from "@/components/ui/growing";
import { formatCount, useT } from "@/i18n";
import { Rich } from "@/i18n/rich";
import { describeError } from "@/lib/error-text";
import { formatWholePercent } from "@/lib/format";
import type { WatchSourceState, WatchStep } from "@/lib/tauri";
import { cn } from "@/lib/utils";
import { type Shown, steadyShare } from "./watch-catalog-view";

/** Outlives the page: whoever comes back in the middle sees the share it had reached, not a smaller one. */
let shown: Shown | null = null;

/** In place of the list until the source was read once: how far it is, or why it could not be read. */
export function FirstReading({ source }: { source: WatchSourceState }) {
  const t = useT();
  const f = t.watchCatalog.first;
  const refreshing = useWatchCatalog((s) => s.refreshing);
  if (source.step === null && source.lastError !== null) {
    return (
      <EmptyState icon={CircleAlert} art="errorBlot" className="mt-5 [&>p]:text-balance" title={f.failed} description={describeError(source.lastError, source.lastErrorCode, t)}>
        <BusyButton className="mt-5" variant="primary" busy={refreshing} disabled={refreshing} icon={<RotateCcw aria-hidden />} onClick={() => void refreshWatchCatalog()}>
          {t.common.retry}
        </BusyButton>
      </EmptyState>
    );
  }
  const next = steadyShare(shown, source.step);
  shown = next;
  const { share, restarted } = next;
  const step = source.step;
  const counting = step?.phase === "reading" && step.read > 0;
  return (
    <EmptyState
      className="mt-5 py-10 [&>p]:text-balance"
      icon={MonitorPlay}
      title={f.title}
      description={f.body}
      picture={
        <EnsoProgress value={share} label={f.title}>
          <p aria-hidden className="numeric text-[28px] leading-none font-semibold tracking-[-0.02em] text-foreground">
            {share === null ? null : formatWholePercent(Math.floor(share * 100))}
          </p>
        </EnsoProgress>
      }
    >
      <p className="mt-4 h-5 text-[13px] text-foreground tabular-nums">
        {/* One live region for the stage alone: beside the numbers it is only heard. */}
        <span aria-live="polite" className={cn(counting && !restarted && "sr-only")}>
          {restarted ? f.restarted : f.steps[step?.phase ?? "reading"]}
        </span>
        {restarted && counting ? " · " : null}
        {counting ? <ReadCount step={step} /> : null}
        {step?.phase === "storing" && step.records !== null ? <Rich text={f.records} values={{ records: formatCount(step.records) }} /> : null}
      </p>
    </EmptyState>
  );
}

/** `540 / 1.257 yapım okundu · 12.400 kayıt`: apart from the share, what was done so far. */
function ReadCount({ step: { read, total, records } }: { step: WatchStep }) {
  const f = useT().watchCatalog.first;
  const all = total === null ? null : formatCount(total);
  return (
    <>
      <Rich text={all === null ? f.counted : f.countedOf} values={{ read: <Growing count={read} room={all} />, all }} />
      {records === null ? null : <Rich text={f.records} values={{ records: formatCount(records) }} />}
    </>
  );
}

/** One line over the list when the source could not be read again. It stays while it is tried, so the list does not move twice. */
export function RefreshFailed({ source }: { source: WatchSourceState }) {
  const t = useT();
  const refreshing = useWatchCatalog((s) => s.refreshing);
  if (source.lastError === null) return null;
  return (
    <div className="reveal-in -mt-2.5 mb-5 flex min-h-8 items-center gap-2.5 text-[12px]">
      <CircleAlert className="size-4 shrink-0 text-destructive" aria-hidden />
      <p role="alert" className="min-w-0 flex-1 leading-relaxed text-muted-foreground">
        <span className="text-foreground">{t.watchCatalog.refreshFailedHere}</span> {describeError(source.lastError, source.lastErrorCode, t)}
      </p>
      <BusyButton size="sm" busy={refreshing} disabled={refreshing} icon={<RotateCcw aria-hidden />} onClick={() => void refreshWatchCatalog()}>
        {t.common.retry}
      </BusyButton>
    </div>
  );
}
