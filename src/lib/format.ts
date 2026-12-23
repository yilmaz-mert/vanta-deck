/**
 * Pure formatting shared by every page, in the interface language: `12,4 MB`
 * and `%42,3` in Turkish, `12.4 MB` and `42.3%` in English. Relative `.ts`
 * imports only: also run by Node's test runner (`pnpm test`).
 */
import { formatDecimal, getT } from "../i18n/index.ts";

const UNITS = ["B", "KB", "MB", "GB", "TB"] as const;

/** `0 B`, `512 B`, `3 KB`, `12,4 MB`, `1,5 GB`, `2,16 TB`. Zero (or junk) is `0 B`, never `1 KB`. */
export function formatBytes(bytes: number): string {
  if (!Number.isFinite(bytes) || bytes <= 0) return "0 B";
  let unit = 0;
  let value = bytes;
  while (unit < UNITS.length - 1 && value >= 1024) {
    value /= 1024;
    unit += 1;
  }
  // A tenth of a terabyte is a whole game: two decimals there.
  const digits = () => (unit === 4 ? 2 : unit >= 2 ? 1 : 0);
  // Rounding must not print `1024 KB` / `1024,0 MB`: that is the next unit's `1`.
  if (unit < UNITS.length - 1 && Number(value.toFixed(digits())) >= 1024) {
    value = 1;
    unit += 1;
    return `${formatDecimal(value, Math.max(1, digits()))} ${UNITS[unit]}`;
  }
  return `${formatDecimal(value, digits())} ${UNITS[unit]}`;
}

/** `formatBytes`, except that sizes under 1 KB (also `0`) stay exact. */
export function formatSize(bytes: number): string {
  return bytes < 1024 ? `${bytes} B` : formatBytes(bytes);
}

/** A size inside a sentence: `914 GB`, not `914,0 GB`; `13,5 GB` stays. */
export const plainSize = (bytes: number): string => formatSize(bytes).replace(/[.,]0(?= )/, "");

/** A transfer rate in the interface language: `640 KB/sn` (tr), `640 KB/s` (en). */
export function formatSpeed(bytesPerSec: number): string {
  return `${formatBytes(bytesPerSec)}/${getT().common.perSecond}`;
}

/**
 * The one way progress is written: a share (0–1) with one decimal, rounded
 * down so `100` means done — and then without a decimal.
 */
export function formatPercent(share: number): string {
  const held = Number.isFinite(share) ? Math.min(1, Math.max(0, share)) : 0;
  // The tiny addition undoes binary fractions (0.29 × 1000 = 289.99…).
  const percent = Math.floor(held * 1000 + 1e-6) / 10;
  return getT().common.percent(formatDecimal(percent, percent === 100 ? 0 : 1));
}

/** A measured share (0–100) in whole percents: `%42` (tr), `42%` (en). Not for progress: it rounds to the nearest. */
export function formatWholePercent(percent: number): string {
  return getT().common.percent(String(Math.round(percent)));
}

/** `54 °C` */
export function formatTemp(celsius: number): string {
  return `${Math.round(celsius)} °C`;
}

/** `45 sn`, `12 dk`, `3 sa 5 dk`, `2 gün` (in the interface language). */
export function formatEta(secs: number): string {
  const t = getT().torrent.eta;
  if (secs < 60) return t.seconds(Math.max(1, Math.round(secs)));
  const mins = Math.round(secs / 60);
  if (mins < 60) return t.minutes(mins);
  const hours = Math.floor(mins / 60);
  if (hours < 48) return mins % 60 === 0 ? t.hours(hours) : t.hoursMinutes(hours, mins % 60);
  return t.days(Math.round(hours / 24));
}
