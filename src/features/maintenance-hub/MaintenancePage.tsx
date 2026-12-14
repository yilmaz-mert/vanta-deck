import { PageHeader } from "@/components/ui/page-header";
import { Segmented } from "@/components/ui/segmented";
import { AutomationTab } from "./AutomationTab";
import { CareTab } from "./CareTab";
import { HUB_TABS, useHub } from "./hub-store";
import { StorageTab } from "./StorageTab";

/** Bakım & Otomasyon: disk usage, runtimes and caches, event rules. */
export function MaintenancePage() {
  const tab = useHub((s) => s.tab);
  const setTab = useHub((s) => s.setTab);
  return (
    <>
      <PageHeader
        title="Bakım & Otomasyon"
        description="Diskte ne yer kaplıyor, oyunların istediği bileşenler kurulu mu, oyun açılınca ne olsun."
        actions={<Segmented label="Bölüm" options={HUB_TABS} value={tab} onChange={setTab} />}
      />
      {tab === "storage" ? <StorageTab /> : tab === "care" ? <CareTab /> : <AutomationTab />}
    </>
  );
}
