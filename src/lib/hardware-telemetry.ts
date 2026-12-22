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
  /** RPM by fan. */
  fans: Partial<Record<string, number | null>>;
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
    fans: Object.fromEntries(readings.fans.map((fan) => [fan.id, fan.rpm])),
  };
}

/**
 * A fan socket apart from what its fan does this second. The page's rows are
 * built from these, so they are drawn again only when a socket changes.
 */
export interface FanSocket {
  id: string;
  /** The chip's name for it. */
  label: string;
  controllable: boolean;
  /** Cools the processor: never stopped. */
  cpu: boolean;
  /** Nothing seems to be plugged in. */
  empty: boolean;
}

export function socketsOf({ readings, service }: HardwareTelemetry): FanSocket[] {
  return readings.fans.map(({ id, label, controllable, cpu = false, rpm }) => {
    const calibration = service?.calibrations[id];
    const empty = (rpm ?? 0) === 0 && (calibration === undefined ? !controllable : !calibration.connected);
    return { id, label, controllable, cpu, empty };
  });
}

/** `before` itself while nothing changed. */
export function keepSockets(before: FanSocket[], next: FanSocket[]): FanSocket[] {
  return JSON.stringify(before) === JSON.stringify(next) ? before : next;
}

/**
 * The sockets after one more second. A lost answer keeps them, and so does an
 * empty list from a service of an earlier version that could not read the
 * chip because another program held the bus.
 */
export function nextSockets(before: FanSocket[], telemetry: HardwareTelemetry, answer: ServiceAnswer): FanSocket[] {
  if (telemetry.service === null && answer === "yes") return before;
  const next = socketsOf(telemetry);
  if (next.length === 0 && telemetry.service?.driver.problems.some((p) => p.code === "hardware.busBusy")) return before;
  return keepSockets(before, next);
}

/** Whether the service that should be running answers: `waiting` = not yet (it has just started), `no` = it should have by now. */
export type ServiceAnswer = "yes" | "waiting" | "no";

/** One lost answer is not worth redrawing the page for. */
const SLIP_MS = 3000;
/** Starting looks for the chip first. */
const START_MS = 12_000;

/** `silentMs`: since it last answered, or should have begun to; `null` = it just did. */
export function answerAfter(before: ServiceAnswer, silentMs: number | null): ServiceAnswer {
  if (silentMs === null) return "yes";
  if (silentMs > START_MS) return "no";
  return before === "yes" && silentMs < SLIP_MS ? "yes" : "waiting";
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
