import { Boxes, CircleAlert, Link, RotateCcw } from "lucide-react";
import { refreshCatalog, useCatalog } from "@/app/catalog";
import { useUiStore } from "@/app/ui-store";
import { BusyButton } from "@/components/ui/busy-button";
import { Button } from "@/components/ui/button";
import { EmptyState } from "@/components/ui/empty-state";
import { ProgressBar } from "@/components/ui/progress-bar";
import { formatCount, useT } from "@/i18n";
import { describeError } from "@/lib/error-text";
import { formatWholePercent } from "@/lib/format";
import type { CatalogSource, CatalogToolStep } from "@/lib/tauri";
import { toolShare } from "./catalog-view";

/** The catalog page while its own source is read for the first time: how far it is, and that nobody has to wait here. */
export function FirstRead({ step }: { step: CatalogToolStep | null }) {
  const f = useT().catalog.first;
  const share = toolShare(step);
  return (
    <EmptyState className="mt-6" icon={Boxes} art="ensoOpen" title={f.title} description={f.body}>
      <div className="mt-6 w-full max-w-[320px]">
        <ProgressBar value={share} label={f.title} />
        <p className="mt-2.5 flex h-5 items-center justify-between gap-4 text-[12px] text-muted-foreground">
          <span className="truncate">{f.steps[step?.phase ?? "reading"]}</span>
          <span className="numeric shrink-0 text-foreground">
            {share !== null ? formatWholePercent(Math.floor(share * 100)) : step !== null && step.posts > 0 ? formatCount(step.posts) : null}
          </span>
        </p>
      </div>
    </EmptyState>
  );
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
