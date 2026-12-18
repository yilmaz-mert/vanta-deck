/**
 * Pure wording of automation rules: trigger and action labels and the
 * `trigger → action → undo` flow shown on rule cards. Type-only imports: also
 * run by Node's test runner (`pnpm test`).
 */
import type { AutomationAction, AutomationTemplate, AutomationTrigger, DpiProfileId, FanProfileId } from "@/lib/tauri";
import { getT } from "../i18n/index.ts";

/**
 * The rule names Rust stores for template rules (`Template::input`). They are
 * the template's identity (a template counts as added when a rule has its
 * name), not display copy: shown through `ruleDisplayName` in the UI language.
 * The two "Oyun Modu: …" names stay as stored (rules already added carry them);
 * since Step 16.16 they show as "Oyun Açılınca: …", so "Oyun modu" names only
 * the game mode switch.
 */
export const TEMPLATE_RULE_NAMES: Record<AutomationTemplate, string> = {
  pauseDownloads: "Oyun Modu: İndirmeleri Duraklat",
  highPerformance: "Oyun Modu: Yüksek Performans Güç Planı",
  limitDownloads: "Düşük Ping: İndirmeleri 1 MB/sn Sınırla",
  competitivePause: "Rekabetçi Mod: İndirmeleri Duraklat",
  competitiveLimit: "Rekabetçi Mod: İndirmeleri Sınırla",
  cloudSaveOnExit: "Oyun Kapanınca Cloud Save Yedekle",
  notifyWhenDownloadsDone: "İndirmeler Bitince Bildir",
  sleepWhenDownloadsDone: "İndirmeler Bitince Sistemi Uyut",
};

/** A template rule shows the template's name in the current language; a user's own name stays as typed. */
export function ruleDisplayName(name: string): string {
  const template = (Object.keys(TEMPLATE_RULE_NAMES) as AutomationTemplate[]).find((id) => TEMPLATE_RULE_NAMES[id] === name);
  return template ? getT().automation.templates[template].name : name;
}

/** Every trigger, in the order the rule dialog offers them. */
export const AUTOMATION_TRIGGERS: readonly AutomationTrigger[] = ["gameLaunched", "gameExited", "saveSynced", "saveSyncFailed", "allDownloadsCompleted"];

export function triggerLabel(trigger: AutomationTrigger): string {
  return getT().automation.triggers[trigger];
}

/** Triggers that belong to a game (a rule may be limited to one). */
export function triggerHasGame(trigger: AutomationTrigger): boolean {
  return trigger !== "allDownloadsCompleted";
}

export function formatRate(kbps: number): string {
  const s = getT().common.perSecond;
  return kbps >= 1024 && kbps % 1024 === 0 ? `${kbps / 1024} MB/${s}` : `${kbps} KB/${s}`;
}

/** What a DPI rule may ask: the engine off, or one of its profiles (`automation::model::dpi_command`). */
export const DPI_CHOICES: readonly ("stop" | DpiProfileId)[] = ["stop", "turkey_balanced", "turkey_disorder", "turkey_fake_ttl_low", "turkey_minimal"];

export function dpiChoiceLabel(choice: string): string {
  const { automation, network } = getT();
  if (choice === "stop") return automation.actions.dpiStop;
  const names: Partial<Record<string, { name: string }>> = network.dpi.profiles;
  return automation.actions.networkDpiProfile(names[choice]?.name ?? choice);
}

/** The fan profiles a rule may use (`automation::model::fan_label`). */
export const FAN_CHOICES: readonly FanProfileId[] = ["bios", "silent", "balanced", "gaming", "max"];

export function fanProfileName(profile: string): string {
  const names: Partial<Record<string, string>> = getT().hardware.profiles;
  return names[profile] ?? profile;
}

export function describeAction(action: AutomationAction): string {
  const { actions, plans } = getT().automation;
  switch (action.kind) {
    case "pauseDownloads":
      return actions.pauseDownloads;
    case "limitDownloads":
      return actions.limitDownloads(formatRate(action.kbps));
    case "powerPlan":
      return actions.powerPlan(plans[action.plan]);
    case "notify":
      return actions.notify;
    case "cloudBackup":
      return actions.cloudBackup;
    case "systemSleep":
      return actions.systemSleep;
    case "closeProcesses":
      return actions.closeProcesses(action.names.join(", "));
    case "fanProfile":
      return actions.fanProfile(fanProfileName(action.profile));
    case "networkDpiProfile":
      return dpiChoiceLabel(action.profile);
  }
}

/** Lasting actions hold while the game runs, so they exist only for "game launched" and are undone when it closes. */
export const LASTING_ACTIONS: readonly AutomationAction["kind"][] = ["pauseDownloads", "limitDownloads", "powerPlan", "fanProfile", "networkDpiProfile"];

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
 * has the trigger it makes sense for; a notice fits every trigger.
 */
export function actionFits(kind: AutomationAction["kind"], trigger: AutomationTrigger): boolean {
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
  const { chips, plans } = getT().automation;
  switch (action.kind) {
    case "pauseDownloads":
      return chips.pauseDownloads;
    case "limitDownloads":
      return chips.limitDownloads(formatRate(action.kbps));
    case "powerPlan":
      return chips.powerPlan(plans[action.plan]);
    case "notify":
      return chips.notify;
    case "cloudBackup":
      return chips.cloudBackup;
    case "systemSleep":
      return chips.systemSleep;
    case "closeProcesses": {
      const [first, ...rest] = action.names;
      return rest.length === 0 ? chips.close(first ?? "—") : chips.closeMore(first ?? "—", rest.length);
    }
    case "fanProfile":
      return chips.fanProfile(fanProfileName(action.profile));
    case "networkDpiProfile":
      return dpiChoiceLabel(action.profile);
  }
}

/** `[Oyun açılınca] → [Güç: Yüksek Performans] → [Kapanınca geri al]`. */
export function ruleFlow(trigger: AutomationTrigger, action: AutomationAction): RuleFlow {
  const a = getT().automation;
  let undo: string | null = null;
  if (revertsOnExit(action)) undo = a.undo.onExit;
  else if (action.kind === "systemSleep") undo = a.undo.sleep;
  else if (action.kind === "closeProcesses") undo = a.undo.close;
  return { trigger: a.triggerChips[trigger], action: actionChip(action), undo };
}

/** `Motor Etkin · 3 Aktif Kural · Güç Planı: Dengeli · Torrent: 2 indiriyor`. */
export function engineBand(parts: { activeRules: number; powerPlan: string | null; torrent: string }): string {
  const b = getT().automation.band;
  return [b.engine, b.activeRules(parts.activeRules), b.powerPlan(parts.powerPlan ?? b.unreadable), b.torrent(parts.torrent)].join(" · ");
}
