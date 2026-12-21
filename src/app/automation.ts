/**
 * Automation rules and history, shared by the maintenance hub, the overview
 * card and the palette. Follows `vanta://automation-changed`; a "notify"
 * rule's `vanta://automation-notice` becomes an in-app notice. Read with selectors.
 *
 * The engine's `status` (its power plan read spawns `powercfg`) is read only
 * while a view that shows it is on screen (`useAutomationStatus`) and the
 * window can be seen; a change meanwhile marks it stale for the next look.
 */
import { useEffect } from "react";
import { create } from "zustand";
import {
  type AutomationLog,
  type AutomationNotice,
  type AutomationRule,
  type AutomationRuleInput,
  type AutomationTemplate,
  type DryRun,
  type EngineStatus,
  errorMessage,
  events,
  ipc,
} from "@/lib/tauri";
import { getT } from "@/i18n";
import { ruleDisplayName } from "./automation-copy";
import { type Notice, notify } from "./notices";

interface AutomationState {
  /** `null` until the first load. */
  rules: AutomationRule[] | null;
  logs: AutomationLog[];
  /** The power plan, rules in force and a sleep countdown; `null` until read. */
  status: EngineStatus | null;
}

export const useAutomation = create<AutomationState>()(() => ({ rules: null, logs: [], status: null }));

let latest = 0;
let latestStatus = 0;
/** Views on screen that show the status (`useAutomationStatus`). */
let statusViewers = 0;
/** The status may have changed since it was read (or was never read). */
let statusStale = true;
let followingVisibility = false;

async function loadStatus(): Promise<void> {
  const request = ++latestStatus;
  statusStale = false;
  const status = await ipc.automation.status().catch(() => null);
  if (request === latestStatus && status) useAutomation.setState({ status });
}

/** Reads the status now if somebody can see it, else leaves it for the next look. */
function statusIfLooked(): void {
  if (statusViewers > 0 && !document.hidden) void loadStatus();
  else statusStale = true;
}

function followVisibility(): void {
  if (followingVisibility) return;
  followingVisibility = true;
  document.addEventListener("visibilitychange", () => {
    if (statusStale && statusViewers > 0 && !document.hidden) void loadStatus();
  });
}

/** Keeps the engine's status current while the component is on screen. */
export function useAutomationStatus(): void {
  useEffect(() => {
    followVisibility();
    statusViewers += 1;
    if (statusStale && !document.hidden) void loadStatus();
    return () => {
      statusViewers -= 1;
    };
  }, []);
}

export async function loadAutomation(): Promise<void> {
  const request = ++latest;
  statusIfLooked();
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
  // A rule's own notice: background work, so it waits while a game runs (its name is the summary's subject).
  // Rust sends the stored name; a template rule's shows in the interface language.
  void events.onAutomationNotice((notice) => notify(ruleNotice(notice)));
}

/** A rule's own notice (also one that came while the window slept). */
export function ruleNotice({ title, message }: AutomationNotice): Omit<Notice, "id"> {
  const name = ruleDisplayName(title);
  return { tone: "info", title: name, message, kind: "rule", subject: name };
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

/** `gameId` narrows the templates that take a game (competitive mode, Cloud Save on exit). */
export async function addTemplate(template: AutomationTemplate, gameId: string | null = null): Promise<void> {
  const ok = await attempt(getT().automation.notices.templateFailed, () => ipc.automation.addTemplate(template, gameId));
  if (ok) notify({ tone: "success", title: getT().automation.notices.ruleAdded });
}

/** "Test": previews what the rule would do on this PC (nothing is changed); `null` after an error notice. */
export async function testRule(id: string): Promise<DryRun | null> {
  try {
    return await ipc.automation.testRule(id);
  } catch (e) {
    notify({ tone: "error", title: getT().automation.notices.testFailed, message: errorMessage(e) });
    return null;
  }
}

export async function addRule(rule: AutomationRuleInput): Promise<boolean> {
  return attempt(getT().automation.notices.addFailed, () => ipc.automation.addRule(rule));
}

export async function setRuleEnabled(id: string, enabled: boolean): Promise<void> {
  // Optimistic: the switch moves at once, the event reload confirms it.
  useAutomation.setState((s) => ({ rules: s.rules?.map((r) => (r.id === id ? { ...r, enabled } : r)) ?? null }));
  const ok = await attempt(getT().automation.notices.updateFailed, () => ipc.automation.setEnabled(id, enabled));
  if (!ok) void loadAutomation();
}

export async function removeRule(id: string): Promise<void> {
  await attempt(getT().automation.notices.removeFailed, () => ipc.automation.remove(id));
}

// ── Copy (pure; lives in `automation-copy.ts` so Node's test runner can load it) ──

export { ACTION_TRIGGER, actionFits, describeAction, DPI_CHOICES, dpiChoiceLabel, engineBand, FAN_CHOICES, fanProfileName, parseProgramNames, PROTECTED_HINT, formatRate, LASTING_ACTIONS, revertsOnExit, ruleDisplayName, ruleFlow, TEMPLATE_RULE_NAMES, AUTOMATION_TRIGGERS, triggerLabel, triggerHasGame } from "./automation-copy";
