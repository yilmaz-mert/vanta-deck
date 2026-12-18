import { ArrowRight, TriangleAlert, Zap } from "lucide-react";
import { type ReactNode, useEffect } from "react";
import { ruleDisplayName, useAutomation } from "@/app/automation";
import { formatAgo } from "@/app/cloud";
import { formatBytes } from "@/app/library";
import { Button } from "@/components/ui/button";
import { Panel, PanelHeader } from "@/components/ui/panel";
import { getT, useT } from "@/i18n";
import { Rich } from "@/i18n/rich";
import { powerPlanName } from "@/lib/power-plan";
import { cn } from "@/lib/utils";
import { cleanableSplit, runtimeReadiness } from "./care";
import { DriveBar } from "./DriveBar";
import { isCrowded } from "./disk";
import { openHub } from "./hub-store";
import { ensureDriveTotals, ensureSystemScan, loadMaintenanceStats, useSystem } from "./system-store";

/** Overview card: every fixed drive as a compact bar, with a warning from 85 % in use. */
export function DrivesSummaryCard() {
  const m = useT().maintenance;
  const drives = useSystem((s) => s.drives);
  useEffect(() => ensureDriveTotals(), []);
  const crowded = drives?.filter(isCrowded).length ?? 0;

  return (
    <Panel className="flex-1">
      <PanelHeader
        title={m.summary.allDrives}
        aside={
          <Button size="sm" variant="ghost" onClick={() => openHub("storage")}>
            {m.summary.storage}
            <ArrowRight aria-hidden />
          </Button>
        }
      />
      <div className="flex flex-col gap-4 px-5 pt-3 pb-5">
        {drives === null ? (
          <p className="text-[13px] text-muted-foreground">{m.storage.drivesReading}</p>
        ) : drives.length === 0 ? (
          <p className="text-[13px] text-muted-foreground">{m.storage.noDrives}</p>
        ) : (
          drives.map((d) => <DriveBar key={d.mount} drive={d} />)
        )}
      </div>
      {crowded > 0 ? (
        <p className="mt-auto flex items-center gap-2 border-t border-hairline px-5 py-3 text-[12px] text-warning">
          <TriangleAlert className="size-3.5 shrink-0" aria-hidden />
          <span>
            <Rich text={m.summary.crowded(crowded)} values={{ count: <span className="numeric">{crowded}</span> }} />
          </span>
        </p>
      ) : null}
    </Panel>
  );
}

/** Overview card: system health (runtimes, what could be cleaned) and the automation rules. */
export function MaintenanceSummaryCard() {
  const t = useT();
  const m = t.maintenance;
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
  const powerPlan = powerPlanName(status?.powerPlan ?? sysReadiness?.powerPlan);

  return (
    <Panel className="flex-1">
      <PanelHeader
        title={m.title}
        aside={
          <Button size="sm" variant="ghost" onClick={() => openHub("care")}>
            {m.summary.open}
            <ArrowRight aria-hidden />
          </Button>
        }
      />
      <div className="flex flex-1 flex-col gap-4 px-5 pt-3 pb-4">
        <p className="flex items-center gap-2 text-[13px] text-muted-foreground">
          <Zap className="size-4 shrink-0 text-brand" aria-hidden />
          {m.summary.powerPlan}
          <span className="truncate text-foreground">{powerPlan ?? m.summary.reading}</span>
        </p>
        <dl className="grid grid-cols-1 gap-x-6 gap-y-4 @md:grid-cols-2">
          <Fact term={m.care.runtimes} onOpen={() => openHub("care")}>
            {runtimes ? (
              <>
                <span className="numeric">
                  {runtimes.ready}/{runtimes.total}
                </span>{" "}
                <span className="text-muted-foreground">{m.care.ready}</span>
                {runtimes.missing > 0 ? <span className="numeric ml-2 text-[12px] text-warning">{m.care.missingCount(runtimes.missing)}</span> : null}
              </>
            ) : (
              <span className="text-muted-foreground">{m.scanning}</span>
            )}
          </Fact>
          <Fact term={m.care.cleanable} onOpen={() => openHub("care")}>
            {split ? <span className="numeric">{formatBytes(split.safe + split.shader)}</span> : <span className="text-muted-foreground">{m.scanning}</span>}
          </Fact>
        </dl>
        {split ? (
          <p className="text-[12px] text-muted-foreground">
            {m.summary.temp} <span className="numeric text-foreground">{formatBytes(split.safe)}</span>
            <span className="mx-2 text-faint">·</span>
            {m.summary.shader} <span className="numeric text-foreground">{formatBytes(split.shader)}</span>
          </p>
        ) : null}
      </div>
      <p className="mt-auto flex flex-wrap items-center gap-x-2 border-t border-hairline px-5 py-3 text-[12px] text-muted-foreground">
        {/* One status line instead of three: what is in force, else the last run, else how many wait. */}
        <button
          type="button"
          onClick={() => openHub("automation")}
          title={m.commands.automation}
          className={cn(
            "min-w-0 truncate rounded text-left tabular-nums outline-none hover:text-foreground hover:underline focus-visible:ring-2 focus-visible:ring-ring",
            // Until the rules are read, "no rules" would be a guess (its room stays).
            rules === null && "invisible",
          )}
        >
          {ruleStatus(enabled.map((r) => ruleDisplayName(r.name)), inForce.map((r) => ruleDisplayName(r.name)), lastLog ? `${lastLog.event}, ${formatAgo(lastLog.at)}` : null)}
        </button>
        {stats && stats.totalFreedBytes > 0 ? (
          <span className="ml-auto shrink-0">
            {m.summary.freed} <span className="numeric text-foreground">{formatBytes(stats.totalFreedBytes)}</span>
          </span>
        ) : null}
      </p>
    </Panel>
  );
}

/** The card's single rules line. */
function ruleStatus(enabled: readonly string[], inForce: readonly string[], lastRun: string | null): string {
  const s = getT().maintenance.summary;
  if (inForce.length > 0) return s.inForce(inForce.join(", "));
  if (lastRun !== null) return s.lastRule(lastRun);
  if (enabled.length > 0) return s.waiting(enabled.length);
  return s.noRules;
}

function Fact({ term, onOpen, children }: { term: string; onOpen: () => void; children: ReactNode }) {
  return (
    <div className="min-w-0">
      <dt className="text-[12px] text-faint">{term}</dt>
      <dd className="mt-1">
        <button
          type="button"
          onClick={onOpen}
          className="rounded text-left text-[20px] leading-tight font-semibold tracking-[-0.01em] text-foreground outline-none hover:underline focus-visible:ring-2 focus-visible:ring-ring"
        >
          {children}
        </button>
      </dd>
    </div>
  );
}
