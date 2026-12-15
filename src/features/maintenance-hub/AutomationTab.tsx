import {
  ArrowRight,
  CloudUpload,
  FlaskConical,
  Gauge,
  History,
  ListChecks,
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
} from "@/app/automation";
import { formatAgo } from "@/app/cloud";
import { useLibrary } from "@/app/library";
import { torrentStateText, useTorrents } from "@/app/torrents";
import { VantaLoader } from "@/components/brand/VantaLoader";
import { Button } from "@/components/ui/button";
import { Panel, PanelHeader } from "@/components/ui/panel";
import { Select } from "@/components/ui/select";
import { Switch } from "@/components/ui/switch";
import type { AutomationAction, AutomationLog, AutomationRule, AutomationTemplate, AutomationTrigger, DryRun } from "@/lib/tauri";
import { cn } from "@/lib/utils";
import { useT } from "@/i18n";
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
  const creating = useHub((s) => s.ruleDialog);
  const setCreating = useHub((s) => s.setRuleDialog);
  const names = new Set(rules?.map((r) => r.name));

  return (
    <div className="mt-6 flex flex-col gap-3">
      <EngineBand />

      <div className="grid grid-cols-12 gap-3">
        <Panel className="col-span-12 @4xl:col-span-7">
          <PanelHeader
            icon={ListChecks}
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

        <Panel className="col-span-12 @4xl:col-span-5">
          <PanelHeader icon={History} title={a.recentRuns} />
          {logs.length === 0 ? (
            <p className="px-5 pt-2 pb-5 text-[13px] leading-relaxed text-muted-foreground">
              {a.noLogs}
            </p>
          ) : (
            <ol className="px-5 pt-1 pb-4">
              {logs.slice(0, LOGS_SHOWN).map((l) => (
                <LogRow key={l.id} log={l} />
              ))}
            </ol>
          )}
        </Panel>
      </div>

      {/* The user's own rules come first; the ready-made ones are there to add from. */}
      <h2 className="mt-3 text-[13px] font-medium text-foreground">{a.readyRules}</h2>
      <section aria-label={a.readyRules} className="grid grid-cols-1 gap-3 @3xl:grid-cols-2 @5xl:grid-cols-4">
        {TEMPLATES.map((t) => (
          <TemplateTile key={t.id} template={t} added={t.game !== "required" && names.has(TEMPLATE_RULE_NAMES[t.id])} />
        ))}
      </section>

      <RuleDialog open={creating} onOpenChange={setCreating} />
    </div>
  );
}

/**
 * One line: `Motor Etkin · 2 Aktif Kural · Güç Planı: Dengeli · Torrent:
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
    <div role="status" className="card-edge flex min-w-0 items-center gap-3 rounded-[14px] border border-card-border bg-surface px-5 py-3">
      <span aria-hidden className={cn("size-2 shrink-0 rounded-full", enabled > 0 ? "bg-brand-alt" : "bg-faint", inForce > 0 && "live-dot")} />
      <p className="numeric min-w-0 shrink truncate text-[13px] text-foreground">
        {engineBand({ activeRules: enabled, powerPlan: status?.powerPlan ?? null, torrent: torrentStateText(rows) })}
      </p>
      {inForce > 0 ? (
        <span className="numeric shrink-0 rounded-md border border-brand/35 bg-brand/10 px-1.5 py-0.5 text-[12px] font-medium text-foreground">{a.inForce(inForce)}</span>
      ) : null}
      {last ? (
        <p className="ml-auto hidden min-w-0 items-baseline gap-2 text-[12px] text-muted-foreground @4xl:flex" title={last.message}>
          <span className="shrink-0 text-faint">{a.last}</span>
          <span className="min-w-0 truncate">{last.ruleName !== null ? ruleDisplayName(last.ruleName) : last.event}</span>
          <span className="numeric shrink-0 text-faint">{formatAgo(last.at)}</span>
        </p>
      ) : null}
    </div>
  );
}

/** `Tetikleyici [Oyun açılınca] → Aksiyon [Güç: Yüksek Performans] → Geri alma [Kapanınca geri al]`. */
function FlowChips({ trigger, action }: { trigger: AutomationTrigger; action: AutomationAction }) {
  const a = useT().automation.tab;
  const flow = ruleFlow(trigger, action);
  return (
    <p className="flex flex-wrap items-end gap-x-1.5 gap-y-2" aria-label={a.flowLabel(flow.trigger, flow.action, flow.undo)}>
      <FlowBadge label={a.trigger} text={flow.trigger} />
      <ArrowRight className="mb-1 size-3.5 shrink-0 text-faint" aria-hidden />
      <FlowBadge label={a.action} text={flow.action} accent />
      {flow.undo ? (
        <>
          <ArrowRight className="mb-1 size-3.5 shrink-0 text-faint" aria-hidden />
          <FlowBadge label={a.undo} text={flow.undo} muted />
        </>
      ) : null}
    </p>
  );
}

function FlowBadge({ label, text, accent = false, muted = false }: { label: string; text: string; accent?: boolean; muted?: boolean }) {
  return (
    <span aria-hidden className="inline-flex min-w-0 flex-col gap-1">
      <span className="text-[10.5px] font-medium tracking-[0.06em] text-faint uppercase">{label}</span>
      <span
        className={cn(
          "truncate rounded-md border px-2 py-0.5 text-[12px]",
          accent ? "border-brand/35 bg-brand/10 text-foreground" : "border-card-border bg-elevated",
          muted ? "text-muted-foreground" : !accent && "text-foreground/90",
        )}
      >
        {text}
      </span>
    </span>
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
    <div className="card-edge flex flex-col rounded-[14px] border border-card-border bg-surface p-4">
      <Icon className="size-5 text-brand" strokeWidth={1.75} aria-hidden />
      <h3 className="mt-3 text-[14px] leading-snug font-medium text-foreground">{copy.name}</h3>
      <p className="mt-1 text-[13px] leading-relaxed text-muted-foreground">{copy.text}</p>
      <div className="mt-3">
        <FlowChips trigger={t.trigger} action={t.action} />
      </div>
      {t.game ? (
        <div className="mt-3">
          <Select
            aria-label={a.gameFor(copy.name)}
            value={gameId}
            onValueChange={setGameId}
            placeholder={a.pickGame}
            options={[...(t.game === "optional" ? [{ value: "", label: a.allGames }] : []), ...(games ?? []).map((g) => ({ value: g.id, label: g.title }))]}
          />
        </div>
      ) : null}
      <div className="mt-auto pt-4">
        <Button
          size="sm"
          variant={added ? "ghost" : "secondary"}
          disabled={added || needsPick}
          onClick={() => void addTemplate(t.id, t.game && gameId !== "" ? gameId : null)}
        >
          {added ? a.added : needsPick ? a.pickGameFirst : a.addOneClick}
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
              <span className="inline-flex items-center gap-1.5 rounded-md border border-brand/35 bg-brand/10 px-1.5 py-0.5 text-[11px] font-medium text-foreground">
                <span aria-hidden className="live-dot size-1.5 rounded-full bg-brand-alt" />
                {a.live}
              </span>
            ) : null}
          </p>
          <p className="mt-0.5 text-[12px] leading-relaxed text-muted-foreground">
            {triggerLabel(rule.trigger)}
            {rule.trigger === "allDownloadsCompleted" ? "" : ` (${rule.gameId === null ? a.anyGame : (rule.gameTitle ?? a.deletedGame)})`}:{" "}
            {describeAction(rule.action)}
            {revertsOnExit(rule.action) ? <span className="text-faint">{a.revertsNote}</span> : null}
          </p>
          <div className="mt-2.5">
            <FlowChips trigger={rule.trigger} action={rule.action} />
          </div>
        </div>
        <div className="flex shrink-0 items-center gap-1">
          <Button size="sm" variant="ghost" disabled={testing} onClick={() => void test()} title={a.testTitle}>
            {testing ? <VantaLoader tone="mono" /> : <FlaskConical aria-hidden />}
            {testing ? a.testing : a.test}
          </Button>
          {confirm ? (
            <>
              <Button size="sm" variant="ghost" onClick={() => setConfirm(false)}>
                {t.common.cancel}
              </Button>
              <Button size="sm" variant="secondary" onClick={() => void removeRule(rule.id)}>
                {a.delete}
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
            {l.ok ? <Check className="mt-0.5 size-3.5 shrink-0 text-brand-alt" aria-hidden /> : <X className="mt-0.5 size-3.5 shrink-0 text-warning" aria-hidden />}
            <span>{l.text}</span>
          </li>
        ))}
      </ul>
    </div>
  );
}

const OUTCOME_DOT: Record<AutomationLog["outcome"], string> = {
  ok: "bg-brand-alt",
  skipped: "bg-faint",
  failed: "bg-destructive",
};

function LogRow({ log }: { log: AutomationLog }) {
  const outcomes = useT().automation.tab.outcomes;
  return (
    <li className="flex gap-3 border-t border-hairline py-2.5 first:border-t-0">
      <span aria-hidden className={cn("mt-1.5 size-1.5 shrink-0 rounded-full", OUTCOME_DOT[log.outcome])} />
      <div className="min-w-0 flex-1">
        <p className="flex items-baseline gap-2 text-[13px]">
          <span className="min-w-0 truncate text-foreground">{log.event}</span>
          <span className="numeric ml-auto shrink-0 text-[12px] text-faint">{formatAgo(log.at)}</span>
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
