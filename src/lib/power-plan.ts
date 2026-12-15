/**
 * The active Windows power plan's name in the interface language (pure; run
 * by `pnpm test` too). Windows words a plan in its own language, so the
 * built-in ones are known by GUID; any other plan keeps the name Windows gives.
 */
import type { ActivePowerPlan } from "./tauri.ts";
import { getT, type Messages } from "../i18n/index.ts";

export const POWER_SAVER_GUID = "a1841308-3541-4fab-bc81-f71556f20b4a";

const BUILT_IN: Readonly<Record<string, keyof Messages["automation"]["plans"]>> = {
  "381b4222-f694-41f0-9685-ff5bb260df2e": "balanced",
  "8c5e7fda-e8bf-4a96-9a85-a6e23a8c635c": "highPerformance",
  [POWER_SAVER_GUID]: "powerSaver",
  "e9a42b02-d5df-448d-aa00-03f14749eb61": "ultimatePerformance",
};

/** `null` = not read, or a plan Windows gave no name for. */
export function powerPlanName(plan: ActivePowerPlan | null | undefined): string | null {
  if (!plan) return null;
  const known = BUILT_IN[plan.guid.toLowerCase()];
  return known ? getT().automation.plans[known] : plan.name;
}
