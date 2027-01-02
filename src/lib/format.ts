/**
 * Pure formatting shared by every page, in the interface language: `12,4 MB`
 * and `%42,3` in Turkish, `12.4 MB` and `42.3%` in English. Relative `.ts`
 * imports only: also run by Node's test runner (`pnpm test`).
 */
import { formatDecimal, getT } from "../i18n/index.ts";

const UNITS = ["B", "KB", "MB", "GB", "TB"] as const;

/** `0 B`, `512 B`, `3 KB`, `12,4 MB`, `1,5 GB`, `2,16 TB`. Zero (or junk) is `0 B`, never `1 KB`. */
export function formatBytes(bytes: number): string {
  return written(bytes, 1024);
}

/** In the largest unit that leaves fewer than `most` of it. */
function written(bytes: number, most: number): string {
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
  if (unit < UNITS.length - 1 && Number(value.toFixed(digits())) >= most) {
    value = 1;
    unit += 1;
  }
  return `${formatDecimal(value, digits())} ${UNITS[unit]}`;
}

const FROM = /^fr?om?\s+/i;
const PART = String.raw`\d+(?:[.,]\d+)?(?:\s*[KMGT]B)?`;
/** The sizes at the start; notes may follow (`26 GB (two versions)`). */
const SIZES = new RegExp(String.raw`^${PART}(?:\s*(?:[/~+–-]|or)\s*${PART})*(?=[\s([]|$)`, "i");
/** `1,234 MB`: a comma with three digits behind it parts thousands (as the size itself is read, `parse.rs`). */
const THOUSANDS = /,(?=\d{3}(?!\d))/g;

interface WrittenSize {
  /** As it was written, with a dot. */
  number: string;
  unit: string;
}

/**
 * A size as a catalog wrote it, in the interface language: `6.98 GB` → `6,98 GB`, `from 26 GB` →
 * `26 GB+` (it depends on what is picked), `3/3.1 GB` → `3–3,1 GB`. Anything else stays as it came.
 */
export function formatSizeText(text: string): string {
  const least = FROM.test(text);
  const written = text.replace(FROM, "").replace(/\s*selective download\s*/i, "").replace(THOUSANDS, "").trim();
  const sizes = SIZES.exec(written)?.[0];
  // `from 116.1 GB (MR) or from 101 GB (TR)` says more than one size can.
  if (!sizes || /\bor\s+from\b/i.test(written)) return text;
  let unit = "";
  // From behind: in `3/3.1 GB` the unit also counts for what stands before it.
  const parts = [...sizes.matchAll(new RegExp(PART, "gi"))].reverse().map(([part]): WrittenSize => {
    unit = /[KMGT]B/i.exec(part)?.[0].toUpperCase() ?? unit;
    return { number: part.replace(/\s*[KMGT]B/i, "").replace(",", "."), unit };
  });
  const [end, start] = [parts[0], parts.at(-1)];
  if (!start || !end || start.unit === "" || end.unit === "") return text;
  const amount = (size: WrittenSize) => Number(size.number) * 1024 ** UNITS.findIndex((name) => name === size.unit);
  const sum = sizes.includes("+") && parts.length === 2;
  // `88.5/86.1 GB`: the smaller one first. `828 MB/1 MB` is a slip, not a range.
  const turned = !sum && amount(end) < amount(start) && amount(start) < 100 * amount(end);
  const [first, last] = turned ? [end, start] : [start, end];
  const number = (size: WrittenSize) => formatDecimal(Number(size.number), size.number.split(".")[1]?.length ?? 0);
  const whole = (size: WrittenSize) => `${number(size)} ${size.unit}`;
  const joined = (sign: string) => `${first.unit === last.unit ? number(first) : whole(first)}${sign}${whole(last)}`;
  const shown = sum ? joined(" + ") : !least && amount(last) > amount(first) ? joined("–") : whole(first);
  return least ? `${shown}+` : shown;
}

/** `formatBytes`, except that sizes under 1 KB (also `0`) stay exact. */
export function formatSize(bytes: number): string {
  return bytes < 1024 ? `${bytes} B` : formatBytes(bytes);
}

/** A size inside a sentence: `914 GB`, not `914,0 GB`; `13,5 GB` stays. */
export const plainSize = (bytes: number): string => formatSize(bytes).replace(/[.,]0(?= )/, "");

/** A transfer rate in the interface language: `640 KB/sn` (tr), `640 KB/s` (en). Never four digits: `1013 KB` is `1,0 MB`. */
export function formatSpeed(bytesPerSec: number): string {
  return `${written(bytesPerSec, 1000)}/${getT().common.perSecond}`;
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

/** A place in a film: `41:12`, `1:02:10`. */
export function formatClock(secs: number): string {
  const whole = Math.max(0, Math.floor(secs));
  const two = (n: number) => String(n).padStart(2, "0");
  const [hours, mins, rest] = [Math.floor(whole / 3600), Math.floor(whole / 60) % 60, two(whole % 60)];
  return hours > 0 ? `${hours}:${two(mins)}:${rest}` : `${mins}:${rest}`;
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
