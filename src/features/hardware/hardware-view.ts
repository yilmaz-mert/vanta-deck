/**
 * Pure rules of the hardware page: which strips and fans are shown, and how a
 * fan's settings and curve change under the user's hand. No Tauri or React
 * import, so `pnpm test` loads it (`scripts/hardware-view.test.mjs`). The
 * service checks every setting again and is the authority.
 */
import type {
  CurvePoint,
  FanCalibration,
  FanMode,
  FanProfileId,
  FanReading,
  FanSettings,
  FanStatus,
  HardwareReadings,
  HardwareState,
  HardwareTelemetry,
  LiveHardwareService,
} from "@/lib/tauri";

/** In the order they are shown; each a little louder than the one before. */
export const FAN_PROFILES: readonly FanProfileId[] = ["bios", "silent", "balanced", "gaming", "max"];

export const BOOST_SECONDS = 60;
/** The service's default (`Config::critical_temp_c`): from here on every controlled fan is at 100 %. */
export const CRITICAL_TEMP = 90;
/** `vanta_hw_service::config::validate_curve` */
export const MIN_POINTS = 2;
export const MAX_POINTS = 12;

// ── Strips ────────────────────────────────────────────────────────────────

/** A notice above the cards, most pressing first. */
export type HardwareStrip = "repair" | "held" | "paused" | "update";

export function strips(state: HardwareState, live: LiveHardwareService | null): HardwareStrip[] {
  if (state.status.state === "notInstalled") return [];
  const broken = state.filesMissing || state.status.state === "needsElevation";
  const shown: Array<[HardwareStrip, boolean]> = [
    ["repair", broken],
    ["paused", live?.engine.paused === true],
    ["held", state.heldProfile !== null],
    // A repair updates too.
    ["update", state.updateAvailable && !broken],
  ];
  return shown.filter(([, on]) => on).map(([id]) => id);
}

/** Said at the fan itself instead. */
const AT_THE_FAN: ReadonlySet<string> = new Set(["hardware.sensorLost", "hardware.fanStalled"]);

/** What bothers the running service, each thing once. */
export function problems(live: LiveHardwareService | null): Array<{ code: string; message: string }> {
  if (live === null) return [];
  const all = [...live.engine.warnings, ...live.driver.problems, ...(live.controlError ? [live.controlError] : [])];
  return all.filter((p, i) => !AT_THE_FAN.has(p.code) && all.findIndex((other) => other.code === p.code) === i);
}

const REPAIRABLE: ReadonlySet<string> = new Set([
  "hardware.antivirus",
  "hardware.denied",
  "hardware.unreachable",
  "hardware.configNotWritten",
  "hardware.configUnreadable",
  "hardware.fileNotSaved",
  "hardware.badRequest",
  "hardware.driverMissing",
  "hardware.notElevated",
  "hardware.moduleMissing",
  "hardware.moduleHash",
  "hardware.foreignBackup",
  "hardware.serviceFailed",
  "hardware.pipeFailed",
]);

/** Whether installing again can help with this failure. */
export function canRepair(code: string | undefined): boolean {
  return code !== undefined && REPAIRABLE.has(code);
}

// ── Fans ──────────────────────────────────────────────────────────────────

export interface FanRow {
  id: string;
  /** The chip's name for the socket. */
  label: string;
  /** The user's. */
  name: string | null;
  hidden: boolean;
  /** Nothing seems to be plugged in. */
  empty: boolean;
  reading: FanReading;
  status: FanStatus | null;
  calibration: FanCalibration | null;
  /** In the profile the user chose. */
  settings: FanSettings;
  /** It has settings of its own in that profile. */
  custom: boolean;
}

export function profileOf(state: HardwareState): HardwareState["profiles"][number] | null {
  return state.profiles.find((p) => p.id === state.activeProfile) ?? null;
}

/**
 * Every fan the chip has, in its order. A socket that can only be read and
 * stands still is hidden by itself: there is nothing to see and nothing to set.
 */
export function fanRows(state: HardwareState, telemetry: HardwareTelemetry): FanRow[] {
  const profile = profileOf(state);
  if (profile === null) return [];
  return telemetry.readings.fans.map((reading) => {
    const { id } = reading;
    const label = state.fans.find((f) => f.fanId === id);
    const calibration = telemetry.service?.calibrations[id] ?? null;
    const still = (reading.rpm ?? 0) === 0;
    const empty = still && (calibration !== null ? !calibration.connected : !reading.controllable);
    return {
      id,
      label: reading.label,
      name: label?.name ?? null,
      hidden: label?.hidden ?? (!reading.controllable && still),
      empty,
      reading,
      status: telemetry.service?.engine.fans[id] ?? null,
      calibration,
      settings: profile.fans[id] ?? profile.others,
      custom: profile.fans[id] !== undefined,
    };
  });
}

export const fanName = (fan: Pick<FanRow, "name" | "label">): string => fan.name ?? fan.label;

// ── Settings ──────────────────────────────────────────────────────────────

export type FanModeKind = FanMode["kind"];

/** A gentle start for a fan that has no curve to go back to. */
const FALLBACK_CURVE: readonly CurvePoint[] = [
  { temp: 35, duty: 30 },
  { temp: 55, duty: 45 },
  { temp: 70, duty: 65 },
  { temp: 80, duty: 85 },
  { temp: 88, duty: 100 },
];

/**
 * The same fan in another mode: fixed starts at the speed it has now, a curve
 * at the one the fan had before (`kept`), else at the profile's own.
 */
export function withMode(settings: FanSettings, kind: FanModeKind, now: number | null, others: FanSettings, kept: CurvePoint[] | null): FanSettings {
  switch (kind) {
    case "bios":
      return { ...settings, mode: { kind } };
    case "fixed":
      return { ...settings, mode: { kind, duty: clamp(now ?? 50, settings.minDuty, 100) } };
    case "curve":
      return { ...settings, mode: { kind, points: kept ?? (others.mode.kind === "curve" ? others.mode.points : [...FALLBACK_CURVE]) } };
  }
}

export type SensorSource = "cpu" | "gpu" | "max";

/** Board sensors and averages can only come from a hand-written config; they read as "the hotter". */
export function sourceOf({ sensors }: FanSettings): SensorSource {
  if (sensors.length === 1 && sensors[0] === "cpu") return "cpu";
  if (sensors.length === 1 && sensors[0] === "gpu") return "gpu";
  return "max";
}

export function withSource(settings: FanSettings, source: SensorSource): FanSettings {
  return { ...settings, sensors: source === "max" ? ["cpu", "gpu"] : [source], combine: "max" };
}

/** The temperature a fan with this source follows right now, before any smoothing. */
export function sourceTemp(source: SensorSource, { cpu, gpus }: HardwareReadings): number | null {
  const gpu = gpus.map((g) => g.tempC).filter((t) => t !== null);
  const temps = [...(source === "gpu" || cpu.tempC === null ? [] : [cpu.tempC]), ...(source === "cpu" ? [] : gpu)];
  return temps.length === 0 ? null : Math.max(...temps);
}

/** Both sides come from the same object, so their keys have the same order. */
export const sameSettings = (a: FanSettings, b: FanSettings): boolean => JSON.stringify(a) === JSON.stringify(b);

// ── The curve ─────────────────────────────────────────────────────────────

const clamp = (n: number, min: number, max: number) => Math.min(max, Math.max(min, Math.round(n)));

/** The duty at a temperature (`engine::curve::interpolate`): flat before the first and after the last point. */
export function dutyAt(points: readonly CurvePoint[], temp: number): number {
  const [first] = points;
  const last = points[points.length - 1];
  if (first === undefined || last === undefined) return 0;
  if (temp <= first.temp) return first.duty;
  for (let i = 1; i < points.length; i++) {
    const a = points[i - 1] as CurvePoint;
    const b = points[i] as CurvePoint;
    if (temp <= b.temp) return a.duty + ((b.duty - a.duty) * (temp - a.temp)) / (b.temp - a.temp);
  }
  return last.duty;
}

/**
 * Moves one point. It stays between its neighbours' temperatures; neighbours
 * it would overtake in speed go along, so the curve never falls. A drag passes
 * the points as they were when it began: what was pushed comes back.
 */
export function movePoint(points: readonly CurvePoint[], index: number, temp: number, duty: number): CurvePoint[] {
  const before = points[index - 1];
  const after = points[index + 1];
  const t = clamp(temp, before ? before.temp + 1 : 0, after ? after.temp - 1 : 100);
  const d = clamp(duty, 0, 100);
  return points.map((p, i) => {
    if (i === index) return { temp: t, duty: d };
    return { temp: p.temp, duty: i < index ? Math.min(p.duty, d) : Math.max(p.duty, d) };
  });
}

/** Adds a point, at the curve's own height unless `duty` says otherwise. `null`: it has no place there. */
export function addPoint(points: readonly CurvePoint[], temp: number, duty?: number): { points: CurvePoint[]; index: number } | null {
  const t = clamp(temp, 0, 100);
  if (points.length >= MAX_POINTS || points.some((p) => p.temp === t)) return null;
  const index = points.filter((p) => p.temp < t).length;
  const grown = [...points.slice(0, index), { temp: t, duty: 0 }, ...points.slice(index)];
  return { points: movePoint(grown.map((p, i) => (i === index ? { ...p, duty: Math.round(dutyAt(points, t)) } : p)), index, t, duty ?? dutyAt(points, t)), index };
}

/** Where a new point helps most: the middle of the widest stretch without one. */
export function widestGap(points: readonly CurvePoint[]): number {
  let [from, to] = [0, 0];
  for (let i = 1; i < points.length; i++) {
    const a = (points[i - 1] as CurvePoint).temp;
    const b = (points[i] as CurvePoint).temp;
    if (b - a > to - from) [from, to] = [a, b];
  }
  return Math.round((from + to) / 2);
}

export function removePoint(points: readonly CurvePoint[], index: number): CurvePoint[] {
  return points.length > MIN_POINTS ? points.filter((_, i) => i !== index) : [...points];
}
