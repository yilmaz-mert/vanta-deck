import { Plus, RefreshCw, ScanSearch } from "lucide-react";
import { useAutomation } from "@/app/automation";
import { formatAgo } from "@/app/cloud";
import { formatBytes } from "@/app/library";
import { VantaLoader } from "@/components/brand/VantaLoader";
import { Figure } from "@/components/ui/figure";
import { StripAction, TAB_BADGE, TabStrip } from "@/components/ui/tab-strip";
import { useT } from "@/i18n";
import { useSteady } from "@/lib/use-steady";
import { cn } from "@/lib/utils";
import { cleanableBytes } from "./care";
import { remeasureStorage } from "./folder-store";
import { HUB_TABS, type HubTab, useHub } from "./hub-store";
import { scanSystem, useSystem } from "./system-store";

/** The three sections of the hub with their live badges and the current one's actions. */
export function HubTabs() {
  const m = useT().maintenance;
  const tab = useHub((s) => s.tab);
  const setTab = useHub((s) => s.setTab);
  return (
    <TabStrip
      idPrefix="hub"
      label={m.tabsLabel}
      tabs={HUB_TABS.map((id) => ({ id, label: m.tabs[id], badge: <TabBadge id={id} /> }))}
      value={tab}
      onChange={setTab}
    >
      <TabActions tab={tab} />
    </TabStrip>
  );
}

function TabBadge({ id }: { id: HubTab }) {
  const m = useT().maintenance;
  const caches = useSystem((s) => s.care?.caches);
  const rules = useAutomation((s) => s.rules);
  if (id === "care") {
    const bytes = caches ? cleanableBytes(caches) : 0;
    return bytes > 0 ? <span className={cn(TAB_BADGE, "numeric bg-elevated text-foreground")}><Figure>{formatBytes(bytes)}</Figure></span> : null;
  }
  if (id === "automation") {
    const active = rules?.filter((r) => r.enabled).length ?? 0;
    return active > 0 ? <span className={cn(TAB_BADGE, "tabular-nums bg-elevated text-foreground")}>{m.activeCount(active)}</span> : null;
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
  const measuringShown = useSteady(measuring);
  const scanningShown = useSteady(scanning);

  if (tab === "storage") {
    return (
      <StripAction variant="ghost" disabled={measuring} onClick={remeasureStorage} label={m.remeasure}>
        {measuringShown ? <VantaLoader tone="mono" /> : <RefreshCw aria-hidden />}
      </StripAction>
    );
  }
  if (tab === "care") {
    return (
      <>
        {scannedAt !== null ? (
          <span className="mr-1 hidden text-[12px] whitespace-nowrap text-muted-foreground @4xl:inline">
            {m.lastScan} <span className="tabular-nums text-foreground">{formatAgo(scannedAt)}</span>
          </span>
        ) : null}
        <StripAction variant="ghost" disabled={scanning} onClick={() => void scanSystem()} label={m.rescan}>
          {scanningShown ? <VantaLoader tone="mono" /> : <ScanSearch aria-hidden />}
        </StripAction>
      </>
    );
  }
  return (
    <StripAction variant="secondary" labelled onClick={() => setRuleDialog(true)} label={t.automation.tab.newRule}>
      <Plus aria-hidden />
    </StripAction>
  );
}
