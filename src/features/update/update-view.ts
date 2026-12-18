/**
 * What the title bar shows for an update (Step 16.1). Pure: tested in
 * `scripts/update-view.test.mjs`.
 *
 * Nothing while the app is up to date, while it asks, or while it cannot ask:
 * the chip appears only when there is something to do, and only the download
 * has a colour.
 */
import type { BusyItem, UpdateStatus } from "../../lib/tauri.ts";

export type UpdateChip =
  | { kind: "none" }
  | { kind: "available"; version: string }
  /** `share` is 0–1, `null` while the size is unknown. */
  | { kind: "downloading"; version: string; share: number | null }
  | { kind: "ready"; version: string; waiting: BusyItem[] }
  | { kind: "installing"; version: string }
  | { kind: "failed"; version: string; signature: boolean };

export function updateChip(status: UpdateStatus | null): UpdateChip {
  const phase = status?.phase;
  switch (phase?.state) {
    case undefined:
    case "idle":
      return { kind: "none" };
    case "available":
      return { kind: "available", version: phase.version };
    case "downloading":
      return {
        kind: "downloading",
        version: phase.version,
        share: phase.total ? Math.min(1, Math.max(0, phase.done / phase.total)) : null,
      };
    case "ready":
      return { kind: "ready", version: phase.version, waiting: phase.waiting };
    case "installing":
      return { kind: "installing", version: phase.version };
    case "failed":
      return { kind: "failed", version: phase.version, signature: phase.step === "signature" };
  }
}

/** One line for Settings: where things stand. */
export type UpdateLine =
  | { kind: "checking" }
  | { kind: "unreachable" }
  | { kind: "upToDate"; at: number }
  | { kind: "never" }
  | { kind: "offered"; version: string };

export function updateLine(status: UpdateStatus): UpdateLine {
  if (status.checking) return { kind: "checking" };
  if (status.phase.state !== "idle") return { kind: "offered", version: status.phase.version };
  if (status.checkFailed) return { kind: "unreachable" };
  return status.checkedAt === null ? { kind: "never" } : { kind: "upToDate", at: status.checkedAt };
}
