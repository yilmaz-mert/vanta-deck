/**
 * Pure formatting shared by every page. Relative `.ts` imports only: also
 * run by Node's test runner (`pnpm test`).
 */
import { getT } from "../i18n/index.ts";

const UNITS = ["B", "KB", "MB", "GB"] as const;

/** `0 B`, `512 B`, `3 KB`, `12.4 MB`, `1.5 GB`. Zero (or junk) is `0 B`, never `1 KB`. */
export function formatBytes(bytes: number): string {
  if (!Number.isFinite(bytes) || bytes <= 0) return "0 B";
  let unit = 0;
  let value = bytes;
  while (unit < UNITS.length - 1 && value >= 1024) {
    value /= 1024;
    unit += 1;
  }
  // Rounding must not print `1024 KB` / `1024.0 MB`: that is the next unit's `1`.
  const shown = unit >= 2 ? value.toFixed(1) : String(Math.round(value));
  if (unit < UNITS.length - 1 && Number(shown) >= 1024) return `${(Number(shown) / 1024).toFixed(1)} ${UNITS[unit + 1]}`;
  return `${shown} ${UNITS[unit]}`;
}

/** A transfer rate in the interface language: `640 KB/sn` (tr), `640 KB/s` (en). */
export function formatSpeed(bytesPerSec: number): string {
  return `${formatBytes(bytesPerSec)}/${getT().common.perSecond}`;
}
