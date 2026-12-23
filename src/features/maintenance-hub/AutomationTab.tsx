import {
  ArrowRight,
  CloudUpload,
  FlaskConical,
  Gauge,
  Moon,
  PauseCircle,
  Plus,
  Swords,
  Trash2,
  Zap,
  BellRing,
  Check,
  X,
  type LucideIcon,
} from "lucide-react";
import { useState } from "react";
import {
  addTemplate,
  engineBand,
  removeRule,
  revertsOnExit,
  ruleDisplayName,
  TEMPLATE_RULE_NAMES,
  ruleFlow,
  setRuleEnabled,
  testRule,
  triggerLabel,
  describeAction,
  useAutomation,
  useAutomationStatus,
} from "@/app/automation";
import { formatAgo } from "@/app/cloud";
import { useLibrary } from "@/app/library";
import { torrentStateText, useTorrents } from "@/app/torrents";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { BusyButton } from "@/components/ui/busy-button";
import { CARD, Panel, PanelHeader } from "@/components/ui/panel";
import { Select } from "@/components/ui/select";
import { StatusDot, type StatusTone } from "@/components/ui/status-dot";
import { Switch } from "@/components/ui/switch";
import type { AutomationAction, AutomationLog, AutomationRule, AutomationTemplate, AutomationTrigger, DryRun } from "@/lib/tauri";
import { cn } from "@/lib/utils";
import { useT } from "@/i18n";
import { Dot, Dotted } from "@/i18n/rich";
import { powerPlanName } from "@/lib/power-plan";
import { useHub } from "./hub-store";
import { RuleDialog } from "./RuleDialog";

interface TemplateCard {
  id: AutomationTemplate;
  icon: LucideIcon;
  trigger: AutomationTrigger;
  action: AutomationAction;
  /** "required": a game must be picked; "optional": it narrows the rule; none: any game / no game. */
  game?: "required" | "optional";
}

// Display copy lives in the dictionary; the stored rule names are `TEMPLATE_RULE_NAMES`.
const TEMPLATES: readonly TemplateCard[] = [
  {
    id: "pauseDownloads",
    icon: PauseCircle,
    trigger: "gameLaunched",
    action: { kind: "pauseDownloads" },
  },
  {
    id: "highPerformance",
    icon: Zap,
    trigger: "gameLaunched",
    action: { kind: "powerPlan", plan: "highPerformance" },
  },
  {
    id: "limitDownloads",
    icon: Gauge,
    trigger: "gameLaunched",
    action: { kind: "limitDownloads", kbps: 1024 },
  },
  {
    id: "competitivePause",
    icon: Swords,
    trigger: "gameLaunched",
    action: { kind: "pauseDownloads" },
    game: "required",
  },
  {
    id: "competitiveLimit",
    icon: Swords,
    trigger: "gameLaunched",
    action: { kind: "limitDownloads", kbps: 512 },
    game: "required",
  },
  {
    id: "cloudSaveOnExit",
    icon: CloudUpload,
    trigger: "gameExited",
    action: { kind: "cloudBackup" },
    game: "optional",
  },
  {
    id: "notifyWhenDownloadsDone",
    icon: BellRing,
    trigger: "allDownloadsCompleted",
    action: { kind: "notify" },
  },
  {
    id: "sleepWhenDownloadsDone",
    icon: Moon,
    trigger: "allDownloadsCompleted",
    action: { kind: "systemSleep" },
  },
];

const LOGS_SHOWN = 30;

export function AutomationTab() {
  const a = useT().automation.tab;
  const rules = useAutomation((s) => s.rules);
  const logs = useAutomation((s) => s.logs);
  // The band and each rule's "in force" read it.
  useAutomationStatus();
  const creating = useHub((s) => s.ruleDialog);
  const setCreating = useHub((s) => s.setRuleDialog);
  const names = new Set(rules?.map((r) => r.name));

  return (
    <div className="flex flex-col gap-3">
      <EngineBand />

      <div className="grid grid-cols-12 gap-3">
        <Panel className="col-span-12 @4xl:col-span-7">
          <PanelHeader
            title={a.rules}
            aside={
              <Button size="sm" variant="ghost" onClick={() => setCreating(true)}>
                <Plus aria-hidden />
                {a.newRule}
              </Button>
            }
          />
          {rules === null ? (
            <p className="px-5 pt-2 pb-5 text-[13px] text-muted-foreground">{a.loadingRules}</p>
          ) : rules.length === 0 ? (
            <p className="px-5 pt-2 pb-5 text-[13px] leading-relaxed text-muted-foreground">
              {a.noRules}
            </p>
          ) : (
            <ul className="flex flex-col gap-2 px-3 pt-1 pb-3">
              {rules.map((r) => (
                <RuleRow key={r.id} rule={r} />
              ))}
            </ul>
          )}
        </Panel>

        {logs.length === 0 ? (
          <Panel className="col-span-12 @4xl:col-span-5">
            <PanelHeader title={a.recentRuns} />
            {/* Rules and runs are read together: until then "no runs" would be a guess (its room stays). */}
            <p className={cn("px-5 pt-2 pb-5 text-[13px] leading-relaxed text-muted-foreground", rules === null && "invisible")}>{a.noLogs}</p>
          </Panel>
        ) : (
          // As tall as the rules beside it (360 px at least), never taller: the panel is out of the flow and its list scrolls.
          <div className="relative col-span-12 min-h-[360px] @4xl:col-span-5">
            <Panel className="absolute inset-0">
              <PanelHeader className="shrink-0" title={a.recentRuns} />
              <ol className="mb-2 min-h-0 flex-1 overflow-y-auto px-5 pt-1">
                {logs.slice(0, LOGS_SHOWN).map((l) => (
                  <LogRow key={l.id} log={l} />
                ))}
              </ol>
            </Panel>
          </div>
        )}
      </div>

      {/* The user's own rules come first; the ready-made ones are there to add from. */}
      <h2 className="mt-3 text-[15px] font-semibold tracking-[-0.01em] text-foreground">{a.readyRules}</h2>
      <section aria-label={a.readyRules} className="grid grid-cols-1 gap-3 @3xl:grid-cols-2 @6xl:grid-cols-3">
        {TEMPLATES.map((t) => (
          <TemplateTile key={t.id} template={t} added={t.game !== "required" && names.has(TEMPLATE_RULE_NAMES[t.id])} />
        ))}
      </section>

      <RuleDialog open={creating} onOpenChange={setCreating} />
    </div>
  );
}

/**
 * One line: `Motor etkin · 2 aktif kural · Güç planı: Dengeli · Torrent:
 * boşta`, then (right) how many rules hold something now and the last thing
 * the engine did. The dot breathes (opacity only) while a rule is in force.
 */
function EngineBand() {
  const a = useT().automation.tab;
  const rules = useAutomation((s) => s.rules);
  const status = useAutomation((s) => s.status);
  const last = useAutomation((s) => s.logs[0] ?? null);
  const rows = useTorrents((s) => s.rows);
  const enabled = rules?.filter((r) => r.enabled).length ?? 0;
  const inForce = status?.activeRuleIds.length ?? 0;
  return (
    <div role="status" className={cn(CARD, "flex min-w-0 items-center gap-3 px-5 py-3")}>
      {inForce > 0 ? <span aria-hidden className="live-dot size-2 shrink-0 rounded-full bg-brand" /> : <StatusDot tone={enabled > 0 ? "ok" : "idle"} />}
      <p className="tabular-nums min-w-0 shrink truncate text-[13px] text-foreground">
        <Dotted text={engineBand({ activeRules: enabled, powerPlan: powerPlanName(status?.powerPlan), torrent: torrentStateText(rows) })} />
      </p>
      {inForce > 0 ? (
        <Badge tone="live" className="tabular-nums">{a.inForce(inForce)}</Badge>
      ) : null}
      {last ? (
        <p className="ml-auto hidden min-w-0 items-baseline gap-2 text-[12px] text-muted-foreground @4xl:flex" title={last.message}>
          <span className="shrink-0 text-faint">{a.last}</span>
          <span className="min-w-0 truncate">{last.ruleName !== null ? ruleDisplayName(last.ruleName) : last.event}</span>
          <span className="tabular-nums shrink-0 text-faint">{formatAgo(last.at)}</span>
        </p>
      ) : null}
    </div>
  );
}

/** `Oyun açılır → İndirmeleri duraklat · Kapanınca geri al`: one line where it fits. */
function FlowLine({ trigger, action }: { trigger: AutomationTrigger; action: AutomationAction }) {
  const a = useT().automation.tab;
  const flow = ruleFlow(trigger, action);
  return (
    <p className="text-[12px] leading-relaxed text-muted-foreground">
      <span className="sr-only">{a.flowLabel(flow.trigger, flow.action, flow.undo)}</span>
      <span aria-hidden>
        {flow.trigger}
        <ArrowRight className="mx-1.5 inline size-3.5 align-[-0.2em] text-faint" />
        {/* The step is a short chip: the line breaks at the arrow, never inside `Güç: Yüksek Performans`. */}
        <span className="font-medium whitespace-nowrap text-foreground">{flow.action}</span>
        {flow.undo ? <span className="whitespace-nowrap text-faint"><Dot />{flow.undo}</span> : null}
      </span>
    </p>
  );
}

function TemplateTile({ template: t, added }: { template: TemplateCard; added: boolean }) {
  const automation = useT().automation;
  const a = automation.tab;
  const copy = automation.templates[t.id];
  const games = useLibrary((s) => s.games);
  const [gameId, setGameId] = useState("");
  const Icon = t.icon;
  const needsPick = t.game === "required" && gameId === "";
  return (
    <div className={cn(CARD, "flex min-w-0 flex-col p-5")}>
      <div className="flex items-start gap-2.5">
        <Icon className="mt-px size-[18px] shrink-0 text-brand" strokeWidth={1.75} aria-hidden />
        <h3 className="min-w-0 text-[13px] leading-snug font-medium text-foreground">{copy.name}</h3>
      </div>
      <p className="mt-2 text-[13px] leading-relaxed text-muted-foreground">{copy.text}</p>
      <div className="mt-3">
        <FlowLine trigger={t.trigger} action={t.action} />
      </div>
      {/* One row on every card, the picker beside its button: same height, same baseline. */}
      <div className="mt-auto flex items-center gap-2 pt-4">
        {t.game ? (
          <Select
            aria-label={a.gameFor(copy.name)}
            className="h-8 flex-1"
            value={gameId}
            onValueChange={setGameId}
            placeholder={a.pickGame}
            disabled={added}
            options={[...(t.game === "optional" ? [{ value: "", label: a.allGames }] : []), ...(games ?? []).map((g) => ({ value: g.id, label: g.title }))]}
          />
        ) : null}
        <Button
          size="sm"
          variant={added ? "ghost" : "secondary"}
          disabled={added || needsPick}
          onClick={() => void addTemplate(t.id, t.game && gameId !== "" ? gameId : null)}
        >
          {added ? a.added : t.game ? a.add : a.addOneClick}
        </Button>
      </div>
    </div>
  );
}

function RuleRow({ rule }: { rule: AutomationRule }) {
  const t = useT();
  const a = t.automation.tab;
  const name = ruleDisplayName(rule.name);
  const [confirm, setConfirm] = useState(false);
  const [testing, setTesting] = useState(false);
  const [dry, setDry] = useState<DryRun | null>(null);
  const live = useAutomation((s) => s.status?.activeRuleIds.includes(rule.id) ?? false);

  const test = async () => {
    setTesting(true);
    setDry(await testRule(rule.id));
    setTesting(false);
  };

  return (
    <li className={cn("rounded-xl border px-3.5 py-3 transition-colors", live ? "border-brand/45 bg-brand/[0.04]" : "border-card-border")}>
      <div className="flex items-start gap-3">
        <Switch
          className="mt-0.5"
          checked={rule.enabled}
          onCheckedChange={(on) => void setRuleEnabled(rule.id, on)}
          aria-label={a.toggle(name, rule.enabled)}
        />
        <div className={cn("min-w-0 flex-1", !rule.enabled && "opacity-60")}>
          <p className="flex flex-wrap items-center gap-2 text-[13px] font-medium text-foreground">
            {name}
            {live ? (
              <Badge tone="live" size="sm">
                <span aria-hidden className="live-dot size-1.5 rounded-full bg-brand" />
                {a.live}
              </Badge>
            ) : null}
          </p>
          <p className="mt-0.5 text-[12px] leading-relaxed text-muted-foreground">
            {triggerLabel(rule.trigger)}
            {rule.trigger === "allDownloadsCompleted" ? "" : ` (${rule.gameId === null ? a.anyGame : (rule.gameTitle ?? a.deletedGame)})`}:{" "}
            {describeAction(rule.action)}
            {revertsOnExit(rule.action) ? <span className="text-faint">{a.revertsNote}</span> : null}
          </p>
        </div>
        <div className="flex shrink-0 items-center gap-1">
          <BusyButton busy={testing} icon={<FlaskConical aria-hidden />} size="sm" variant="ghost" disabled={testing} onClick={() => void test()} title={a.testTitle}>
            {a.test}
          </BusyButton>
          {confirm ? (
            <>
              <Button size="sm" variant="danger" onClick={() => void removeRule(rule.id)}>
                {a.delete}
              </Button>
              {/* Where the trash button was: a double click on it deletes nothing. */}
              <Button size="sm" variant="ghost" onClick={() => setConfirm(false)}>
                {t.common.cancel}
              </Button>
            </>
          ) : (
            <Button size="icon" variant="ghost" aria-label={a.deleteRule(name)} title={a.delete} onClick={() => setConfirm(true)}>
              <Trash2 aria-hidden />
            </Button>
          )}
        </div>
      </div>
      {dry ? <DryRunNote dry={dry} onClose={() => setDry(null)} /> : null}
    </li>
  );
}

/** What a test found: nothing was changed. */
function DryRunNote({ dry, onClose }: { dry: DryRun; onClose: () => void }) {
  const a = useT().automation.tab;
  return (
    <div className={cn("mt-3 ml-12 rounded-lg border px-3 py-2.5", dry.ok ? "border-card-border" : "border-warning/35")}>
      <p className="flex items-center gap-2 text-[12px] font-medium text-foreground">
        <FlaskConical className="size-3.5 text-brand" aria-hidden />
        {a.dryTitle(dry.ok)}
        <button type="button" aria-label={a.closeDry} onClick={onClose} className="ml-auto grid size-5 place-items-center rounded text-faint hover:text-foreground">
          <X className="size-3.5" aria-hidden />
        </button>
      </p>
      <ul className="mt-1.5 flex flex-col gap-1">
        {dry.lines.map((l, i) => (
          <li key={i} className="flex items-start gap-2 text-[12px] leading-relaxed text-muted-foreground">
            {l.ok ? <Check className="mt-0.5 size-3.5 shrink-0 text-foreground" aria-hidden /> : <X className="mt-0.5 size-3.5 shrink-0 text-warning" aria-hidden />}
            <span>{l.text}</span>
          </li>
        ))}
      </ul>
    </div>
  );
}

const OUTCOME_TONE: Record<AutomationLog["outcome"], StatusTone> = { ok: "ok", skipped: "idle", failed: "error" };

function LogRow({ log }: { log: AutomationLog }) {
  const outcomes = useT().automation.tab.outcomes;
  return (
    <li className="flex gap-3 border-t border-hairline py-2.5 first:border-t-0">
      <StatusDot tone={OUTCOME_TONE[log.outcome]} className="mt-1.5" />
      <div className="min-w-0 flex-1">
        <p className="flex items-baseline gap-2 text-[13px]">
          <span className="min-w-0 truncate text-foreground">{log.event}</span>
          <span className="tabular-nums ml-auto shrink-0 text-[12px] text-faint">{formatAgo(log.at)}</span>
        </p>
        <p className="mt-0.5 text-[12px] leading-relaxed text-muted-foreground">
          <span className="sr-only">{outcomes[log.outcome]}: </span>
          {log.ruleName ? <span className="text-foreground/80">{ruleDisplayName(log.ruleName)}: </span> : null}
          {log.message}
        </p>
      </div>
    </li>
  );
}
