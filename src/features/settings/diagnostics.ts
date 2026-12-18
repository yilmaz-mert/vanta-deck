/**
 * Step 16 F5: the text "Tanı Bilgisini Kopyala" puts on the clipboard, and
 * the preview shows before it. English and the same in every language: it is
 * read by whoever helps. Rust has already masked the log lines; a service's
 * error message is left out (only its code), as on the service cards.
 * Pure, so `pnpm test` loads it (`scripts/diagnostics.test.mjs`).
 */
import type { DiagnosticsReport, HardwareState, ServiceStatus } from "@/lib/tauri";

/** How many log lines the preview and the copy hold. */
export const DIAGNOSTICS_LINES = 200;

const yes = (on: boolean): string => (on ? "yes" : "no");

const STATES: Record<Exclude<ServiceStatus["state"], "error">, string> = {
  notInstalled: "not installed",
  stopped: "stopped",
  needsElevation: "needs elevation",
  running: "running",
};

function status(s: ServiceStatus | null): string {
  if (s === null) return "unknown";
  if (s.state === "error") return `error (${s.code})`;
  return STATES[s.state];
}

/** Always one decimal and a dot, whatever the interface language. */
const mb = (bytes: number): string => `${(Math.max(0, bytes) / 1024 ** 2).toFixed(1)} MB`;

/** `hardware` / `dpi` are `null` when their command did not answer. */
export function diagnosticsText(report: DiagnosticsReport, hardware: HardwareState | null, dpi: ServiceStatus | null): string {
  const hw = hardware?.status ?? null;
  const hwMore = hardware && hw?.state !== "notInstalled" ? `, version ${hardware.serviceVersion}, starts with Windows: ${yes(hardware.startOnBoot)}` : "";
  const lines = [
    `Vanta Deck ${report.version}`,
    `Windows: ${report.windows ?? "unknown"}`,
    "Services:",
    `  VantaDeckHw: ${status(hw)}${hwMore}`,
    `  VantaDeckDpi: ${status(dpi)}`,
    `Log: ${report.logFiles} ${report.logFiles === 1 ? "file" : "files"}, ${mb(report.logBytes)}, kept ${report.keepDays} days.` +
      (report.logTail.length > 0 ? ` Last ${report.logTail.length} lines; names, paths, addresses, e-mails and SIDs masked:` : " No lines yet."),
    ...report.logTail,
  ];
  return lines.join("\n");
}

/** A preview line cut into plain text and the masks Rust put in (`<path>`, `<name>`…), so they can be shown as such. */
export function maskParts(line: string): Array<{ text: string; mask: boolean }> {
  return line
    .split(/(<[a-z]+>)/)
    .filter((part) => part !== "")
    .map((part) => ({ text: part, mask: /^<[a-z]+>$/.test(part) }));
}
