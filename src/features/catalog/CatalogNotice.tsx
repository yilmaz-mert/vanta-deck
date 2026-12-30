import { CircleAlert, Info, RotateCcw, X } from "lucide-react";
import { dismissSwitchedOff, refreshCatalog, useCatalog } from "@/app/catalog";
import { useUiStore } from "@/app/ui-store";
import { BusyButton } from "@/components/ui/busy-button";
import { Button } from "@/components/ui/button";
import { useT } from "@/i18n";
import { describeError } from "@/lib/error-text";

/**
 * One line over the list, only when there is something to say: the catalog's own source could not be
 * read (the games read before stay listed), or its first reading switched older catalogs off.
 * The failure stays while it is tried again, so the list does not move twice.
 */
export function CatalogNotice() {
  const t = useT();
  const p = t.catalog.page;
  const tool = useCatalog((s) => s.tool);
  const own = useCatalog((s) => s.sources?.find((source) => source.id === s.tool?.sourceId));
  const refreshing = useCatalog((s) => s.refreshing);
  const openSettings = useUiStore((s) => s.openSettings);
  if (own?.enabled && own.lastError !== null) {
    return (
      <div className="reveal-in mt-2.5 flex min-h-8 items-center gap-2.5 text-[12px]">
        <CircleAlert className="size-4 shrink-0 text-destructive" aria-hidden />
        <p role="alert" className="min-w-0 flex-1 leading-relaxed text-muted-foreground">
          <span className="text-foreground">{p.ownFailed(own.name)}</span> {describeError(own.lastError, own.lastErrorCode, t)}
        </p>
        <BusyButton size="sm" busy={refreshing} disabled={refreshing} icon={<RotateCcw aria-hidden />} onClick={() => void refreshCatalog(own.id)}>
          {t.common.retry}
        </BusyButton>
      </div>
    );
  }
  if (tool === null || tool.switchedOff === 0) return null;
  return (
    <div className="reveal-in mt-2.5 flex min-h-8 items-center gap-2.5 text-[12px]">
      <Info className="size-4 shrink-0 text-muted-foreground" aria-hidden />
      <p className="min-w-0 flex-1 leading-relaxed text-muted-foreground">{p.switchedOff(tool.switchedOff)}</p>
      <Button size="sm" variant="ghost" onClick={() => openSettings("catalog", "catalog-sources")}>
        {p.openSettings}
      </Button>
      <Button size="icon" variant="ghost" className="size-8" aria-label={t.common.close} title={t.common.close} onClick={() => void dismissSwitchedOff()}>
        <X aria-hidden />
      </Button>
    </div>
  );
}
