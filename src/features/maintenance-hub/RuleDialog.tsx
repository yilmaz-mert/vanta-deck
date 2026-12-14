import { type FormEvent, useState } from "react";
import { addRule, formatRate, LASTING_ACTIONS, TRIGGER_LABELS } from "@/app/automation";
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
  const [saving, setSaving] = useState(false);

  const launched = trigger === "gameLaunched";
  const changeTrigger = (next: AutomationTrigger) => {
    setTrigger(next);
    if (next !== "gameLaunched" && LASTING_ACTIONS.includes(kind)) setKind("notify");
  };

  const action: AutomationAction =
    kind === "limitDownloads"
      ? { kind, kbps }
      : kind === "powerPlan"
        ? { kind, plan }
        : kind === "fanProfile" || kind === "dpiProfile"
          ? { kind, profile: "" }
          : { kind };

  const submit = async (e: FormEvent) => {
    e.preventDefault();
    if (name.trim() === "" || saving) return;
    setSaving(true);
    const ok = await addRule({ name, trigger, gameId: gameId === "" ? null : gameId, action });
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
          <div className={field}>
            <span>Hangi oyun</span>
            <Select
              aria-label="Hangi oyun"
              value={gameId}
              onValueChange={setGameId}
              options={[{ value: "", label: "Tüm oyunlar" }, ...(games ?? []).map((g) => ({ value: g.id, label: g.title }))]}
            />
          </div>
          <div className={field}>
            <span>Ne yapılsın</span>
            <Select
              aria-label="Ne yapılsın"
              value={kind}
              onValueChange={(v) => setKind(v as ActionKind)}
              options={(Object.keys(ACTION_LABELS) as ActionKind[]).map((k) => ({
                value: k,
                label: ACTION_LABELS[k],
                disabled: k === "fanProfile" || k === "dpiProfile" || (!launched && LASTING_ACTIONS.includes(k)),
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
          {LASTING_ACTIONS.includes(kind) ? (
            <p className="text-[12px] leading-relaxed text-faint">Oyun kapanınca geri alınır. Kullanıcının elle duraklattığı indirmelere dokunulmaz.</p>
          ) : null}
        </DialogBody>
        <DialogFooter className="justify-end">
          <DialogClose asChild>
            <Button variant="ghost">Vazgeç</Button>
          </DialogClose>
          <Button type="submit" variant="primary" disabled={name.trim() === "" || saving}>
            {saving ? "Ekleniyor…" : "Kuralı ekle"}
          </Button>
        </DialogFooter>
      </form>
    </DialogContent>
  );
}
