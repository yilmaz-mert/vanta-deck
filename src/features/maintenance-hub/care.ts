/**
 * Pure rules of the maintenance center: which caches are shader caches,
 * what counts as cleanable, how ready the runtimes are. Type-only imports:
 * also run by Node's test runner (`pnpm test`).
 */
import type { ActivePowerPlan, CacheId, CacheTarget, CompletedDownload, FeatureState, Readiness, RuntimeStatus } from "@/lib/tauri";
import { getT } from "../../i18n/index.ts";
import { POWER_SAVER_GUID, powerPlanName } from "../../lib/power-plan.ts";

/** GPU/driver shader caches: harmless to delete, but games rebuild them on the next launch. */
export function isShaderCache(target: Pick<CacheTarget, "group">): boolean {
  return target.group === "shader";
}

export type CacheCategory = "shader" | "temp" | "apps" | "backups";

export function categoryLabel(category: CacheCategory): string {
  return getT().maintenance.categories[category];
}

export function categoryOf(target: Pick<CacheTarget, "id" | "group">): CacheCategory {
  if (isShaderCache(target)) return "shader";
  switch (target.id) {
    case "userTemp":
      return "temp";
    case "steamHtml":
    case "epicWeb":
    case "discordCache":
      return "apps";
    default:
      return "backups";
  }
}

/** A target that exists on this PC and has something to remove. */
export function isCleanable(target: CacheTarget): boolean {
  return target.path !== null && target.bytes > 0;
}

/** What a clean of everything would free. */
export function cleanableBytes(caches: readonly CacheTarget[]): number {
  return caches.filter(isCleanable).reduce((sum, c) => sum + c.bytes, 0);
}

/** Cleanable bytes per category, biggest first; empty categories are left out. */
export function cleanableByCategory(caches: readonly CacheTarget[]): Array<{ category: CacheCategory; bytes: number }> {
  const totals = new Map<CacheCategory, number>();
  for (const c of caches.filter(isCleanable)) {
    const category = categoryOf(c);
    totals.set(category, (totals.get(category) ?? 0) + c.bytes);
  }
  return [...totals].map(([category, bytes]) => ({ category, bytes })).sort((a, b) => b.bytes - a.bytes);
}

/** Cleanable bytes split in the two groups of the page: ordinary cleanup and shader caches. */
export function cleanableSplit(caches: readonly CacheTarget[]): { safe: number; shader: number } {
  let safe = 0;
  let shader = 0;
  for (const c of caches.filter(isCleanable)) {
    if (isShaderCache(c)) shader += c.bytes;
    else safe += c.bytes;
  }
  return { safe, shader };
}

/** The two sub-lists of the cache panel; targets keep the order Rust sent. */
export function groupCaches(caches: readonly CacheTarget[]): { safe: CacheTarget[]; shader: CacheTarget[] } {
  return { safe: caches.filter((c) => !isShaderCache(c)), shader: caches.filter(isShaderCache) };
}

/** Targets pre-ticked when the list opens: never a shader cache (it costs a rebuild), and never the PC-wide `%TEMP%`. */
export function defaultSelection(caches: readonly CacheTarget[]): Set<CacheId> {
  return new Set(caches.filter((c) => isCleanable(c) && !isShaderCache(c) && c.id !== "userTemp").map((c) => c.id));
}

/** `installed` of `total` runtimes. */
export function runtimeReadiness(runtimes: readonly RuntimeStatus[]): { ready: number; total: number; missing: number } {
  const ready = runtimes.filter((r) => r.state === "installed").length;
  return { ready, total: runtimes.length, missing: runtimes.length - ready };
}

/** The runtimes that are not (fully) installed. */
export function missingRuntimes(runtimes: readonly RuntimeStatus[]): RuntimeStatus[] {
  return runtimes.filter((r) => r.state !== "installed");
}

/** The runtimes section stays folded away while nothing is missing. */
export function runtimesOpenByDefault(runtimes: readonly RuntimeStatus[]): boolean {
  return missingRuntimes(runtimes).length > 0;
}

// ── Game readiness (read-only Windows settings) ───────────────────────────

export type ReadinessTone = "good" | "attention" | "unknown";

export interface ReadinessLine {
  label: string;
  /** For the one-line strip: "Game Mode", "HAGS", "Güç Planı". */
  short: string;
  value: string;
  tone: ReadinessTone;
  hint: string;
}

/** Game Mode: on is good; off deserves a look; no value = the Windows default. */
export function gameModeLine(state: FeatureState): ReadinessLine {
  const r = getT().maintenance.readiness;
  const base = { label: r.gameModeLabel, short: "Game Mode", hint: r.gameModeHint };
  if (state === "on") return { ...base, value: r.on, tone: "good" };
  if (state === "off") return { ...base, value: r.off, tone: "attention" };
  return { ...base, value: r.default, tone: "unknown" };
}

/** HAGS: the registry value `HwSchMode = 2` is on; no value = unsupported or never set. */
export function hagsLine(state: FeatureState): ReadinessLine {
  const r = getT().maintenance.readiness;
  const base = { label: r.hagsLabel, short: "HAGS", hint: r.hagsHint };
  if (state === "on") return { ...base, value: r.on, tone: "good" };
  if (state === "off") return { ...base, value: r.off, tone: "unknown" };
  return { ...base, value: r.notSet, tone: "unknown" };
}

/** A power-saving plan throttles the CPU while playing; any other readable plan is fine. */
export function powerPlanLine(plan: ActivePowerPlan | null): ReadinessLine {
  const r = getT().maintenance.readiness;
  const base = { label: r.powerLabel, short: r.powerShort };
  const value = powerPlanName(plan);
  if (plan === null || value === null) return { ...base, value: r.unreadable, tone: "unknown", hint: "powercfg /getactivescheme" };
  // A manufacturer's own saver plan is only known by its name.
  if (plan.guid === POWER_SAVER_GUID || /tasarruf|saver/i.test(plan.name ?? "")) return { ...base, value, tone: "attention", hint: r.powerSaverHint };
  return { ...base, value, tone: "good", hint: "powercfg /getactivescheme" };
}

export function readinessLines(readiness: Readiness): ReadinessLine[] {
  return [gameModeLine(readiness.gameMode), hagsLine(readiness.hags), powerPlanLine(readiness.powerPlan)];
}

/**
 * Finished downloads that only take up room now: their game is installed (and
 * still there), the setup files are too, and they are not the game's own
 * folder. The biggest first.
 */
export function leftoverSetups(completed: readonly CompletedDownload[]): CompletedDownload[] {
  return completed
    .filter((item) => item.present && item.installed !== null && !item.inPlace && item.setups.length > 0)
    .sort((a, b) => b.totalBytes - a.totalBytes);
}
