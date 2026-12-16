/**
 * Pure rules of the DPI tab: which strips are shown, what a typed address
 * means, what the profile search suggests. No Tauri or React import, so
 * `pnpm test` loads it (`scripts/dpi-view.test.mjs`). Rust checks every name
 * again and is the authority.
 */
import type { DpiAccessResult, DpiProfileId, DpiProfileSearch, DpiState } from "@/lib/tauri";

/** In the order they are shown: the default first. */
export const DPI_PROFILES: readonly DpiProfileId[] = ["turkey_balanced", "turkey_disorder", "turkey_fake_ttl_low", "turkey_minimal"];

/** A notice above the settings, most pressing first. */
export type DpiStrip = "repair" | "doh" | "conflict" | "held" | "update";

export function strips(state: DpiState): DpiStrip[] {
  if (state.status.state === "notInstalled") return [];
  const broken = state.filesMissing || state.status.state === "needsElevation";
  const shown: Array<[DpiStrip, boolean]> = [
    ["repair", broken],
    // `null` = not known yet: no alarm on a guess.
    ["doh", state.dohActive === false],
    ["conflict", state.conflictingProcesses.length > 0],
    ["held", state.heldByRule],
    // A repair updates too.
    ["update", state.updateAvailable && !broken],
  ];
  return shown.filter(([, on]) => on).map(([id]) => id);
}

const REPAIRABLE: ReadonlySet<string> = new Set([
  "dpi.antivirus",
  "dpi.denied",
  "dpi.configNotWritten",
  "dpi.listNotWritten",
  "dpi.configUnreadable",
  "dpi.dataDirUnsafe",
  "dpi.driverMissing",
  "dpi.driverBlocked",
  "dpi.notElevated",
  "dpi.serviceFailed",
]);

/** Whether installing again can help with this failure. */
export function canRepair(code: string | undefined): boolean {
  return code !== undefined && REPAIRABLE.has(code);
}

/**
 * The domain in what was typed or pasted: a whole address is fine, `*.` and
 * `www.` go (subdomains are covered anyway), `ş` and friends become their
 * `xn--` form. `null` = no domain in it.
 */
export function domainOf(typed: string): string | null {
  const text = typed.trim().replace(/^\*\./, "");
  if (text === "" || /\s/.test(text)) return null;
  let host: string;
  try {
    host = new URL(/^[a-z][a-z0-9+.-]*:\/\//i.test(text) ? text : `https://${text}`).hostname;
  } catch {
    return null;
  }
  host = host.replace(/\.$/, "");
  if (/^www\.[^.]+\./.test(host)) host = host.slice("www.".length);
  // A number at the end is an IP address; without a dot it is a computer's name.
  return host.includes(".") && !/(^|\.)\d+$/.test(host) && !host.startsWith("[") ? host : null;
}

/** How one site did. `null` = not asked. */
export function resultOf(results: readonly DpiAccessResult[], target: DpiAccessResult["target"]): DpiAccessResult | null {
  return results.find((r) => r.target === target) ?? null;
}

/** What to say after the search: nothing worked, stay, or a better one. */
export function advice(search: DpiProfileSearch, chosen: DpiProfileId): { kind: "none" } | { kind: "stay" } | { kind: "change"; to: DpiProfileId } {
  if (search.best === null) return { kind: "none" };
  return search.best === chosen ? { kind: "stay" } : { kind: "change", to: search.best };
}

/** `next`, with the parts that did not change kept as they were: a poll then redraws only what moved. */
export function merge(previous: DpiState | null, next: DpiState): DpiState {
  if (previous === null) return next;
  const keep = <K extends keyof DpiState>(key: K): DpiState[K] => (JSON.stringify(previous[key]) === JSON.stringify(next[key]) ? previous[key] : next[key]);
  const merged: DpiState = {
    ...next,
    status: keep("status"),
    counters: keep("counters"),
    warning: keep("warning"),
    settings: keep("settings"),
    autoLearned: keep("autoLearned"),
    include: keep("include"),
    exclude: keep("exclude"),
    conflictingProcesses: keep("conflictingProcesses"),
  };
  return (Object.keys(merged) as Array<keyof DpiState>).every((key) => merged[key] === previous[key]) ? previous : merged;
}
