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
  ruleFlow,
  setRuleEnabled,
  testRule,
  TRIGGER_LABELS,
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
import { useHub } from "./hub-store";
import { RuleDialog } from "./RuleDialog";

interface TemplateCard {
  id: AutomationTemplate;
  name: string;
  icon: LucideIcon;
  text: string;
  trigger: AutomationTrigger;
  action: AutomationAction;
  /** "required": a game must be picked; "optional": it narrows the rule; none: any game / no game. */
  game?: "required" | "optional";
}

// Names mirror `Template::input` in Rust (a template counts as added when a rule has its name).
const TEMPLATES: readonly TemplateCard[] = [
  {
    id: "pauseDownloads",
    name: "Oyun Modu: İndirmeleri Duraklat",
    icon: PauseCircle,
    text: "Oyun açılınca çalışan indirmeler durur, kapanınca yalnızca onlar sürer.",
    trigger: "gameLaunched",
    action: { kind: "pauseDownloads" },
  },
  {
    id: "highPerformance",
    name: "Oyun Modu: Yüksek Performans Güç Planı",
    icon: Zap,
    text: "Oyun boyunca Yüksek Performans planı; kapanınca önceki plan geri gelir.",
    trigger: "gameLaunched",
    action: { kind: "powerPlan", plan: "highPerformance" },
  },
  {
    id: "limitDownloads",
    name: "Düşük Ping: İndirmeleri 1 MB/sn Sınırla",
    icon: Gauge,
    text: "İndirmeler sürer ama bağlantıyı boğmaz; oyun kapanınca kayıtlı sınır döner.",
    trigger: "gameLaunched",
    action: { kind: "limitDownloads", kbps: 1024 },
  },
  {
    id: "competitivePause",
    name: "Rekabetçi Mod: İndirmeleri Duraklat",
    icon: Swords,
    text: "Yalnızca seçtiğin oyun için: açılınca indirmeler durur, kapanınca sürer.",
    trigger: "gameLaunched",
    action: { kind: "pauseDownloads" },
    game: "required",
  },
  {
    id: "competitiveLimit",
    name: "Rekabetçi Mod: İndirmeleri Sınırla",
    icon: Swords,
    text: "Yalnızca seçtiğin oyun için: indirmeler 512 KB/sn ile sınırlanır, ping düşük kalır.",
    trigger: "gameLaunched",
    action: { kind: "limitDownloads", kbps: 512 },
    game: "required",
  },
  {
    id: "cloudSaveOnExit",
    name: "Oyun Kapanınca Cloud Save Yedekle",
    icon: CloudUpload,
    text: "Oyun kapanınca kayıtlar Google Drive'a yedeklenir; tüm oyunlar ya da seçtiğin oyun.",
    trigger: "gameExited",
    action: { kind: "cloudBackup" },
    game: "optional",
  },
  {
    id: "notifyWhenDownloadsDone",
    name: "İndirmeler Bitince Bildir",
    icon: BellRing,
    text: "Kuyruktaki tüm indirmeler tamamlanınca bildirim gelir.",
    trigger: "allDownloadsCompleted",
    action: { kind: "notify" },
  },
  {
    id: "sleepWhenDownloadsDone",
    name: "İndirmeler Bitince Sistemi Uyut",
    icon: Moon,
    text: "Tüm indirmeler bitince 60 sn'lik iptal edilebilir geri sayımdan sonra PC uyur.",
    trigger: "allDownloadsCompleted",
    action: { kind: "systemSleep" },
  },
];

const LOGS_SHOWN = 30;

export function AutomationTab() {
  const rules = useAutomation((s) => s.rules);
  const logs = useAutomation((s) => s.logs);
  const creating = useHub((s) => s.ruleDialog);
  const setCreating = useHub((s) => s.setRuleDialog);
  const names = new Set(rules?.map((r) => r.name));

  return (
    <div className="mt-6 flex flex-col gap-3">
      <EngineBand />

      <section aria-label="Hazır kurallar" className="grid grid-cols-1 gap-3 @3xl:grid-cols-2 @5xl:grid-cols-4">
        {TEMPLATES.map((t) => (
          <TemplateTile key={t.id} template={t} added={t.game !== "required" && names.has(t.name)} />
        ))}
      </section>

      <div className="grid grid-cols-12 gap-3">
        <Panel className="col-span-12 @4xl:col-span-7">
          <PanelHeader
            icon={ListChecks}
            title="Kurallar"
            aside={
              <Button size="sm" variant="ghost" onClick={() => setCreating(true)}>
                <Plus aria-hidden />
                Yeni kural
              </Button>
            }
          />
          {rules === null ? (
            <p className="px-5 pt-2 pb-5 text-[13px] text-muted-foreground">Kurallar okunuyor…</p>
          ) : rules.length === 0 ? (
            <p className="px-5 pt-2 pb-5 text-[13px] leading-relaxed text-muted-foreground">
              Henüz kural yok. Yukarıdaki hazır kurallardan birini ekle ya da kendi kuralını oluştur.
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
          <PanelHeader icon={History} title="Son çalışanlar" />
          {logs.length === 0 ? (
            <p className="px-5 pt-2 pb-5 text-[13px] leading-relaxed text-muted-foreground">
              Bir kural çalıştığında burada görünür: ne oldu, ne yapıldı, sonuç.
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
        <span className="numeric shrink-0 rounded-md border border-brand/35 bg-brand/10 px-1.5 py-0.5 text-[12px] font-medium text-foreground">{inForce} kural devrede</span>
      ) : null}
      {last ? (
        <p className="ml-auto hidden min-w-0 items-baseline gap-2 text-[12px] text-muted-foreground @4xl:flex" title={last.message}>
          <span className="shrink-0 text-faint">Son:</span>
          <span className="min-w-0 truncate">{last.ruleName ?? last.event}</span>
          <span className="numeric shrink-0 text-faint">{formatAgo(last.at)}</span>
        </p>
      ) : null}
    </div>
  );
}

/** `Tetikleyici [Oyun açılınca] → Aksiyon [Güç: Yüksek Performans] → Geri alma [Kapanınca geri al]`. */
function FlowChips({ trigger, action }: { trigger: AutomationTrigger; action: AutomationAction }) {
  const flow = ruleFlow(trigger, action);
  return (
    <p className="flex flex-wrap items-end gap-x-1.5 gap-y-2" aria-label={`Tetikleyici: ${flow.trigger}, aksiyon: ${flow.action}${flow.undo ? `, geri alma: ${flow.undo}` : ""}`}>
      <FlowBadge label="Tetikleyici" text={flow.trigger} />
      <ArrowRight className="mb-1 size-3.5 shrink-0 text-faint" aria-hidden />
      <FlowBadge label="Aksiyon" text={flow.action} accent />
      {flow.undo ? (
        <>
          <ArrowRight className="mb-1 size-3.5 shrink-0 text-faint" aria-hidden />
          <FlowBadge label="Geri alma" text={flow.undo} muted />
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
  const games = useLibrary((s) => s.games);
  const [gameId, setGameId] = useState("");
  const Icon = t.icon;
  const needsPick = t.game === "required" && gameId === "";
  return (
    <div className="card-edge flex flex-col rounded-[14px] border border-card-border bg-surface p-4">
      <Icon className="size-5 text-brand" strokeWidth={1.75} aria-hidden />
      <h3 className="mt-3 text-[14px] leading-snug font-medium text-foreground">{t.name}</h3>
      <p className="mt-1 text-[13px] leading-relaxed text-muted-foreground">{t.text}</p>
      <div className="mt-3">
        <FlowChips trigger={t.trigger} action={t.action} />
      </div>
      {t.game ? (
        <div className="mt-3">
          <Select
            aria-label={`${t.name}: oyun`}
            value={gameId}
            onValueChange={setGameId}
            placeholder="Oyun seç"
            options={[...(t.game === "optional" ? [{ value: "", label: "Tüm oyunlar" }] : []), ...(games ?? []).map((g) => ({ value: g.id, label: g.title }))]}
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
          {added ? "Eklendi" : needsPick ? "Önce oyun seç" : "Tek tıkla ekle"}
        </Button>
      </div>
    </div>
  );
}

function RuleRow({ rule }: { rule: AutomationRule }) {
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
          aria-label={`${rule.name} ${rule.enabled ? "kapat" : "aç"}`}
        />
        <div className={cn("min-w-0 flex-1", !rule.enabled && "opacity-60")}>
          <p className="flex flex-wrap items-center gap-2 text-[13px] font-medium text-foreground">
            {rule.name}
            {live ? (
              <span className="inline-flex items-center gap-1.5 rounded-md border border-brand/35 bg-brand/10 px-1.5 py-0.5 text-[11px] font-medium text-foreground">
                <span aria-hidden className="live-dot size-1.5 rounded-full bg-brand-alt" />
                Devrede
              </span>
            ) : null}
          </p>
          <p className="mt-0.5 text-[12px] leading-relaxed text-muted-foreground">
            {TRIGGER_LABELS[rule.trigger]}
            {rule.trigger === "allDownloadsCompleted" ? "" : ` (${rule.gameId === null ? "tüm oyunlar" : (rule.gameTitle ?? "silinmiş oyun")})`}:{" "}
            {describeAction(rule.action)}
            {revertsOnExit(rule.action) ? <span className="text-faint">. Oyun kapanınca geri alınır.</span> : null}
          </p>
          <div className="mt-2.5">
            <FlowChips trigger={rule.trigger} action={rule.action} />
          </div>
        </div>
        <div className="flex shrink-0 items-center gap-1">
          <Button size="sm" variant="ghost" disabled={testing} onClick={() => void test()} title="Kuralı hiçbir şeyi değiştirmeden dene">
            {testing ? <VantaLoader tone="mono" /> : <FlaskConical aria-hidden />}
            {testing ? "Deneniyor…" : "Test Et"}
          </Button>
          {confirm ? (
            <>
              <Button size="sm" variant="ghost" onClick={() => setConfirm(false)}>
                Vazgeç
              </Button>
              <Button size="sm" variant="secondary" onClick={() => void removeRule(rule.id)}>
                Sil
              </Button>
            </>
          ) : (
            <Button size="icon" variant="ghost" aria-label={`${rule.name} kuralını sil`} title="Sil" onClick={() => setConfirm(true)}>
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
  return (
    <div className={cn("mt-3 ml-12 rounded-lg border px-3 py-2.5", dry.ok ? "border-card-border" : "border-warning/35")}>
      <p className="flex items-center gap-2 text-[12px] font-medium text-foreground">
        <FlaskConical className="size-3.5 text-brand" aria-hidden />
        Test (hiçbir şey değişmedi): {dry.ok ? "çalışmaya hazır" : "dikkat edilmeli"}
        <button type="button" aria-label="Test sonucunu kapat" onClick={onClose} className="ml-auto grid size-5 place-items-center rounded text-faint hover:text-foreground">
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

const OUTCOME: Record<AutomationLog["outcome"], { label: string; dot: string }> = {
  ok: { label: "Yapıldı", dot: "bg-brand-alt" },
  skipped: { label: "Atlandı", dot: "bg-faint" },
  failed: { label: "Başarısız", dot: "bg-destructive" },
};

function LogRow({ log }: { log: AutomationLog }) {
  const outcome = OUTCOME[log.outcome];
  return (
    <li className="flex gap-3 border-t border-hairline py-2.5 first:border-t-0">
      <span aria-hidden className={cn("mt-1.5 size-1.5 shrink-0 rounded-full", outcome.dot)} />
      <div className="min-w-0 flex-1">
        <p className="flex items-baseline gap-2 text-[13px]">
          <span className="min-w-0 truncate text-foreground">{log.event}</span>
          <span className="numeric ml-auto shrink-0 text-[12px] text-faint">{formatAgo(log.at)}</span>
        </p>
        <p className="mt-0.5 text-[12px] leading-relaxed text-muted-foreground">
          <span className="sr-only">{outcome.label}: </span>
          {log.ruleName ? <span className="text-foreground/80">{log.ruleName}: </span> : null}
          {log.message}
        </p>
      </div>
    </li>
  );
}
