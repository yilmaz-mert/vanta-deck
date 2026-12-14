/**
 * Automation rules and history, shared by the maintenance hub, the overview
 * card and the palette. Follows `vanta://automation-changed`; a "notify"
 * rule's `vanta://automation-notice` becomes an in-app notice. Read with selectors.
 */
import { create } from "zustand";
import {
  type AutomationAction,
  type AutomationLog,
  type AutomationRule,
  type AutomationRuleInput,
  type AutomationTemplate,
  type AutomationTrigger,
  errorMessage,
  events,
  ipc,
} from "@/lib/tauri";
import { notify } from "./notices";

interface AutomationState {
  /** `null` until the first load. */
  rules: AutomationRule[] | null;
  logs: AutomationLog[];
}

export const useAutomation = create<AutomationState>()(() => ({ rules: null, logs: [] }));

let latest = 0;

export async function loadAutomation(): Promise<void> {
  const request = ++latest;
  try {
    const [rules, logs] = await Promise.all([ipc.automation.rules(), ipc.automation.logs()]);
    if (request === latest) useAutomation.setState({ rules, logs });
  } catch {
    if (request === latest) useAutomation.setState((s) => ({ rules: s.rules ?? [] }));
  }
}

let initialized = false;
let timer: number | undefined;

/** Idempotent: loads rules and history, follows Rust events, shows notices. */
export function ensureAutomation(): void {
  if (initialized) return;
  initialized = true;
  void loadAutomation();
  void events.onAutomationChanged(() => {
    window.clearTimeout(timer);
    timer = window.setTimeout(() => void loadAutomation(), 150);
  });
  void events.onAutomationNotice(({ title, message }) => notify({ tone: "info", title, message }));
}

async function attempt(failure: string, action: () => Promise<unknown>): Promise<boolean> {
  try {
    await action();
    return true;
  } catch (e) {
    notify({ tone: "error", title: failure, message: errorMessage(e) });
    return false;
  }
}

export async function addTemplate(template: AutomationTemplate): Promise<void> {
  const ok = await attempt("Şablon eklenemedi", () => ipc.automation.addTemplate(template));
  if (ok) notify({ tone: "success", title: "Kural eklendi", message: "Bir oyun açıldığında çalışacak." });
}

export async function addRule(rule: AutomationRuleInput): Promise<boolean> {
  return attempt("Kural eklenemedi", () => ipc.automation.addRule(rule));
}

export async function setRuleEnabled(id: string, enabled: boolean): Promise<void> {
  // Optimistic: the switch moves at once, the event reload confirms it.
  useAutomation.setState((s) => ({ rules: s.rules?.map((r) => (r.id === id ? { ...r, enabled } : r)) ?? null }));
  const ok = await attempt("Kural güncellenemedi", () => ipc.automation.setEnabled(id, enabled));
  if (!ok) void loadAutomation();
}

export async function removeRule(id: string): Promise<void> {
  await attempt("Kural silinemedi", () => ipc.automation.remove(id));
}

// ── Copy ──────────────────────────────────────────────────────────────────

export const TRIGGER_LABELS: Record<AutomationTrigger, string> = {
  gameLaunched: "Oyun açıldığında",
  gameExited: "Oyun kapandığında",
  saveSynced: "Kayıt yedeklendiğinde",
  saveSyncFailed: "Kayıt yedeklenemediğinde",
};

export function formatRate(kbps: number): string {
  return kbps >= 1024 && kbps % 1024 === 0 ? `${kbps / 1024} MB/sn` : `${kbps} KB/sn`;
}

export function describeAction(action: AutomationAction): string {
  switch (action.kind) {
    case "pauseDownloads":
      return "İndirmeleri duraklat";
    case "limitDownloads":
      return `İndirmeyi ${formatRate(action.kbps)} ile sınırla`;
    case "powerPlan":
      return action.plan === "highPerformance" ? "Yüksek Performans güç planı" : "Dengeli güç planı";
    case "notify":
      return "Bildirim göster";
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
