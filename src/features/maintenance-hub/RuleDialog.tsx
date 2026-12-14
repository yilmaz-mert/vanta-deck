import { ShieldAlert } from "lucide-react";
import { type FormEvent, useState } from "react";
import {
  ACTION_TRIGGER,
  actionFits,
  addRule,
  formatRate,
  LASTING_ACTIONS,
  parseProgramNames,
  PROTECTED_HINT,
  TRIGGER_LABELS,
  triggerHasGame,
} from "@/app/automation";
import { useLibrary } from "@/app/library";
import { Button } from "@/components/ui/button";
import { Dialog, DialogBody, DialogClose, DialogContent, DialogFooter } from "@/components/ui/dialog";
import { Input } from "@/components/ui/input";
import { Select } from "@/components/ui/select";
import type { AutomationAction, AutomationTrigger, PowerPlan } from "@/lib/tauri";

type ActionKind = AutomationAction["kind"];

const ACTION_LABELS: Record<ActionKind, string> = {
  pauseDownloads: "İndirmeleri duraklat",
  limitDownloads: "İndirme hızını sınırla",
  powerPlan: "Güç planını değiştir",
  notify: "Bildirim göster",
  cloudBackup: "Cloud Save yedeği al",
  systemSleep: "Sistemi uyut (60 sn geri sayım)",
  closeProcesses: "Odak Modu: programları kapat",
  fanProfile: "Fan profili (Faz 3)",
  dpiProfile: "DPI profili (Faz 3)",
};

const RATES = [512, 1024, 2048, 5120] as const;

export function RuleDialog({ open, onOpenChange }: { open: boolean; onOpenChange: (open: boolean) => void }) {
  return (
    <Dialog open={open} onOpenChange={onOpenChange}>
      {/* Mounted only while open, so every new rule starts from a clean form. */}
      {open ? <RuleForm onDone={() => onOpenChange(false)} /> : null}
    </Dialog>
  );
}

function RuleForm({ onDone }: { onDone: () => void }) {
  const games = useLibrary((s) => s.games);
  const [name, setName] = useState("");
  const [trigger, setTrigger] = useState<AutomationTrigger>("gameLaunched");
  const [gameId, setGameId] = useState("");
  const [kind, setKind] = useState<ActionKind>("pauseDownloads");
  const [kbps, setKbps] = useState(1024);
  const [plan, setPlan] = useState<PowerPlan>("highPerformance");
  const [programs, setPrograms] = useState("");
  const [saving, setSaving] = useState(false);

  const changeTrigger = (next: AutomationTrigger) => {
    setTrigger(next);
    if (!actionFits(kind, next)) setKind("notify");
  };
  // A one-off action pulls its trigger with it, so the form never holds an impossible pair.
  const changeAction = (next: ActionKind) => {
    setKind(next);
    const required = ACTION_TRIGGER[next];
    if (required !== undefined && required !== trigger) setTrigger(required);
  };

  const names = parseProgramNames(programs);
  const action: AutomationAction =
    kind === "limitDownloads"
      ? { kind, kbps }
      : kind === "powerPlan"
        ? { kind, plan }
        : kind === "closeProcesses"
          ? { kind, names }
          : kind === "fanProfile" || kind === "dpiProfile"
            ? { kind, profile: "" }
            : { kind };

  const hasGame = triggerHasGame(trigger);
  const incomplete = name.trim() === "" || (kind === "closeProcesses" && names.length === 0);

  const submit = async (e: FormEvent) => {
    e.preventDefault();
    if (incomplete || saving) return;
    setSaving(true);
    const ok = await addRule({ name, trigger, gameId: hasGame && gameId !== "" ? gameId : null, action });
    setSaving(false);
    if (ok) onDone();
  };

  const field = "flex flex-col gap-1.5 text-[13px] text-muted-foreground";

  return (
    <DialogContent size="sm" title="Yeni kural" description="Bir olay olduğunda Vanta Deck'in ne yapacağını seç.">
      <form onSubmit={(e) => void submit(e)} className="flex min-h-0 flex-1 flex-col">
        <DialogBody className="flex flex-col gap-4">
          <label className={field}>
            Ad
            <Input value={name} maxLength={60} placeholder="Örn. Akşam oyunu" onChange={(e) => setName(e.target.value)} autoFocus />
          </label>
          <div className={field}>
            <span>Ne zaman</span>
            <Select
              aria-label="Ne zaman"
              value={trigger}
              onValueChange={(v) => changeTrigger(v as AutomationTrigger)}
              options={(Object.keys(TRIGGER_LABELS) as AutomationTrigger[]).map((t) => ({ value: t, label: TRIGGER_LABELS[t] }))}
            />
          </div>
          {hasGame ? (
            <div className={field}>
              <span>Hangi oyun</span>
              <Select
                aria-label="Hangi oyun"
                value={gameId}
                onValueChange={setGameId}
                options={[{ value: "", label: "Tüm oyunlar" }, ...(games ?? []).map((g) => ({ value: g.id, label: g.title }))]}
              />
            </div>
          ) : null}
          <div className={field}>
            <span>Ne yapılsın</span>
            <Select
              aria-label="Ne yapılsın"
              value={kind}
              onValueChange={(v) => changeAction(v as ActionKind)}
              options={(Object.keys(ACTION_LABELS) as ActionKind[]).map((k) => ({
                value: k,
                label: ACTION_LABELS[k],
                // A one-off action switches the trigger itself; only the lasting ones and Phase 3 stay locked.
                disabled: k === "fanProfile" || k === "dpiProfile" || (LASTING_ACTIONS.includes(k) && trigger !== "gameLaunched"),
              }))}
            />
          </div>
          {kind === "limitDownloads" ? (
            <div className={field}>
              <span>Hız sınırı</span>
              <Select
                aria-label="Hız sınırı"
                value={String(kbps)}
                onValueChange={(v) => setKbps(Number(v))}
                options={RATES.map((r) => ({ value: String(r), label: formatRate(r) }))}
              />
            </div>
          ) : null}
          {kind === "powerPlan" ? (
            <div className={field}>
              <span>Güç planı</span>
              <Select
                aria-label="Güç planı"
                value={plan}
                onValueChange={(v) => setPlan(v as PowerPlan)}
                options={[
                  { value: "highPerformance", label: "Yüksek Performans" },
                  { value: "balanced", label: "Dengeli" },
                ]}
              />
            </div>
          ) : null}
          {kind === "closeProcesses" ? (
            <div className={field}>
              <label htmlFor="focus-programs">Kapatılacak programlar</label>
              <Input
                id="focus-programs"
                value={programs}
                placeholder="OneDrive.exe, Spotify.exe"
                onChange={(e) => setPrograms(e.target.value)}
                spellCheck={false}
              />
              <p className="flex items-start gap-1.5 text-[12px] leading-relaxed text-faint">
                <ShieldAlert className="mt-0.5 size-3.5 shrink-0 text-warning" aria-hidden />
                <span>
                  Yalnızca adını yazdığın programlar, oyun açılırken kapatılır; kaydedilmemiş işler kaybolabilir ve program geri açılmaz. Sistem ve
                  anti-hile süreçleri hiçbir zaman kapatılmaz ({PROTECTED_HINT}).
                </span>
              </p>
            </div>
          ) : null}
          {LASTING_ACTIONS.includes(kind) ? (
            <p className="text-[12px] leading-relaxed text-faint">Oyun kapanınca geri alınır. Kullanıcının elle duraklattığı indirmelere dokunulmaz.</p>
          ) : null}
          {kind === "cloudBackup" ? (
            <p className="text-[12px] leading-relaxed text-faint">Oyun kapanınca kayıtlar yedeklenir (Google Drive bağlı olmalı; yedekleme kapalı olsa da bu kural çalışır).</p>
          ) : null}
          {kind === "systemSleep" ? (
            <p className="text-[12px] leading-relaxed text-faint">Tüm indirmeler bitince 60 saniyelik bir geri sayım başlar; iptal edebilirsin, yoksa bilgisayar uyur.</p>
          ) : null}
        </DialogBody>
        <DialogFooter className="justify-end">
          <DialogClose asChild>
            <Button variant="ghost">Vazgeç</Button>
          </DialogClose>
          <Button type="submit" variant="primary" disabled={incomplete || saving}>
            {saving ? "Ekleniyor…" : "Kuralı ekle"}
          </Button>
        </DialogFooter>
      </form>
    </DialogContent>
  );
}
