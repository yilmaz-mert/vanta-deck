/**
 * Pure wording of automation rules: trigger and action labels and the
 * `trigger → action → undo` flow shown on rule cards. Type-only imports: also
 * run by Node's test runner (`pnpm test`).
 */
import type { AutomationAction, AutomationTrigger } from "@/lib/tauri";

export const TRIGGER_LABELS: Record<AutomationTrigger, string> = {
  gameLaunched: "Oyun açıldığında",
  gameExited: "Oyun kapandığında",
  saveSynced: "Kayıt yedeklendiğinde",
  saveSyncFailed: "Kayıt yedeklenemediğinde",
  allDownloadsCompleted: "Tüm indirmeler bitince",
};

/** Short forms for the flow chips. */
const TRIGGER_CHIPS: Record<AutomationTrigger, string> = {
  gameLaunched: "Oyun açılınca",
  gameExited: "Oyun kapanınca",
  saveSynced: "Yedek alınınca",
  saveSyncFailed: "Yedek başarısız olunca",
  allDownloadsCompleted: "İndirmeler bitince",
};

/** Triggers that belong to a game (a rule may be limited to one). */
export function triggerHasGame(trigger: AutomationTrigger): boolean {
  return trigger !== "allDownloadsCompleted";
}

export function formatRate(kbps: number): string {
  return kbps >= 1024 && kbps % 1024 === 0 ? `${kbps / 1024} MB/sn` : `${kbps} KB/sn`;
}

const PLAN_NAMES = { highPerformance: "Yüksek Performans", balanced: "Dengeli" } as const;

export function describeAction(action: AutomationAction): string {
  switch (action.kind) {
    case "pauseDownloads":
      return "İndirmeleri duraklat";
    case "limitDownloads":
      return `İndirmeyi ${formatRate(action.kbps)} ile sınırla`;
    case "powerPlan":
      return `${PLAN_NAMES[action.plan]} güç planı`;
    case "notify":
      return "Bildirim göster";
    case "cloudBackup":
      return "Cloud Save yedeği al";
    case "systemSleep":
      return "Sistemi uyut (60 sn iptal edilebilir geri sayımla)";
    case "closeProcesses":
      return `Programları kapat: ${action.names.join(", ")}`;
    case "fanProfile":
      return `Fan profili: ${action.profile}`;
    case "dpiProfile":
      return `DPI profili: ${action.profile}`;
  }
}

/** Lasting actions hold while the game runs, so they exist only for "game launched" and are undone when it closes. */
export const LASTING_ACTIONS: readonly AutomationAction["kind"][] = ["pauseDownloads", "limitDownloads", "powerPlan"];

export function revertsOnExit(action: AutomationAction): boolean {
  return LASTING_ACTIONS.includes(action.kind);
}

/** The trigger each one-off action works with (the rule dialog switches to it). */
export const ACTION_TRIGGER: Partial<Record<AutomationAction["kind"], AutomationTrigger>> = {
  cloudBackup: "gameExited",
  systemSleep: "allDownloadsCompleted",
  closeProcesses: "gameLaunched",
};

/**
 * Whether an action can be saved with a trigger: lasting actions (they are
 * undone when the game closes) need "game launched"; each one-off action
 * has the trigger it makes sense for; a notice fits every trigger; the
 * Phase 3 profiles cannot be saved yet.
 */
export function actionFits(kind: AutomationAction["kind"], trigger: AutomationTrigger): boolean {
  if (kind === "fanProfile" || kind === "dpiProfile") return false;
  if (kind === "notify") return true;
  const required = ACTION_TRIGGER[kind];
  return required === undefined ? trigger === "gameLaunched" : required === trigger;
}

/** Names typed as `OneDrive.exe, Spotify.exe` (also split by `;` or new lines), trimmed, without blanks. */
export function parseProgramNames(text: string): string[] {
  return text
    .split(/[,;\n]/)
    .map((n) => n.trim())
    .filter((n) => n !== "");
}

/** Programs focus mode never closes (the Rust list is the authority; this is the hint). */
export const PROTECTED_HINT = "csrss, lsass, wininit, svchost, explorer, dwm, smss, services, vgc, vgtray, EasyAntiCheat, BattlEye, vanta-deck…";

export interface RuleFlow {
  trigger: string;
  action: string;
  /** The undo step, or `null` for an action nothing has to be undone for. */
  undo: string | null;
}

function actionChip(action: AutomationAction): string {
  switch (action.kind) {
    case "pauseDownloads":
      return "İndirmeleri duraklat";
    case "limitDownloads":
      return `İndirme: ${formatRate(action.kbps)} sınır`;
    case "powerPlan":
      return `Güç: ${PLAN_NAMES[action.plan]}`;
    case "notify":
      return "Bildirim göster";
    case "cloudBackup":
      return "Cloud Save yedeği";
    case "systemSleep":
      return "Sistemi uyut";
    case "closeProcesses": {
      const [first, ...rest] = action.names;
      return rest.length === 0 ? `Kapat: ${first ?? "—"}` : `Kapat: ${first ?? "—"} +${rest.length}`;
    }
    case "fanProfile":
      return "Fan profili";
    case "dpiProfile":
      return "DPI profili";
  }
}

/** `[Oyun açılınca] → [Güç: Yüksek Performans] → [Kapanınca geri al]`. */
export function ruleFlow(trigger: AutomationTrigger, action: AutomationAction): RuleFlow {
  let undo: string | null = null;
  if (revertsOnExit(action)) undo = "Kapanınca geri al";
  else if (action.kind === "systemSleep") undo = "60 sn içinde iptal edilebilir";
  else if (action.kind === "closeProcesses") undo = "Geri açılmaz";
  return { trigger: TRIGGER_CHIPS[trigger], action: actionChip(action), undo };
}

/** `Motor Etkin · 3 Aktif Kural · Güç Planı: Dengeli · Torrent: 2 indiriyor`. */
export function engineBand(parts: { activeRules: number; powerPlan: string | null; torrent: string }): string {
  return [
    "Motor Etkin",
    `${parts.activeRules} Aktif Kural`,
    `Güç Planı: ${parts.powerPlan ?? "okunamadı"}`,
    `Torrent: ${parts.torrent}`,
  ].join(" · ");
}
