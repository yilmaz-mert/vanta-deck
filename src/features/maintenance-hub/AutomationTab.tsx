import { Gauge, History, ListChecks, PauseCircle, Plus, Trash2, Zap } from "lucide-react";
import { useState } from "react";
import {
  addTemplate,
  describeAction,
  removeRule,
  revertsOnExit,
  setRuleEnabled,
  TRIGGER_LABELS,
  useAutomation,
} from "@/app/automation";
import { formatAgo } from "@/app/cloud";
import { Button } from "@/components/ui/button";
import { Panel, PanelHeader } from "@/components/ui/panel";
import { Switch } from "@/components/ui/switch";
import type { AutomationLog, AutomationRule, AutomationTemplate } from "@/lib/tauri";
import { cn } from "@/lib/utils";
import { RuleDialog } from "./RuleDialog";

const TEMPLATES: ReadonlyArray<{ id: AutomationTemplate; name: string; icon: typeof Zap; text: string }> = [
  {
    id: "pauseDownloads",
    name: "Oyun Modu: İndirmeleri Duraklat",
    icon: PauseCircle,
    text: "Oyun açılınca çalışan indirmeler durur, kapanınca yalnızca onlar sürer.",
  },
  {
    id: "highPerformance",
    name: "Oyun Modu: Yüksek Performans Güç Planı",
    icon: Zap,
    text: "Oyun boyunca Yüksek Performans planı; kapanınca önceki plan geri gelir.",
  },
  {
    id: "limitDownloads",
    name: "Düşük Ping: İndirmeleri 1 MB/sn Sınırla",
    icon: Gauge,
    text: "İndirmeler sürer ama bağlantıyı boğmaz; oyun kapanınca kayıtlı sınır döner.",
  },
];

const LOGS_SHOWN = 30;

export function AutomationTab() {
  const rules = useAutomation((s) => s.rules);
  const logs = useAutomation((s) => s.logs);
  const [creating, setCreating] = useState(false);
  const names = new Set(rules?.map((r) => r.name));

  return (
    <div className="mt-6 flex flex-col gap-3">
      <section aria-label="Hazır kurallar" className="grid grid-cols-1 gap-3 @3xl:grid-cols-3">
        {TEMPLATES.map((t) => {
          const added = names.has(t.name);
          const Icon = t.icon;
          return (
            <div key={t.id} className="flex flex-col rounded-[14px] border border-hairline bg-surface p-4">
              <Icon className="size-5 text-brand" strokeWidth={1.75} aria-hidden />
              <h3 className="mt-3 text-[14px] leading-snug font-medium text-foreground">{t.name}</h3>
              <p className="mt-1 text-[13px] leading-relaxed text-muted-foreground">{t.text}</p>
              <div className="mt-auto pt-4">
                <Button size="sm" variant={added ? "ghost" : "secondary"} disabled={added} onClick={() => void addTemplate(t.id)}>
                  {added ? "Eklendi" : "Tek tıkla ekle"}
                </Button>
              </div>
            </div>
          );
        })}
      </section>

      <div className="grid grid-cols-12 gap-3">
        <Panel className="col-span-12 @4xl:col-span-7">
          <PanelHeader
            icon={ListChecks}
            title="Kurallar"
            aside={
              <Button size="sm" onClick={() => setCreating(true)}>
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
            <ul className="px-2 pt-1 pb-2">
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

function RuleRow({ rule }: { rule: AutomationRule }) {
  const [confirm, setConfirm] = useState(false);
  return (
    <li className="flex items-start gap-3 border-t border-hairline px-3 py-3 first:border-t-0">
      <Switch
        className="mt-0.5"
        checked={rule.enabled}
        onCheckedChange={(on) => void setRuleEnabled(rule.id, on)}
        aria-label={`${rule.name} ${rule.enabled ? "kapat" : "aç"}`}
      />
      <div className={cn("min-w-0 flex-1", !rule.enabled && "opacity-60")}>
        <p className="text-[13px] font-medium text-foreground">{rule.name}</p>
        <p className="mt-0.5 text-[12px] leading-relaxed text-muted-foreground">
          {TRIGGER_LABELS[rule.trigger]} ({rule.gameId === null ? "tüm oyunlar" : (rule.gameTitle ?? "silinmiş oyun")}): {describeAction(rule.action)}
          {revertsOnExit(rule.action) ? <span className="text-faint">. Oyun kapanınca geri alınır.</span> : null}
        </p>
      </div>
      {confirm ? (
        <div className="flex shrink-0 items-center gap-1">
          <Button size="sm" variant="ghost" onClick={() => setConfirm(false)}>
            Vazgeç
          </Button>
          <Button size="sm" variant="secondary" onClick={() => void removeRule(rule.id)}>
            Sil
          </Button>
        </div>
      ) : (
        <Button size="icon" variant="ghost" aria-label={`${rule.name} kuralını sil`} title="Sil" onClick={() => setConfirm(true)}>
          <Trash2 aria-hidden />
        </Button>
      )}
    </li>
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
