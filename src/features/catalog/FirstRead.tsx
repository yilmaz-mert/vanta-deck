import { Boxes, CircleAlert, Link, RotateCcw } from "lucide-react";
import { useEffect, useState } from "react";
import { refreshCatalog, useCatalog } from "@/app/catalog";
import { useUiStore } from "@/app/ui-store";
import { EnsoProgress } from "@/components/brand/EnsoProgress";
import { BusyButton } from "@/components/ui/busy-button";
import { Button } from "@/components/ui/button";
import { EmptyState } from "@/components/ui/empty-state";
import { formatCount, useT } from "@/i18n";
import { Rich } from "@/i18n/rich";
import { describeError } from "@/lib/error-text";
import { formatWholePercent } from "@/lib/format";
import type { CatalogSource, CatalogToolStep } from "@/lib/tauri";
import { cn } from "@/lib/utils";
import { toolShare } from "./catalog-view";
import { calmMinutes, type PaceSample, secondsLeft, withSample } from "./read-pace";

/** The catalog page while its own source is read for the first time: how far it is, and that nobody has to wait here. */
export function FirstRead({ step }: { step: CatalogToolStep | null }) {
  const f = useT().catalog.first;
  const share = toolShare(step);
  const minutes = useMinutesLeft(step);
  const counting = step?.phase === "reading" && step.posts > 0;
  return (
    <EmptyState
      className="mt-6 py-10 [&>p]:text-balance"
      icon={Boxes}
      title={f.title}
      description={f.body}
      picture={
        <EnsoProgress value={share} label={f.title}>
          <p aria-hidden className="numeric text-[28px] leading-none font-semibold tracking-[-0.02em] text-foreground">
            {share === null ? null : formatWholePercent(Math.floor(share * 100))}
          </p>
          {/* Its own place under the number: the number stands in the middle whether or not it is there. */}
          <p className="absolute top-[63%] text-[12px] text-muted-foreground">{counting && minutes !== null ? f.left(minutes) : null}</p>
        </EnsoProgress>
      }
    >
      <p className="mt-4 h-5 text-[13px] text-foreground tabular-nums">
        {/* One live region for the stage alone: beside the numbers it is only heard. */}
        <span aria-live="polite" className={cn(counting && "sr-only")}>
          {f.steps[step?.phase ?? "reading"]}
        </span>
        {counting ? <PagesRead step={step} /> : null}
      </p>
    </EmptyState>
  );
}

/** `3.520 / 8.354 sayfa okundu, toplam 3.160 oyun bulundu`. */
function PagesRead({ step: { posts, total, games } }: { step: CatalogToolStep }) {
  const f = useT().catalog.first;
  const all = total === null ? null : formatCount(total);
  return (
    <>
      <Rich text={all === null ? f.counted : f.countedOf} values={{ read: <Growing count={posts} room={all} />, all }} />
      {games === null ? null : <Rich text={f.found} values={{ games: <Growing count={games} room={all} /> }} />}
    </>
  );
}

/** Keeps the room of the number it grows towards, so the line stands still. */
function Growing({ count, room }: { count: number; room: string | null }) {
  return (
    <span className="inline-grid justify-items-end">
      <span className="col-start-1 row-start-1">{formatCount(count)}</span>
      {room === null ? null : (
        <span aria-hidden className="invisible col-start-1 row-start-1">
          {room}
        </span>
      )}
    </span>
  );
}

/** Outlives the page: whoever comes back in the middle sees the time left at once. */
let paced: readonly PaceSample[] = [];

/** The minutes left (0 = under one), once a few events have shown the pace. */
function useMinutesLeft(step: CatalogToolStep | null): number | null {
  const [minutes, setMinutes] = useState<number | null>(null);
  useEffect(() => {
    if (step?.phase !== "reading") return;
    // Every reading begins with a step at 0: what an earlier one left says nothing about it.
    if (step.posts === 0) paced = [];
    if (step.total === null) return;
    paced = withSample(paced, { at: performance.now(), posts: step.posts, total: step.total });
    const seconds = secondsLeft(paced);
    if (seconds !== null) setMinutes((shown) => calmMinutes(shown, seconds));
  }, [step]);
  return minutes;
}

/** It could not be read, and there is nothing else to list. */
export function FirstReadFailed({ source }: { source: CatalogSource }) {
  const t = useT();
  const refreshing = useCatalog((s) => s.refreshing);
  const openSettings = useUiStore((s) => s.openSettings);
  return (
    <EmptyState
      className="mt-6"
      icon={CircleAlert}
      art="errorBlot"
      title={t.catalog.first.failed}
      description={describeError(source.lastError ?? "", source.lastErrorCode, t)}
    >
      <BusyButton className="mt-5" variant="primary" busy={refreshing} disabled={refreshing} icon={<RotateCcw aria-hidden />} onClick={() => void refreshCatalog(source.id)}>
        {t.common.retry}
      </BusyButton>
      <Button variant="ghost" size="sm" className="mt-3" onClick={() => openSettings("catalog", "catalog-sources")}>
        <Link aria-hidden />
        {t.catalog.first.own}
      </Button>
    </EmptyState>
  );
}
