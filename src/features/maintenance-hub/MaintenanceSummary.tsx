import { ArrowRight, HardDrive, TriangleAlert, Wrench, Zap } from "lucide-react";
import { type ReactNode, useEffect } from "react";
import { useAutomation } from "@/app/automation";
import { formatAgo } from "@/app/cloud";
import { formatBytes } from "@/app/library";
import { Button } from "@/components/ui/button";
import { Panel, PanelHeader } from "@/components/ui/panel";
import { cleanableSplit, runtimeReadiness } from "./care";
import { DriveBar } from "./DriveBar";
import { isCrowded } from "./disk";
import { openHub } from "./hub-store";
import { ensureDriveTotals, ensureSystemScan, loadMaintenanceStats, useSystem } from "./system-store";

/** Overview card: every fixed drive as a compact bar, with a warning from 85 % in use. */
export function DrivesSummaryCard() {
  const drives = useSystem((s) => s.drives);
  useEffect(() => ensureDriveTotals(), []);
  const crowded = drives?.filter(isCrowded).length ?? 0;

  return (
    <Panel className="flex-1">
      <PanelHeader
        icon={HardDrive}
        title="Tüm sürücüler"
        aside={
          <Button size="sm" variant="ghost" onClick={() => openHub("storage")}>
            Depolama
            <ArrowRight aria-hidden />
          </Button>
        }
      />
      <div className="flex flex-col gap-4 px-5 pt-3 pb-5">
        {drives === null ? (
          <p className="text-[13px] text-muted-foreground">Sürücüler okunuyor…</p>
        ) : drives.length === 0 ? (
          <p className="text-[13px] text-muted-foreground">Sabit sürücü bulunamadı.</p>
        ) : (
          drives.map((d) => <DriveBar key={d.mount} drive={d} compact />)
        )}
      </div>
      {crowded > 0 ? (
        <p className="mt-auto flex items-center gap-2 border-t border-hairline px-5 py-3 text-[12px] text-warning">
          <TriangleAlert className="size-3.5 shrink-0" aria-hidden />
          <span>
            <span className="numeric">{crowded}</span> sürücü %85'in üzerinde dolu
          </span>
        </p>
      ) : null}
    </Panel>
  );
}

/** Overview card: system health (runtimes, what could be cleaned) and the automation rules. */
export function MaintenanceSummaryCard() {
  const rules = useAutomation((s) => s.rules);
  const lastLog = useAutomation((s) => s.logs[0] ?? null);
  const care = useSystem((s) => s.care);
  const stats = useSystem((s) => s.stats);
  const status = useAutomation((s) => s.status);
  const sysReadiness = useSystem((s) => s.readiness);

  useEffect(() => {
    ensureSystemScan();
    loadMaintenanceStats();
  }, []);

  const enabled = rules?.filter((r) => r.enabled) ?? [];
  const inForce = enabled.filter((r) => status?.activeRuleIds.includes(r.id));
  const runtimes = care ? runtimeReadiness(care.runtimes) : null;
  const split = care ? cleanableSplit(care.caches) : null;
  const powerPlan = status?.powerPlan ?? sysReadiness?.powerPlan ?? null;

  return (
    <Panel className="flex-1">
      <PanelHeader
        icon={Wrench}
        title="Bakım & Otomasyon"
        aside={
          <Button size="sm" variant="ghost" onClick={() => openHub("care")}>
            Aç
            <ArrowRight aria-hidden />
          </Button>
        }
      />
      <div className="flex flex-1 flex-col gap-4 px-5 pt-3 pb-4">
        <p className="flex items-center gap-2 text-[13px] text-muted-foreground">
          <Zap className="size-4 shrink-0 text-brand" aria-hidden />
          Güç planı:
          <span className="truncate text-foreground">{powerPlan ?? "okunuyor…"}</span>
        </p>
        <dl className="grid grid-cols-1 gap-x-6 gap-y-4 @md:grid-cols-2">
          <Fact term="Çalışma zamanları" onOpen={() => openHub("care")}>
            {runtimes ? (
              <>
                <span className="numeric">
                  {runtimes.ready}/{runtimes.total}
                </span>{" "}
                <span className="text-muted-foreground">Hazır</span>
                {runtimes.missing > 0 ? <span className="numeric ml-2 text-[12px] text-warning">{runtimes.missing} eksik</span> : null}
              </>
            ) : (
              <span className="text-muted-foreground">Taranıyor…</span>
            )}
          </Fact>
          <Fact term="Temizlenebilir alan" onOpen={() => openHub("care")}>
            {split ? <span className="numeric">{formatBytes(split.safe + split.shader)}</span> : <span className="text-muted-foreground">Taranıyor…</span>}
          </Fact>
        </dl>
        {split ? (
          <p className="text-[12px] text-muted-foreground">
            Geçici: <span className="numeric text-foreground">{formatBytes(split.safe)}</span>
            <span className="mx-2 text-faint">·</span>
            Gölgelendirici: <span className="numeric text-foreground">{formatBytes(split.shader)}</span>
          </p>
        ) : null}
      </div>
      <p className="mt-auto flex flex-wrap items-center gap-x-2 border-t border-hairline px-5 py-3 text-[12px] text-muted-foreground">
        {/* One status line instead of three: what is in force, else the last run, else how many wait. */}
        <button
          type="button"
          onClick={() => openHub("automation")}
          title="Otomasyon kuralları"
          className="min-w-0 truncate rounded text-left outline-none hover:text-foreground hover:underline focus-visible:ring-2 focus-visible:ring-ring"
        >
          {ruleStatus(enabled.map((r) => r.name), inForce.map((r) => r.name), lastLog ? `${lastLog.event}, ${formatAgo(lastLog.at)}` : null)}
        </button>
        {stats && stats.totalFreedBytes > 0 ? (
          <span className="ml-auto shrink-0">
            Kurtarılan: <span className="numeric text-foreground">{formatBytes(stats.totalFreedBytes)}</span>
          </span>
        ) : null}
      </p>
    </Panel>
  );
}

/** The card's single rules line. */
function ruleStatus(enabled: readonly string[], inForce: readonly string[], lastRun: string | null): string {
  if (inForce.length > 0) return `Devrede: ${inForce.join(", ")}`;
  if (lastRun !== null) return `Son kural: ${lastRun}`;
  if (enabled.length > 0) return `${enabled.length} kural tetik bekliyor`;
  return "Etkin kural yok";
}

function Fact({ term, onOpen, children }: { term: string; onOpen: () => void; children: ReactNode }) {
  return (
    <div className="min-w-0">
      <dt className="text-[12px] text-faint">{term}</dt>
      <dd className="mt-1">
        <button
          type="button"
          onClick={onOpen}
          className="rounded text-left text-[18px] leading-tight font-semibold tracking-[-0.01em] text-foreground outline-none hover:underline focus-visible:ring-2 focus-visible:ring-ring"
        >
          {children}
        </button>
      </dd>
    </div>
  );
}
