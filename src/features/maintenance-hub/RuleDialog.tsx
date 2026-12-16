import { ShieldAlert } from "lucide-react";
import { type FormEvent, useState } from "react";
import {
  ACTION_TRIGGER,
  actionFits,
  AUTOMATION_TRIGGERS,
  addRule,
  DPI_CHOICES,
  dpiChoiceLabel,
  FAN_CHOICES,
  fanProfileName,
  formatRate,
  LASTING_ACTIONS,
  parseProgramNames,
  PROTECTED_HINT,
  triggerHasGame,
  triggerLabel,
} from "@/app/automation";
import { useLibrary } from "@/app/library";
import { Button } from "@/components/ui/button";
import { Dialog, DialogBody, DialogClose, DialogContent, DialogFooter } from "@/components/ui/dialog";
import { Input } from "@/components/ui/input";
import { Select } from "@/components/ui/select";
import type { AutomationAction, AutomationTrigger, PowerPlan } from "@/lib/tauri";
import { useT } from "@/i18n";

type ActionKind = AutomationAction["kind"];

const ACTION_KINDS: readonly ActionKind[] = [
  "pauseDownloads",
  "limitDownloads",
  "powerPlan",
  "notify",
  "cloudBackup",
  "systemSleep",
  "closeProcesses",
  "fanProfile",
  "networkDpiProfile",
];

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
  const t = useT();
  const d = t.automation.dialog;
  const games = useLibrary((s) => s.games);
  const [name, setName] = useState("");
  const [trigger, setTrigger] = useState<AutomationTrigger>("gameLaunched");
  const [gameId, setGameId] = useState("");
  const [kind, setKind] = useState<ActionKind>("pauseDownloads");
  const [kbps, setKbps] = useState(1024);
  const [plan, setPlan] = useState<PowerPlan>("highPerformance");
  const [dpi, setDpi] = useState("stop");
  const [fan, setFan] = useState("gaming");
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
          : kind === "networkDpiProfile"
            ? { kind, profile: dpi }
            : kind === "fanProfile"
              ? { kind, profile: fan }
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
    <DialogContent size="sm" title={t.automation.tab.newRule} description={d.description}>
      <form onSubmit={(e) => void submit(e)} className="flex min-h-0 flex-1 flex-col">
        <DialogBody className="flex flex-col gap-4">
          <label className={field}>
            {d.name}
            <Input value={name} maxLength={60} placeholder={d.namePlaceholder} onChange={(e) => setName(e.target.value)} autoFocus />
          </label>
          <div className={field}>
            <span>{d.when}</span>
            <Select
              aria-label={d.when}
              value={trigger}
              onValueChange={(v) => changeTrigger(v as AutomationTrigger)}
              options={AUTOMATION_TRIGGERS.map((tr) => ({ value: tr, label: triggerLabel(tr) }))}
            />
          </div>
          {hasGame ? (
            <div className={field}>
              <span>{d.whichGame}</span>
              <Select
                aria-label={d.whichGame}
                value={gameId}
                onValueChange={setGameId}
                options={[{ value: "", label: t.automation.tab.allGames }, ...(games ?? []).map((g) => ({ value: g.id, label: g.title }))]}
              />
            </div>
          ) : null}
          <div className={field}>
            <span>{d.what}</span>
            <Select
              aria-label={d.what}
              value={kind}
              onValueChange={(v) => changeAction(v as ActionKind)}
              options={ACTION_KINDS.map((k) => ({
                value: k,
                label: d.actionLabels[k],
                // A one-off action switches the trigger itself; only the lasting ones stay locked.
                disabled: LASTING_ACTIONS.includes(k) && trigger !== "gameLaunched",
              }))}
            />
          </div>
          {kind === "limitDownloads" ? (
            <div className={field}>
              <span>{d.rateLimit}</span>
              <Select
                aria-label={d.rateLimit}
                value={String(kbps)}
                onValueChange={(v) => setKbps(Number(v))}
                options={RATES.map((r) => ({ value: String(r), label: formatRate(r) }))}
              />
            </div>
          ) : null}
          {kind === "powerPlan" ? (
            <div className={field}>
              <span>{d.powerPlan}</span>
              <Select
                aria-label={d.powerPlan}
                value={plan}
                onValueChange={(v) => setPlan(v as PowerPlan)}
                options={[
                  { value: "highPerformance", label: t.automation.plans.highPerformance },
                  { value: "balanced", label: t.automation.plans.balanced },
                ]}
              />
            </div>
          ) : null}
          {kind === "fanProfile" ? (
            <div className={field}>
              <span>{d.fan}</span>
              <Select aria-label={d.fan} value={fan} onValueChange={setFan} options={FAN_CHOICES.map((c) => ({ value: c, label: fanProfileName(c) }))} />
              <p className="text-[12px] leading-relaxed text-faint">{d.fanNote}</p>
            </div>
          ) : null}
          {kind === "networkDpiProfile" ? (
            <div className={field}>
              <span>{d.dpi}</span>
              <Select aria-label={d.dpi} value={dpi} onValueChange={setDpi} options={DPI_CHOICES.map((c) => ({ value: c, label: dpiChoiceLabel(c) }))} />
              <p className="text-[12px] leading-relaxed text-faint">{d.dpiNote}</p>
            </div>
          ) : null}
          {kind === "closeProcesses" ? (
            <div className={field}>
              <label htmlFor="focus-programs">{d.programs}</label>
              <Input
                id="focus-programs"
                value={programs}
                placeholder="OneDrive.exe, Spotify.exe"
                onChange={(e) => setPrograms(e.target.value)}
                spellCheck={false}
              />
              <p className="flex items-start gap-1.5 text-[12px] leading-relaxed text-faint">
                <ShieldAlert className="mt-0.5 size-3.5 shrink-0 text-warning" aria-hidden />
                <span>{d.protectedWarning(PROTECTED_HINT)}</span>
              </p>
            </div>
          ) : null}
          {LASTING_ACTIONS.includes(kind) && kind !== "networkDpiProfile" && kind !== "fanProfile" ? (
            <p className="text-[12px] leading-relaxed text-faint">{d.lastingNote}</p>
          ) : null}
          {kind === "cloudBackup" ? (
            <p className="text-[12px] leading-relaxed text-faint">{d.cloudNote}</p>
          ) : null}
          {kind === "systemSleep" ? (
            <p className="text-[12px] leading-relaxed text-faint">{d.sleepNote}</p>
          ) : null}
        </DialogBody>
        <DialogFooter className="justify-end">
          <DialogClose asChild>
            <Button variant="ghost">{t.common.cancel}</Button>
          </DialogClose>
          <Button type="submit" variant="primary" disabled={incomplete || saving}>
            {saving ? d.adding : d.add}
          </Button>
        </DialogFooter>
      </form>
    </DialogContent>
  );
}
