/**
 * Pure rules of the hardware page: what it is about right now, what each fan's
 * line says, and how a fan's settings and curve change under the user's hand.
 * No Tauri or React import, so `pnpm test` loads it
 * (`scripts/hardware-view.test.mjs`). The service checks every setting again
 * and is the authority.
 */
import type { FanSocket, ServiceAnswer } from "@/lib/hardware-telemetry";
import type {
  CurvePoint,
  FanMode,
  FanProfile,
  FanProfileId,
  FanSettings,
  FanStatus,
  HardwareReadings,
  HardwareState,
  HardwareTelemetry,
  LiveHardwareService,
} from "@/lib/tauri";

/** In the order they are shown; each a little louder than the one before. */
export const FAN_PROFILES: readonly FanProfileId[] = ["bios", "silent", "balanced", "gaming", "max"];
/** The profile in which the motherboard runs every fan. */
export const BOARD: FanProfileId = "bios";

export const BOOST_SECONDS = 60;
/** The service's default (`Config::critical_temp_c`): from here on every controlled fan is at 100 %. */
export const CRITICAL_TEMP = 90;
/** `vanta_hw_service::config::validate_curve` */
export const MIN_POINTS = 2;
export const MAX_POINTS = 12;

// ── What the page is about ────────────────────────────────────────────────

/** The big picture: everything below the cards depends on it. */
export type Scene = "setup" | "stopped" | "starting" | "silent" | "fans";

export function sceneOf(state: HardwareState, answer: ServiceAnswer): Scene {
  if (state.status.state === "notInstalled") return "setup";
  if (state.status.state !== "running") return "stopped";
  return answer === "yes" ? "fans" : answer === "no" ? "silent" : "starting";
}

/** Who runs the fans right now, most pressing first: the one sentence at the top. */
export type Situation = Exclude<Scene, "setup" | "fans"> | "critical" | "boost" | "calibrating" | "paused" | "held" | "board" | "profile";

export function situationOf(state: HardwareState, live: LiveHardwareService | null, answer: ServiceAnswer): Situation {
  const scene = sceneOf(state, answer);
  if (scene === "setup") return "stopped";
  if (scene !== "fans") return scene;
  const engine = live?.engine;
  if (engine?.critical === true) return "critical";
  if ((engine?.boostSecsLeft ?? 0) > 0) return "boost";
  if (engine != null && engine.calibration !== null) return "calibrating";
  if (engine?.paused === true) return "paused";
  if (state.heldProfile !== null) return "held";
  return state.activeProfile === BOARD ? "board" : "profile";
}

/** A notice above the cards with something to press, most pressing first. */
export type HardwareStrip = "repair" | "update";

export function strips(state: HardwareState): HardwareStrip[] {
  if (state.status.state === "notInstalled") return [];
  if (state.filesMissing || state.status.state === "needsElevation") return ["repair"];
  // A repair updates too.
  return state.updateAvailable ? ["update"] : [];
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

// ── Profiles ──────────────────────────────────────────────────────────────

/** Whether picking the profile that already shows as picked does something: a rule holds another one, or an older version paused the service. */
export const canPickAgain = (state: Pick<HardwareState, "activeProfile" | "heldProfile">, shown: string): boolean => state.heldProfile !== null || shown !== state.activeProfile;

/** The profiles the command palette offers. */
export const pickable = (state: HardwareState): FanProfile[] => state.profiles.filter((p) => p.id !== state.activeProfile || canPickAgain(state, p.id));

// ── Fans ──────────────────────────────────────────────────────────────────

/** Everything about a fan but what it does this second ({@link fanLine}). */
export interface FanRow extends FanSocket {
  /** The user's. */
  name: string | null;
  hidden: boolean;
  /** Hidden by itself: nobody said so. */
  auto: boolean;
  /** The user said it must never stand still. */
  protected: boolean;
  /** In the profile the user chose. */
  settings: FanSettings;
  /** It has settings of its own in that profile. */
  custom: boolean;
  /** What the profile gives every fan without. */
  shared: FanSettings;
  /** Its last curve in that profile, while it is not on one. */
  kept: CurvePoint[] | null;
  /** In the profile that is used right now: a rule's may be another. */
  following: FanSettings;
}

export const profileOf = (state: HardwareState, id: string): FanProfile | null => state.profiles.find((p) => p.id === id) ?? null;

/**
 * Every fan the chip has: the ones the user placed, then the others in the
 * chip's order. A socket that can only be read and stands still is hidden by
 * itself: there is nothing to see and nothing to set.
 */
export function fanRows(state: HardwareState, sockets: readonly FanSocket[]): FanRow[] {
  const profile = profileOf(state, state.activeProfile);
  if (profile === null) return [];
  const used = profileOf(state, state.heldProfile ?? state.activeProfile) ?? profile;
  const labels = new Map(state.fans.map((label) => [label.fanId, label]));
  const place = ({ id }: FanSocket) => labels.get(id)?.position ?? Number.MAX_SAFE_INTEGER;
  return [...sockets].sort((a, b) => place(a) - place(b)).map((socket) => {
    const { id, controllable, empty } = socket;
    const label = labels.get(id);
    const auto = label === undefined && !controllable && empty;
    return {
      ...socket,
      name: label?.name ?? null,
      hidden: label?.hidden ?? auto,
      auto,
      protected: label?.protected ?? false,
      settings: profile.fans[id] ?? profile.others,
      custom: profile.fans[id] !== undefined,
      shared: profile.others,
      kept: profile.curves[id] ?? null,
      following: used.fans[id] ?? used.others,
    };
  });
}

export const fanName = (fan: Pick<FanRow, "name" | "label">): string => fan.name ?? fan.label;

/** The fan to show while the user has picked none. */
export function firstFan(rows: readonly FanRow[]): FanRow | undefined {
  const seen = rows.filter((fan) => !fan.hidden);
  return seen.find((fan) => fan.controllable && !fan.empty) ?? seen[0];
}

/** It must not stand still: it cools the processor, or the user said so. */
export const mustTurn = (fan: Pick<FanRow, "cpu" | "protected">): boolean => fan.cpu || fan.protected;

// ── Their order ───────────────────────────────────────────────────────────

/** The rows as they lie under the user's hand; `null` = nothing is moved right now. */
export function inOrder(rows: readonly FanRow[], order: readonly string[] | null): readonly FanRow[] {
  if (order === null) return rows;
  const place = (fan: FanRow) => (order.includes(fan.id) ? order.indexOf(fan.id) : order.length);
  return [...rows].sort((a, b) => place(a) - place(b));
}

/**
 * The order after one fan changed places with its neighbour on the screen.
 * Hidden ones between the two stay where they are. `null` = it is at the end.
 */
export function moveFan(rows: readonly FanRow[], fan: string, by: -1 | 1, showHidden: boolean): string[] | null {
  const seen = rows.filter((row) => showHidden || !row.hidden).map((row) => row.id);
  const at = seen.indexOf(fan);
  const other = at < 0 ? undefined : seen[at + by];
  if (other === undefined) return null;
  return rows.map(({ id }) => (id === fan ? other : id === other ? fan : id));
}

/** What is saved: a socket that hid itself has no place, or it would be shown from then on. */
export const orderToSave = (rows: readonly FanRow[]): string[] => rows.filter((fan) => !fan.auto).map((fan) => fan.id);

/** Why a fan turns as it does, for one line of text. */
export interface FanLine {
  kind: "curve" | "fixed" | "stopped" | "board" | "hand" | "identify" | "calibrating" | "queued" | "boost" | "critical" | "lostSensor" | "stalled" | "readOnly" | "empty" | "unknown";
  /** The sensor the curve follows right now, and what it says. */
  source: "cpu" | "gpu" | null;
  temp: number | null;
  /** Where the speed is going. */
  duty: number | null;
  phase: "spinUp" | "slowDown" | "startUp" | null;
}

const whole = (n: number | null | undefined): number | null => (n == null ? null : Math.round(n));

/** Whole numbers only: the line is drawn again only when it says something else. */
export function fanLine(fan: FanRow, telemetry: HardwareTelemetry | null): FanLine {
  const reading = telemetry?.readings.fans.find((f) => f.id === fan.id);
  const engine = telemetry?.service?.engine;
  const line = (kind: FanLine["kind"], more: Partial<FanLine> = {}): FanLine => ({ kind, source: null, temp: null, duty: null, phase: null, ...more });
  if (telemetry === null || engine === undefined || reading === undefined) return line("unknown");
  const run = engine.calibration;
  if (run?.fan === fan.id) return line("calibrating", { phase: run.phase });
  if (run?.waiting?.includes(fan.id)) return line("queued");
  const status = engine.fans[fan.id];
  if (status?.stalled) return line("stalled");
  if (fan.empty) return line("empty");
  if (!fan.controllable) return line("readOnly");
  const duty = whole(status?.goalDuty ?? status?.targetDuty ?? reading.dutyPercent);
  switch (status?.control) {
    case "critical":
    case "boost":
    case "identify":
    case "lostSensor":
    case "calibrating":
      return line(status.control, { duty });
    case "override":
      return line("hand", { duty });
    case "fixed":
      return duty === 0 ? line("stopped") : line("fixed", { duty });
    case "curve": {
      const { source, temp } = hotter(fan.following, telemetry.readings);
      return line("curve", { source, temp: whole(temp ?? status.tempC), duty });
    }
    case "bios":
    case undefined:
      return line("board");
  }
}

/** The sensor a curve with these settings follows, and its temperature before any smoothing. */
function hotter(settings: FanSettings, readings: HardwareReadings): { source: "cpu" | "gpu" | null; temp: number | null } {
  const source = sourceOf(settings);
  const [cpu, gpu] = [sourceTemp("cpu", readings), sourceTemp("gpu", readings)];
  if (source !== "max") return { source, temp: source === "cpu" ? cpu : gpu };
  if (cpu === null && gpu === null) return { source: null, temp: null };
  return gpu === null || (cpu !== null && cpu >= gpu) ? { source: "cpu", temp: cpu } : { source: "gpu", temp: gpu };
}

/** Where a fan's curve can go: fans that must not stop keep theirs. */
export function copyTargets(rows: readonly FanRow[], from: string): Array<{ fan: FanRow; locked: boolean }> {
  return rows.filter((fan) => fan.id !== from && fan.controllable && !fan.empty && !fan.hidden).map((fan) => ({ fan, locked: mustTurn(fan) }));
}

/** "Calibrate all": calibration stops a fan, so those that must turn are left out. */
export const calibratable = (rows: readonly FanRow[]): string[] => rows.filter((fan) => fan.controllable && !fan.empty && !fan.hidden && !mustTurn(fan)).map((fan) => fan.id);

/** The top of a fan's own graph: a round number above everything in it. */
export const rpmScale = (top: number): number => Math.max(1000, Math.ceil(top / 500) * 500);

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
 * at the one the fan had before, else at the profile's own.
 */
export function withMode({ settings, shared, kept }: Pick<FanRow, "settings" | "shared" | "kept">, kind: FanModeKind, now: number | null, floor: number): FanSettings {
  switch (kind) {
    case "bios":
      return { ...settings, mode: { kind } };
    case "fixed":
      return { ...settings, mode: { kind, duty: clamp(now ?? 50, floor, 100) } };
    case "curve":
      return { ...settings, mode: { kind, points: kept ?? (shared.mode.kind === "curve" ? shared.mode.points : [...FALLBACK_CURVE]) } };
  }
}

/** `vanta_hw_service::engine::CPU_FLOOR`; also of fans the user protects (`hardware::repo`). */
export const CPU_FLOOR = 20;

/**
 * The slowest the fan turns with these settings: the setting itself, what
 * calibration found, what must not stop, or what the service learned
 * from a fan that kept stopping (only the service knows that one).
 */
export function floorOf(fan: FanRow, settings: FanSettings, service: LiveHardwareService | null): number {
  const calibration = service?.calibrations[fan.id];
  const own = Math.max(calibration?.connected ? calibration.minSpinDuty : 0, mustTurn(fan) ? CPU_FLOOR : 0);
  const told = service?.engine.fans[fan.id]?.floorDuty ?? 0;
  const learned = told > Math.max(own, fan.following.minDuty) ? told : 0;
  return Math.max(settings.minDuty, own, learned);
}

/** A fixed speed the fan can have: between standstill and its slowest there is none. */
export function snapDuty(duty: number, floor: number, mayStop: boolean): number {
  if (duty >= floor) return duty;
  return mayStop && duty < floor / 2 ? 0 : floor;
}

/** Another fan's curve and everything about following it; how slow this one may turn stays its own. */
export function copyCurve({ mode, sensors, combine, hysteresisC, smoothingSecs, rampUp, rampDown }: FanSettings, to: FanSettings): FanSettings {
  return { ...to, mode, sensors, combine, hysteresisC, smoothingSecs, rampUp, rampDown };
}

/** Below this temperature a fan on its curve slows down; `null` = it stands at its slowest, or is not on its curve. */
export function slowsBelow(settings: FanSettings, status: FanStatus | undefined, floor: number): number | null {
  if (settings.mode.kind !== "curve" || status?.control !== "curve" || status.tempC === null) return null;
  const [first] = settings.mode.points;
  if (first === undefined || status.tempC <= first.temp || dutyAt(settings.mode.points, status.tempC) <= floor) return null;
  return Math.round(status.tempC - settings.hysteresisC);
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

/** The fan cards' narrowest width and the gap between them (`FanList`). */
export const FAN_CARD_MIN = 212;
export const FAN_CARD_GAP = 12;

/**
 * How many columns the fan cards take in `width` px: as many as fit, but
 * spread so that no row is much shorter than the others. Four fans in room
 * for three stand two and two, not three and one alone.
 */
export function fanColumns(count: number, width: number): number {
  const fit = Math.max(1, Math.floor((width + FAN_CARD_GAP) / (FAN_CARD_MIN + FAN_CARD_GAP)));
  if (count <= 0) return fit;
  const rows = Math.ceil(count / fit);
  return Math.ceil(count / rows);
}
