import { Fan, RefreshCw, ShieldCheck } from "lucide-react";
import { useEffect } from "react";
import { VantaLoader } from "@/components/brand/VantaLoader";
import { PageHeader } from "@/components/ui/page-header";
import { StripAction, TAB_BADGE, TabStrip } from "@/components/ui/tab-strip";
import { useT } from "@/i18n";
import { DnsTab } from "./DnsTab";
import { loadDns, loadServices, NETWORK_TABS, type NetworkTab, useNetwork } from "./network-store";
import { ServiceCard } from "./ServiceCard";

/** Ağ & Fanlar: encrypted DNS now; the DPI engine and the fan service report their state here. */
export function NetworkPage() {
  const m = useT();
  const t = m.network;
  const tab = useNetwork((s) => s.tab);
  const setTab = useNetwork((s) => s.setTab);
  const loading = useNetwork((s) => s.loading);
  const changing = useNetwork((s) => s.changing !== null);
  const services = useNetwork((s) => s.services);

  // Adapters come and go: read them again at every visit.
  useEffect(() => {
    void loadDns();
    void loadServices();
  }, []);

  const badge = (id: NetworkTab) => {
    const status = id === "dpi" ? services?.dpi : id === "fans" ? services?.fan : undefined;
    return status ? <span className={`${TAB_BADGE} border border-hairline text-faint`}>{t.states[status.state]}</span> : null;
  };

  return (
    <div className="flex min-h-0 flex-1 flex-col">
      <PageHeader title={m.shell.pages["network-fan"]} description={t.description} />
      <TabStrip
        idPrefix="network"
        label={t.tabsLabel}
        tabs={NETWORK_TABS.map((id) => ({ id, label: t.tabs[id], badge: badge(id) }))}
        value={tab}
        onChange={setTab}
      >
        {tab === "dns" ? (
          <StripAction variant="ghost" disabled={loading || changing} onClick={() => void loadDns()} label={loading ? t.refreshing : t.refresh}>
            {loading ? <VantaLoader tone="mono" /> : <RefreshCw aria-hidden />}
          </StripAction>
        ) : null}
      </TabStrip>
      <div id="network-panel" role="tabpanel" aria-labelledby={`network-tab-${tab}`} className="flex min-h-0 flex-1 flex-col pt-5">
        {tab === "dns" ? (
          <DnsTab />
        ) : tab === "dpi" ? (
          <ServiceCard icon={ShieldCheck} copy={t.dpi} status={services?.dpi ?? null} />
        ) : (
          <ServiceCard icon={Fan} copy={t.fans} status={services?.fan ?? null} />
        )}
      </div>
    </div>
  );
}
