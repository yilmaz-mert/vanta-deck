import { PageHeader } from "@/components/ui/page-header";
import { AutomationTab } from "./AutomationTab";
import { CareTab } from "./CareTab";
import { HubTabs } from "./HubTabs";
import { useHub } from "./hub-store";
import { StorageTab } from "./StorageTab";

/** Bakım & Otomasyon: disk usage, runtimes and caches, event rules. */
export function MaintenancePage() {
  const tab = useHub((s) => s.tab);
  return (
    <div data-fill-viewport={tab === "storage" ? "" : undefined} className="flex min-h-0 flex-1 flex-col">
      <PageHeader
        title="Bakım & Otomasyon"
        description="Diskte ne yer kaplıyor, oyunların istediği bileşenler kurulu mu, oyun açılınca ne olsun."
      />
      <HubTabs />
      <div id="hub-panel" role="tabpanel" aria-labelledby={`hub-tab-${tab}`} className="flex min-h-0 flex-1 flex-col">
        {tab === "storage" ? <StorageTab /> : tab === "care" ? <CareTab /> : <AutomationTab />}
      </div>
    </div>
  );
}
