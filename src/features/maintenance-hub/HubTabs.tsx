import { Plus, RefreshCw, ScanSearch } from "lucide-react";
import { type KeyboardEvent, useRef } from "react";
import { useAutomation } from "@/app/automation";
import { formatAgo } from "@/app/cloud";
import { formatBytes } from "@/app/library";
import { VantaLoader } from "@/components/brand/VantaLoader";
import { Button } from "@/components/ui/button";
import { cn } from "@/lib/utils";
import { useT } from "@/i18n";
import { cleanableBytes } from "./care";
import { remeasureStorage } from "./folder-store";
import { HUB_TABS, type HubTab, useHub } from "./hub-store";
import { scanSystem, useSystem } from "./system-store";

const ORDER = HUB_TABS;

/**
 * Underline tabs under the page title (Linear / Vercel style): the three
 * sections on the left with their live badges, the current section's
 * actions on the right end of the same strip.
 */
export function HubTabs() {
  const m = useT().maintenance;
  const tab = useHub((s) => s.tab);
  const setTab = useHub((s) => s.setTab);
  const refs = useRef<Record<HubTab, HTMLButtonElement | null>>({ storage: null, care: null, automation: null });

  const move = (e: KeyboardEvent, from: HubTab) => {
    const step = e.key === "ArrowRight" ? 1 : e.key === "ArrowLeft" ? -1 : 0;
    if (step === 0) return;
    e.preventDefault();
    const next = ORDER[(ORDER.indexOf(from) + step + ORDER.length) % ORDER.length];
    if (next) {
      setTab(next);
      refs.current[next]?.focus();
    }
  };

  return (
    <div className="mt-6 flex flex-wrap items-end justify-between gap-x-4 border-b border-hairline">
      <div role="tablist" aria-label={m.tabsLabel} className="-mb-px flex items-end gap-1">
        {ORDER.map((id) => {
          const active = tab === id;
          return (
            <button
              key={id}
              ref={(el) => {
                refs.current[id] = el;
              }}
              type="button"
              role="tab"
              id={`hub-tab-${id}`}
              aria-selected={active}
              aria-controls="hub-panel"
              tabIndex={active ? 0 : -1}
              onClick={() => setTab(id)}
              onKeyDown={(e) => move(e, id)}
              className={cn(
                "inline-flex h-10 items-center gap-2 border-b-2 px-3 text-[13px] font-medium outline-none transition-colors duration-150 focus-visible:rounded-md focus-visible:ring-2 focus-visible:ring-ring",
                active ? "border-brand text-foreground" : "border-transparent text-muted-foreground hover:text-foreground",
              )}
            >
              {m.tabs[id]}
              <TabBadge id={id} />
            </button>
          );
        })}
      </div>
      <div className="flex h-10 items-center gap-1 pb-1">
        <TabActions tab={tab} />
      </div>
    </div>
  );
}

const BADGE = "numeric inline-flex h-5 items-center rounded-md px-1.5 text-[11px] font-medium";

function TabBadge({ id }: { id: HubTab }) {
  const m = useT().maintenance;
  const caches = useSystem((s) => s.care?.caches);
  const rules = useAutomation((s) => s.rules);
  if (id === "care") {
    const bytes = caches ? cleanableBytes(caches) : 0;
    return bytes > 0 ? <span className={cn(BADGE, "border border-brand-alt/25 bg-brand-alt/[0.07] text-foreground")}>{formatBytes(bytes)}</span> : null;
  }
  if (id === "automation") {
    const active = rules?.filter((r) => r.enabled).length ?? 0;
    return active > 0 ? <span className={cn(BADGE, "border border-hairline bg-elevated text-foreground")}>{m.activeCount(active)}</span> : null;
  }
  return null;
}

function TabActions({ tab }: { tab: HubTab }) {
  const t = useT();
  const m = t.maintenance;
  const measuring = useSystem((s) => s.measuring);
  const scanning = useSystem((s) => s.scanning);
  const scannedAt = useSystem((s) => s.care?.scannedAt ?? null);
  const setRuleDialog = useHub((s) => s.setRuleDialog);

  if (tab === "storage") {
    return (
      <Button size="sm" variant="ghost" disabled={measuring} onClick={remeasureStorage}>
        {measuring ? <VantaLoader tone="mono" /> : <RefreshCw aria-hidden />}
        {measuring ? m.measuring : m.remeasure}
      </Button>
    );
  }
  if (tab === "care") {
    return (
      <>
        {scannedAt !== null ? (
          <span className="mr-1 hidden text-[12px] text-muted-foreground @2xl:inline">
            {m.lastScan} <span className="numeric text-foreground">{formatAgo(scannedAt)}</span>
          </span>
        ) : null}
        <Button size="sm" variant="ghost" disabled={scanning} onClick={() => void scanSystem()}>
          {scanning ? <VantaLoader tone="mono" /> : <ScanSearch aria-hidden />}
          {scanning ? m.scanning : m.rescan}
        </Button>
      </>
    );
  }
  return (
    <Button size="sm" variant="secondary" onClick={() => setRuleDialog(true)}>
      <Plus aria-hidden />
      {t.automation.tab.newRule}
    </Button>
  );
}
