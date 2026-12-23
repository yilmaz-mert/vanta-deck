/**
 * Whether a download, and the game in it, fit on their drives. Pure (no Tauri/React
 * import), so `pnpm test` runs it under Node.
 */
import type { DestinationSpace } from "../../lib/tauri.ts";

/**
 * Bytes missing for `selected` more; `0` when it fits, when nothing is
 * selected or when nobody knows how much is free. What the unfinished
 * downloads on that drive still have to write is spoken for, although it
 * still counts as free.
 */
export function missingBytes(space: DestinationSpace, selected: number): number {
  if (space.freeBytes === null || selected <= 0) return 0;
  return Math.max(0, selected + space.pendingBytes - space.freeBytes);
}

/** Drives are told apart by their letters; `null` = none (a network folder). */
export const driveOf = (path: string): string | null => /^[a-z]:/i.exec(path.trim())?.[0].toUpperCase() ?? null;

/** An unpacked game is about this many times its download: repacks are packed hard. Only an estimate. */
const UNPACKED = 2;

/**
 * Whether the drive a planned install goes to may be too small for it. How big
 * the game gets is known only once its files are here, so this only warns.
 * `beside` = the download goes to the same drive: until the install is through
 * both stand there, and `space.pendingBytes` is spoken for too.
 */
export function mayNotInstall(freeBytes: number | null, downloadBytes: number, beside: DestinationSpace | null): boolean {
  if (freeBytes === null || downloadBytes <= 0) return false;
  return freeBytes < downloadBytes * UNPACKED + (beside ? downloadBytes + beside.pendingBytes : 0);
}
