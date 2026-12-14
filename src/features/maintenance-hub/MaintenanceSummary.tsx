import { ArrowRight, Wrench } from "lucide-react";
import { useEffect, useState } from "react";
import { useAutomation } from "@/app/automation";
import { formatAgo } from "@/app/cloud";
import { Button } from "@/components/ui/button";
import { Panel, PanelHeader } from "@/components/ui/panel";
import { type Drive, ipc } from "@/lib/tauri";
import { DriveBar } from "./DriveBar";
import { openHub } from "./hub-store";

/** Overview card: the system drive, active rules and the last automation run. */
export function MaintenanceSummaryCard() {
  const rules = useAutomation((s) => s.rules);
  const lastLog = useAutomation((s) => s.logs[0] ?? null);
  const [system, setSystem] = useState<Drive | null>(null);

  useEffect(() => {
    let cancelled = false;
    // Totals only: the overview never waits for folders to be measured.
    ipc.storage
      .drives(false)
      .then((drives) => {
        if (!cancelled) setSystem(drives.find((d) => d.isSystem) ?? drives[0] ?? null);
      })
      .catch(() => {});
    return () => {
      cancelled = true;
    };
  }, []);

  const active = rules?.filter((r) => r.enabled).length ?? 0;

  return (
    <Panel className="flex-1">
      <PanelHeader
        icon={Wrench}
        title="Bakım & Otomasyon"
        aside={
          <Button size="sm" variant="ghost" onClick={() => openHub("storage")}>
            Aç
            <ArrowRight aria-hidden />
          </Button>
        }
      />
      <div className="grid grid-cols-1 gap-x-8 gap-y-4 px-5 pt-3 pb-5 @3xl:grid-cols-[minmax(0,1.4fr)_minmax(0,1fr)]">
        {system ? <DriveBar drive={system} compact /> : <p className="text-[13px] text-muted-foreground">Sürücü okunuyor…</p>}
        <button
          type="button"
          onClick={() => openHub("automation")}
          className="min-w-0 rounded-lg text-left outline-none focus-visible:ring-2 focus-visible:ring-ring"
        >
          <p className="text-[13px] text-foreground">
            <span className="numeric">{active}</span> etkin otomasyon kuralı
          </p>
          <p className="mt-0.5 truncate text-[12px] text-muted-foreground">
            {lastLog ? `${lastLog.event}, ${formatAgo(lastLog.at)}` : "Henüz çalışan kural yok"}
          </p>
        </button>
      </div>
    </Panel>
  );
}
