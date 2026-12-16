/**
 * Pure rules of the live hardware numbers: the last minute the cards draw, and
 * when the page has to ask again what the service is. No Tauri or React
 * import, so `pnpm test` loads it (`scripts/hardware-view.test.mjs`).
 */
import type { HardwareState, HardwareTelemetry } from "@/lib/tauri";
import { HISTORY_SECONDS } from "./speed-history.ts";

/** One second of what the cards draw; `null` = not known then. */
export interface HardwareSample {
  /** Milliseconds. */
  at: number;
  cpuTemp: number | null;
  cpuLoad: number | null;
  gpuTemp: number | null;
  gpuLoad: number | null;
  /** Percent. */
  memory: number | null;
}

/** The share of memory in use, in percent. */
export function memoryPercent({ usedBytes, totalBytes }: { usedBytes: number; totalBytes: number }): number | null {
  return totalBytes > 0 ? (usedBytes / totalBytes) * 100 : null;
}

export function sampleOf({ readings }: HardwareTelemetry, at: number): HardwareSample {
  const gpu = readings.gpus[0];
  return {
    at,
    cpuTemp: readings.cpu.tempC,
    cpuLoad: readings.cpu.loadPercent,
    gpuTemp: gpu?.tempC ?? null,
    gpuLoad: gpu?.loadPercent ?? null,
    memory: memoryPercent(readings.memory),
  };
}

/** The service answers a command between two seconds: that replaces the second, it does not add one. */
const SAME_SECOND_MS = 600;
/** Nobody looked for this long: a line across the gap would be made up. */
const GAP_MS = 5000;

/** The last minute, with `next` in it. */
export function remember(history: readonly HardwareSample[], next: HardwareSample): HardwareSample[] {
  const last = history[history.length - 1];
  if (last === undefined || next.at - last.at > GAP_MS || next.at < last.at) return [next];
  const kept = next.at - last.at < SAME_SECOND_MS ? history.slice(0, -1) : history;
  return [...kept, next].slice(-HISTORY_SECONDS);
}

/**
 * The line of a series in a `width × height` box, in pieces: an unknown value
 * ends one and the next known one starts another. One slot per second, from
 * the left edge on, like the download chart.
 */
export function linePieces(
  values: ReadonlyArray<number | null>,
  width: number,
  height: number,
  [min, max]: readonly [number, number],
  slots = HISTORY_SECONDS,
): Array<Array<[number, number]>> {
  const step = width / Math.max(1, slots - 1);
  const pieces: Array<Array<[number, number]>> = [];
  let open: Array<[number, number]> | null = null;
  values.forEach((value, i) => {
    if (value === null || !Number.isFinite(value)) {
      open = null;
      return;
    }
    if (open === null) {
      open = [];
      pieces.push(open);
    }
    const share = Math.min(1, Math.max(0, (value - min) / (max - min)));
    open.push([round(i * step), round(height - share * height)]);
  });
  return pieces;
}

const round = (n: number) => Math.round(n * 100) / 100;

/**
 * The measurements say that the service is not what the page thinks: it was
 * started or stopped elsewhere, or a rule changed its profile.
 */
export function outOfStep(state: HardwareState, { service }: HardwareTelemetry): boolean {
  const running = state.status.state === "running";
  if (service === null) return running;
  return !running || service.profile !== (state.heldProfile ?? state.activeProfile);
}
