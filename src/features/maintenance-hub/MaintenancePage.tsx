import { PageHeader } from "@/components/ui/page-header";
import { useT } from "@/i18n";
import { AutomationTab } from "./AutomationTab";
import { CareTab } from "./CareTab";
import { HubTabs } from "./HubTabs";
import { useHub } from "./hub-store";
import { StorageTab } from "./StorageTab";

/** Bakım & Otomasyon: disk usage, runtimes and caches, event rules. */
export function MaintenancePage() {
  const t = useT();
  const tab = useHub((s) => s.tab);
  return (
    <div data-fill-viewport={tab === "storage" ? "" : undefined} className="flex min-h-0 flex-1 flex-col">
      <PageHeader
        title={t.maintenance.title}
        description={t.maintenance.description}
      />
      <HubTabs />
      <div id="hub-panel" role="tabpanel" aria-labelledby={`hub-tab-${tab}`} className="flex min-h-0 flex-1 flex-col pt-5">
        {tab === "storage" ? <StorageTab /> : tab === "care" ? <CareTab /> : <AutomationTab />}
      </div>
    </div>
  );
}
