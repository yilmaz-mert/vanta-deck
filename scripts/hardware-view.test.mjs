// Run with `pnpm test`: the hardware page's rules, its curve editor and its words in both languages.
import assert from "node:assert/strict";
import { test } from "node:test";
import {
  addPoint,
  canRepair,
  dutyAt,
  FAN_PROFILES,
  fanName,
  fanRows,
  MAX_POINTS,
  movePoint,
  problems,
  removePoint,
  sameSettings,
  sourceOf,
  sourceTemp,
  strips,
  widestGap,
  withMode,
  withSource,
} from "../src/features/hardware/hardware-view.ts";
import { en } from "../src/i18n/en/index.ts";
import { tr } from "../src/i18n/tr/index.ts";
import { linePieces, outOfStep, remember, sampleOf } from "../src/lib/hardware-telemetry.ts";

const curve = (...points) => points.map(([temp, duty]) => ({ temp, duty }));
const BALANCED = curve([35, 30], [55, 45], [70, 65], [80, 85], [88, 100]);
const settings = (mode = { kind: "curve", points: BALANCED }) => ({
  mode,
  sensors: ["cpu", "gpu"],
  combine: "max",
  hysteresisC: 3,
  smoothingSecs: 3,
  rampUp: 8,
  rampDown: 4,
  minDuty: 20,
  zeroRpm: false,
  kickStart: true,
});
const state = (patch = {}) => ({
  status: { state: "running" },
  activeProfile: "balanced",
  heldProfile: null,
  profiles: [
    { id: "bios", name: "BIOS", fans: {}, others: settings({ kind: "bios" }) },
    { id: "balanced", name: "Dengeli", fans: { "nct6793d/2": settings({ kind: "fixed", duty: 60 }) }, others: settings() },
  ],
  fans: [],
  filesMissing: false,
  updateAvailable: false,
  pawnioVersion: "2.2.0",
  ...patch,
});
const fan = (id, patch = {}) => ({ id: `nct6793d/${id}`, label: `FAN${id}`, rpm: 900, dutyPercent: 40, controllable: true, ...patch });
const engine = (patch = {}) => ({ paused: false, critical: false, boostSecsLeft: 0, calibration: null, fans: {}, warnings: [], ...patch });
const service = (patch = {}) => ({ profile: "balanced", engine: engine(), driver: { connected: true, problems: [] }, calibrations: {}, controlError: null, ...patch });
const telemetry = (patch = {}, readings = {}) => ({
  seq: 1,
  readings: {
    cpu: { name: "CPU", tempC: 48, ccdTempsC: [], loadPercent: 12, clockMhz: 4300, powerW: 35 },
    gpus: [{ name: "GPU", tempC: 52, loadPercent: 30 }],
    memory: { usedBytes: 4, totalBytes: 16 },
    drives: [],
    board: { name: null, chips: [], temps: [] },
    fans: [fan(1), fan(2), fan(3, { controllable: false, rpm: 0 }), fan(4, { rpm: 0 })],
    ...readings,
  },
  volumes: [],
  service: service(),
  ...patch,
});

// ── The last minute ───────────────────────────────────────────────────────

test("the last minute holds one sample a second and no made-up line across a gap", () => {
  const at = (ms) => sampleOf(telemetry(), ms);
  let history = [];
  for (let s = 0; s < 70; s++) history = remember(history, at(s * 1000));
  assert.equal(history.length, 60);
  assert.equal(history.at(0).at, 10_000);
  assert.equal(remember(history, at(69_300)).length, 60);
  assert.equal(remember(history, at(69_300)).at(-1).at, 69_300, "a command's answer replaces its second");
  assert.deepEqual(remember(history, at(90_000)).map((s) => s.at), [90_000], "the page was closed meanwhile");
  assert.deepEqual(
    { ...at(0), at: 0 },
    { at: 0, cpuTemp: 48, cpuLoad: 12, gpuTemp: 52, gpuLoad: 30, memory: 25 },
  );
  assert.equal(sampleOf(telemetry({}, { gpus: [] }), 0).gpuTemp, null);
});

test("an unknown second interrupts the line instead of being zero", () => {
  const pieces = linePieces([20, 60, null, 100], 59, 40, [20, 100]);
  assert.deepEqual(pieces, [[[0, 40], [1, 20]], [[3, 0]]]);
  assert.deepEqual(linePieces([null, null], 59, 40, [0, 100]), []);
  assert.deepEqual(linePieces([140], 59, 40, [0, 100]), [[[0, 0]]], "held inside the box");
});

test("the page asks again only when the service is not what it thinks", () => {
  assert.equal(outOfStep(state(), telemetry()), false);
  assert.equal(outOfStep(state({ heldProfile: "gaming" }), telemetry({ service: service({ profile: "gaming" }) })), false);
  assert.equal(outOfStep(state(), telemetry({ service: service({ profile: "gaming" }) })), true, "a rule switched it");
  assert.equal(outOfStep(state(), telemetry({ service: null })), true, "stopped elsewhere");
  assert.equal(outOfStep(state({ status: { state: "stopped" } }), telemetry()), true, "started elsewhere");
  assert.equal(outOfStep(state({ status: { state: "notInstalled" } }), telemetry({ service: null })), false);
});

// ── Strips ────────────────────────────────────────────────────────────────

test("strips: only what is true, the most pressing first", () => {
  assert.deepEqual(strips(state(), service()), []);
  const all = { heldProfile: "gaming", filesMissing: true, updateAvailable: true };
  assert.deepEqual(strips(state(all), service({ engine: engine({ paused: true }) })), ["repair", "paused", "held"], "a repair updates too");
  assert.deepEqual(strips(state({ updateAvailable: true }), null), ["update"]);
  assert.deepEqual(strips(state({ status: { state: "needsElevation" } }), null), ["repair"]);
  assert.deepEqual(strips(state({ ...all, status: { state: "notInstalled" } }), null), []);
});

test("each problem is said once, and one fan's trouble at that fan", () => {
  const p = (code) => ({ code, message: code });
  const live = service({
    engine: engine({ warnings: [p("hardware.critical"), p("hardware.fanStalled"), p("hardware.sensorLost")] }),
    driver: { connected: true, problems: [p("hardware.moduleRejected"), p("hardware.moduleRejected")] },
    controlError: p("hardware.noController"),
  });
  assert.deepEqual(problems(live).map((x) => x.code), ["hardware.critical", "hardware.moduleRejected", "hardware.noController"]);
  assert.deepEqual(problems(null), []);
  for (const code of ["hardware.denied", "hardware.antivirus", "hardware.moduleMissing"]) assert.ok(canRepair(code), code);
  for (const code of ["hardware.tooHot", "hardware.moduleRejected", undefined]) assert.ok(!canRepair(code), String(code));
});

// ── Fans ──────────────────────────────────────────────────────────────────

test("every socket has its settings in the chosen profile; an empty read-only one hides itself", () => {
  const rows = fanRows(state(), telemetry());
  assert.deepEqual(rows.map((r) => [r.hidden, r.empty, r.custom, r.settings.mode.kind]), [
    [false, false, false, "curve"],
    [false, false, true, "fixed"],
    [true, true, false, "curve"],
    [false, false, false, "curve"],
  ]);
  const calibrated = telemetry({ service: service({ calibrations: { "nct6793d/4": { connected: false, maxRpm: 0, minSpinDuty: 0, startDuty: 0 } } }) });
  assert.equal(fanRows(state(), calibrated)[3].empty, true, "calibration found nothing there");
  const named = state({ fans: [{ fanId: "nct6793d/1", name: "Ön üst", hidden: true }, { fanId: "nct6793d/3", name: null, hidden: false }] });
  const [first, , third] = fanRows(named, telemetry());
  assert.deepEqual([fanName(first), first.hidden, third.hidden, fanName(third)], ["Ön üst", true, false, "FAN3"], "the user's word counts");
});

test("another mode starts where the fan is and brings its own curve back", () => {
  const others = settings();
  const own = curve([40, 25], [80, 100]);
  const fixed = withMode(settings({ kind: "curve", points: own }), "fixed", 43.4, others, null);
  assert.deepEqual(fixed.mode, { kind: "fixed", duty: 43 });
  assert.equal(withMode(settings(), "fixed", 4, others, null).mode.duty, 20, "never below the lowest speed");
  assert.deepEqual(withMode(fixed, "curve", 43, others, own).mode.points, own);
  assert.deepEqual(withMode(fixed, "curve", 43, others, null).mode.points, BALANCED);
  assert.ok(withMode(fixed, "curve", 43, settings({ kind: "fixed", duty: 100 }), null).mode.points.length >= 2, "the Max profile has no curve to lend");
  assert.deepEqual(withMode(fixed, "bios", 43, others, null).mode, { kind: "bios" });
});

test("the sensor a curve follows", () => {
  for (const source of ["cpu", "gpu", "max"]) assert.equal(sourceOf(withSource(settings(), source)), source);
  assert.deepEqual(withSource(settings(), "max").sensors, ["cpu", "gpu"]);
  const { readings } = telemetry();
  assert.deepEqual(["cpu", "gpu", "max"].map((s) => sourceTemp(s, readings)), [48, 52, 52]);
  assert.equal(sourceTemp("cpu", { ...readings, cpu: { ...readings.cpu, tempC: null } }), null);
  assert.equal(sourceTemp("max", { ...readings, gpus: [] }), 48);
  assert.ok(sameSettings(settings(), { ...settings() }) && !sameSettings(settings(), withSource(settings(), "gpu")));
});

// ── The curve ─────────────────────────────────────────────────────────────

/** What `vanta_hw_service::config::validate_curve` accepts. */
function valid(points) {
  const inside = points.every((p) => Number.isInteger(p.temp) && Number.isInteger(p.duty) && p.temp >= 0 && p.temp <= 100 && p.duty >= 0 && p.duty <= 100);
  return inside && points.length >= 2 && points.length <= 12 && points.every((p, i) => i === 0 || (points[i - 1].temp < p.temp && points[i - 1].duty <= p.duty));
}

test("a curve reads like the service reads it", () => {
  assert.deepEqual([0, 35, 45, 55, 90].map((t) => dutyAt(BALANCED, t)), [30, 30, 37.5, 45, 100]);
  assert.equal(dutyAt([], 50), 0);
});

test("wherever a point is dragged, the curve stays one the service takes", () => {
  for (let i = 0; i < BALANCED.length; i++) {
    for (const temp of [-20, 0, 33.3, 55, 79.9, 140]) {
      for (const duty of [-5, 0, 50.5, 100, 130]) {
        const moved = movePoint(BALANCED, i, temp, duty);
        assert.ok(valid(moved), `${i} → ${temp}/${duty}: ${JSON.stringify(moved)}`);
      }
    }
  }
  const up = movePoint(BALANCED, 1, 55, 90);
  assert.deepEqual(up.map((p) => p.duty), [30, 90, 90, 90, 100], "faster neighbours above go along");
  assert.deepEqual(movePoint(BALANCED, 1, 55, 45), BALANCED, "and come back with the drag");
});

test("points are added at the curve's height and removed down to two", () => {
  const { points, index } = addPoint(BALANCED, 45);
  assert.deepEqual([index, points[1]], [1, { temp: 45, duty: 38 }]);
  assert.ok(valid(points) && valid(addPoint(BALANCED, 60, 5).points));
  assert.equal(addPoint(BALANCED, 55), null, "there is one already");
  assert.equal(widestGap(BALANCED), 45);
  let full = BALANCED;
  while (full.length < MAX_POINTS) full = addPoint(full, widestGap(full)).points;
  assert.ok(valid(full));
  assert.equal(addPoint(full, 99), null);
  assert.equal(removePoint(BALANCED, 0).length, 4);
  assert.equal(removePoint(curve([30, 30], [80, 90]), 0).length, 2);
});

// ── Words ─────────────────────────────────────────────────────────────────

test("profiles, controls and the promises of the setup card have a text in both languages", () => {
  const controls = ["bios", "fixed", "curve", "override", "identify", "calibrating", "boost", "critical", "lostSensor"];
  for (const { hardware } of [tr, en]) {
    assert.deepEqual(Object.keys(hardware.profiles), FAN_PROFILES, "also the order of the selector");
    for (const control of controls) assert.ok(hardware.fans.controls[control], control);
    for (const phase of ["spinUp", "slowDown", "startUp"]) assert.ok(hardware.calibration.phases[phase], phase);
    assert.match(hardware.setup.points.join(" "), /vanta-hw-service.*PawnIO.*SHA-256.*%ProgramFiles%\\Vanta Deck\\hardware\\.*0 RAM \/ 0 CPU/);
    assert.ok(hardware.remove.points.join(" ").includes("PawnIO"), "says that the shared driver stays");
  }
  assert.deepEqual(Object.values(tr.hardware.profiles), ["BIOS", "Sessiz", "Dengeli", "Oyun", "Maks"]);
  assert.equal(tr.hardware.boost.on, "60 sn Boost");
});
