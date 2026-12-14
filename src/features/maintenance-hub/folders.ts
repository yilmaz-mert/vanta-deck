/**
 * Pure helpers of the storage tab's folder list and drive choice. Type-only
 * imports: also run by Node's test runner (`pnpm test`).
 */
import type { Drive, FolderEntry, GameStorage } from "@/lib/tauri";

/** Entries to list and how many empty Windows housekeeping folders were left out. */
export function visibleEntries(entries: readonly FolderEntry[], showHidden: boolean): { shown: FolderEntry[]; hiddenCount: number } {
  const hiddenCount = entries.filter((e) => e.hidden).length;
  return { shown: showHidden ? [...entries] : entries.filter((e) => !e.hidden), hiddenCount };
}

/** `C:\` and `c:` and `C:\Games` all lead to `c:` — the key of a drive's cached analysis. */
export function driveKey(path: string): string {
  return (path.trim().slice(0, 2) || path).toLowerCase();
}

/**
 * The drive the storage tab opens on: the one holding the most library
 * games; with no games, or no measured drive among them, the system drive;
 * else the first drive.
 */
export function defaultDrive(drives: readonly Drive[], games: readonly Pick<GameStorage, "drive">[] | null): Drive | null {
  if (drives.length === 0) return null;
  const counts = new Map<string, number>();
  for (const g of games ?? []) {
    if (g.drive) counts.set(driveKey(g.drive), (counts.get(driveKey(g.drive)) ?? 0) + 1);
  }
  let best: Drive | null = null;
  let bestCount = 0;
  for (const d of drives) {
    const n = counts.get(driveKey(d.mount)) ?? 0;
    if (n > bestCount) {
      best = d;
      bestCount = n;
    }
  }
  return best ?? drives.find((d) => d.isSystem) ?? drives[0] ?? null;
}
