/**
 * Pure disk-pressure rules shared by the drive cards, the overview and the
 * storage tab's suggestion strip. Type-only imports: also run by Node's test
 * runner (`pnpm test`).
 */
import type { Drive } from "@/lib/tauri";

/** From this share of the drive in use, the UI warns. */
export const CROWDED_RATIO = 0.85;

type Space = Pick<Drive, "totalBytes" | "freeBytes">;

/** Used share of a drive, 0..1. */
export function usedRatio(drive: Space): number {
  if (drive.totalBytes <= 0) return 0;
  return Math.min(1, Math.max(0, (drive.totalBytes - drive.freeBytes) / drive.totalBytes));
}

/** Whole percent in use (`89`). */
export function usedPercent(drive: Space): number {
  return Math.round(usedRatio(drive) * 100);
}

/** `true` from 85 % in use. */
export function isCrowded(drive: Space): boolean {
  return usedRatio(drive) >= CROWDED_RATIO;
}

/**
 * The drive the suggestion strip is about: the system drive when it is
 * crowded. Cache cleaning only frees space on the drive of the user profile,
 * so another full drive gets no "clean up" hint.
 */
export function crowdedSystemDrive<T extends Space & Pick<Drive, "isSystem">>(drives: readonly T[]): T | null {
  return drives.find((d) => d.isSystem && isCrowded(d)) ?? null;
}

export interface Crumb {
  label: string;
  /** Folder the crumb leads to. */
  path: string;
}

/**
 * `D:\Games\Hades` → `D:\` › `Games` › `Hades`, each with the folder it
 * opens. Paths that are not `X:\…` (UNC, odd prefixes) yield no crumbs.
 */
export function breadcrumbs(path: string): Crumb[] {
  const match = /^([A-Za-z]:)(?:\\+(.*?))?\\*$/.exec(path.trim());
  if (!match) return [];
  const drive = match[1] ?? "";
  const crumbs: Crumb[] = [{ label: `${drive}\\`, path: `${drive}\\` }];
  let at = drive;
  for (const part of (match[2] ?? "").split("\\").filter((p) => p !== "")) {
    at = `${at}\\${part}`;
    crumbs.push({ label: part, path: at });
  }
  return crumbs;
}
