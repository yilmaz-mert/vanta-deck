/**
 * Whether a download fits on the drive it would go to. Pure (no Tauri/React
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
