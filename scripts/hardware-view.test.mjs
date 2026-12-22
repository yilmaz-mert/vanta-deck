// Run with `pnpm test`: the hardware page's rules, its curve editor and its words in both languages.
import assert from "node:assert/strict";
import { test } from "node:test";
import { hardwareDiagnosis } from "../src/features/hardware/diagnosis.ts";
import {
  addPoint,
  calibratable,
  canPickAgain,
  canRepair,
  copyCurve,
  copyTargets,
  dutyAt,
  FAN_PROFILES,
  fanColumns,
  fanLine,
  fanName,
  fanRows,
  firstFan,
  floorOf,
  inOrder,
  MAX_POINTS,
  moveFan,
  movePoint,
  mustTurn,
  orderToSave,
  pickable,
  problems,
  removePoint,
  sceneOf,
  situationOf,
  slowsBelow,
  rpmScale,
  snapDuty,
  sourceOf,
  sourceTemp,
  strips,
  widestGap,
  withMode,
  withSource,
} from "../src/features/hardware/hardware-view.ts";
import { en } from "../src/i18n/en/index.ts";
import { tr } from "../src/i18n/tr/index.ts";
import { answerAfter, keepSockets, linePieces, nextSockets, outOfStep, remember, sampleOf, socketsOf } from "../src/lib/hardware-telemetry.ts";

const curve = (...points) => points.map(([temp, duty]) => ({ temp, duty }));
const BALANCED = curve([35, 30], [55, 45], [70, 65], [80, 85], [88, 100]);
const KEPT = curve([40, 25], [80, 100]);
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
    { id: "bios", name: "BIOS", fans: {}, others: settings({ kind: "bios" }), curves: {} },
    { id: "balanced", name: "Dengeli", fans: { "nct6793d/2": settings({ kind: "fixed", duty: 60 }) }, others: settings(), curves: { "nct6793d/2": KEPT } },
    { id: "gaming", name: "Oyun", fans: {}, others: { ...settings(), sensors: ["gpu"] }, curves: {} },
  ],
  fans: [],
  filesMissing: false,
  serviceVersion: "0.1.0",
  updateAvailable: false,
  pawnioVersion: "2.2.0",
  startOnBoot: false,
  ...patch,
});
/** What the user said about a socket. */
const label = (id, patch = {}) => ({ fanId: `nct6793d/${id}`, name: null, hidden: false, position: null, protected: false, ...patch });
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
    { at: 0, cpuTemp: 48, cpuLoad: 12, gpuTemp: 52, gpuLoad: 30, memory: 25, fans: { "nct6793d/1": 900, "nct6793d/2": 900, "nct6793d/3": 0, "nct6793d/4": 0 } },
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

test("the sockets stay the same array while only the numbers move", () => {
  const before = socketsOf(telemetry());
  assert.equal(keepSockets(before, socketsOf(telemetry({}, { fans: [fan(1, { rpm: 1200, dutyPercent: 70 }), fan(2), fan(3, { controllable: false, rpm: 0 }), fan(4, { rpm: 0 })] }))), before);
  assert.notEqual(keepSockets(before, socketsOf(telemetry({}, { fans: [fan(1)] }))), before);
  assert.deepEqual(before.map((s) => s.empty), [false, false, true, false], "one that can be set may only be standing still");
  const calibrated = service({ calibrations: { "nct6793d/4": { connected: false, maxRpm: 0, minSpinDuty: 0, startDuty: 0 } } });
  assert.equal(socketsOf(telemetry({ service: calibrated }))[3].empty, true, "calibration found nothing there");
  assert.deepEqual(socketsOf(telemetry({}, { fans: [fan(1, { cpu: true }), fan(2)] })).map((s) => s.cpu), [true, false]);
});

test("a second in which the chip could not be read keeps the sockets", () => {
  const before = socketsOf(telemetry());
  const busy = service({ driver: { connected: true, problems: [{ code: "hardware.busBusy", message: "" }] } });
  assert.equal(nextSockets(before, telemetry({ service: busy }, { fans: [] }), "yes"), before);
  assert.equal(nextSockets(before, telemetry({ service: null }, { fans: [] }), "yes"), before, "one lost answer");
  assert.deepEqual(nextSockets(before, telemetry({}, { fans: [] }), "yes"), [], "a board without fans says so");
  assert.deepEqual(nextSockets(before, telemetry({ service: null }, { fans: [] }), "waiting"), [], "stopped");
  assert.equal(nextSockets(before, telemetry({ service: busy }, { fans: [fan(1)] }), "yes").length, 1, "what was read counts");
});

test("one lost answer changes nothing, a long silence is said", () => {
  assert.equal(answerAfter("no", null), "yes");
  assert.deepEqual([0, 2000, 4000, 13_000].map((ms) => answerAfter("yes", ms)), ["yes", "yes", "waiting", "no"]);
  assert.deepEqual([0, 4000, 13_000].map((ms) => answerAfter("waiting", ms)), ["waiting", "waiting", "no"], "just started");
});

// ── What the page is about ────────────────────────────────────────────────

test("strips: only what can be pressed, a repair before an update", () => {
  assert.deepEqual(strips(state()), []);
  assert.deepEqual(strips(state({ filesMissing: true, updateAvailable: true })), ["repair"], "a repair updates too");
  assert.deepEqual(strips(state({ updateAvailable: true })), ["update"]);
  assert.deepEqual(strips(state({ status: { state: "needsElevation" } })), ["repair"]);
  assert.deepEqual(strips(state({ filesMissing: true, status: { state: "notInstalled" } })), []);
});

test("the big picture and the one sentence about it", () => {
  const scenes = ["notInstalled", "stopped", "error", "needsElevation", "running"].map((s) => sceneOf(state({ status: { state: s } }), "waiting"));
  assert.deepEqual(scenes, ["setup", "stopped", "stopped", "stopped", "starting"]);
  assert.deepEqual(["yes", "no"].map((answer) => sceneOf(state(), answer)), ["fans", "silent"]);
  const says = (patch, live, answer = "yes") => situationOf(state(patch), live === null ? null : service({ engine: engine(live) }), answer);
  const run = { fan: "nct6793d/1", number: 1, total: 1, phase: "spinUp", fraction: 0 };
  assert.equal(says({}, {}), "profile");
  assert.equal(says({ activeProfile: "bios" }, {}), "board");
  assert.equal(says({ heldProfile: "gaming" }, {}), "held");
  assert.equal(says({ heldProfile: "gaming" }, { paused: true }), "paused");
  assert.equal(says({}, { calibration: run, paused: true }), "calibrating");
  assert.equal(says({}, { boostSecsLeft: 5 }), "boost");
  assert.equal(says({}, { boostSecsLeft: 5, critical: true }), "critical", "safety comes first");
  assert.deepEqual([says({}, null, "no"), says({ status: { state: "stopped" } }, null)], ["silent", "stopped"]);
});

test("while a rule holds the fans, the user's own profile can be picked again", () => {
  const held = state({ heldProfile: "gaming" });
  assert.deepEqual([state(), held].map((s) => canPickAgain(s, "balanced")), [false, true]);
  assert.equal(canPickAgain(state(), "bios"), true, "a paused service shows the motherboard");
  assert.deepEqual(pickable(state()).map((p) => p.id), ["bios", "gaming"]);
  assert.deepEqual(pickable(held).map((p) => p.id), ["bios", "balanced", "gaming"]);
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
  const sockets = socketsOf(telemetry());
  const rows = fanRows(state(), sockets);
  assert.deepEqual(rows.map((r) => [r.hidden, r.custom, r.settings.mode.kind, r.kept]), [
    [false, false, "curve", null],
    [false, true, "fixed", KEPT],
    [true, false, "curve", null],
    [false, false, "curve", null],
  ]);
  const ruled = fanRows(state({ heldProfile: "gaming" }), sockets);
  assert.deepEqual([ruled[0].settings.sensors, ruled[0].following.sensors], [["cpu", "gpu"], ["gpu"]], "a rule's profile is used, the user's own is edited");
  const named = state({ fans: [label(1, { name: "Ön üst", hidden: true }), label(3)] });
  const [first, , third] = fanRows(named, sockets);
  assert.deepEqual([fanName(first), first.hidden, third.hidden, fanName(third)], ["Ön üst", true, false, "FAN3"], "the user's word counts");
});

const ids = (rows) => rows.map((row) => Number((row.id ?? row).split("/")[1]));

test("the fans stand where the user put them; a new socket comes last", () => {
  const sockets = socketsOf(telemetry());
  const placed = fanRows(state({ fans: [label(2, { position: 0 }), label(1, { position: 1, name: "Arka" })] }), sockets);
  assert.deepEqual(ids(placed), [2, 1, 3, 4]);
  assert.deepEqual([placed[2].auto, placed[0].auto], [true, false], "nobody said anything about the empty one");
  assert.deepEqual(ids(orderToSave(placed)), [2, 1, 4], "or it would be shown from then on");
  assert.deepEqual(ids(inOrder(placed, ["nct6793d/4", "nct6793d/2", "nct6793d/1"])), [4, 2, 1, 3], "one that came while another was dragged");
  assert.equal(inOrder(placed, null), placed);
  assert.equal(firstFan(placed)?.id, "nct6793d/2");
  assert.equal(firstFan([]), undefined);
});

test("one press moves a fan one place on the screen, past the hidden ones", () => {
  const rows = fanRows(state({ fans: [label(2, { hidden: true })] }), socketsOf(telemetry()));
  assert.deepEqual(ids(rows), [1, 2, 3, 4], "2 is hidden, 3 hid itself");
  assert.deepEqual(ids(moveFan(rows, "nct6793d/1", 1, false)), [4, 2, 3, 1], "the hidden ones keep their places");
  assert.deepEqual(ids(moveFan(rows, "nct6793d/1", 1, true)), [2, 1, 3, 4]);
  assert.deepEqual([moveFan(rows, "nct6793d/1", -1, true), moveFan(rows, "nct6793d/4", 1, false), moveFan(rows, "nct6793d/2", 1, false)], [null, null, null], "at the end, or not on the screen");
});

test("a fan the user protects is treated like the processor's", () => {
  const t = telemetry({}, { fans: [fan(1), fan(2), fan(3, { cpu: true }), fan(4)] });
  const rows = fanRows(state({ fans: [label(2, { protected: true }), label(4, { hidden: true })] }), socketsOf(t));
  assert.deepEqual(rows.map(mustTurn), [false, true, true, false]);
  assert.deepEqual(ids(calibratable(rows)), [1], "calibration stops a fan");
  assert.deepEqual(copyTargets(rows, "nct6793d/1").map((target) => target.locked), [true, true]);
  assert.equal(floorOf(rows[1], { ...rows[1].settings, minDuty: 0 }, null), 20);
});

/** What each fan's line says: a status, and what is running besides. */
const says = (status, { run = null, patch = {}, readings = {}, held = null } = {}) => {
  const t = telemetry({ service: service({ engine: engine({ calibration: run, fans: { "nct6793d/1": { control: "curve", targetDuty: 40, goalDuty: 45, tempC: 51.4, stalled: false, ...status } } }) }) }, readings);
  return fanLine({ ...fanRows(state({ heldProfile: held }), socketsOf(t))[0], ...patch }, t);
};
const line = (kind, more = {}) => ({ kind, source: null, temp: null, duty: null, phase: null, ...more });

test("a fan's line says why it turns as it does", () => {
  assert.deepEqual(says({}), line("curve", { source: "gpu", temp: 52, duty: 45 }), "the hotter one, as the card shows it");
  const hotCpu = { cpu: { ...telemetry().readings.cpu, tempC: 66.6 } };
  assert.deepEqual(says({}, { readings: hotCpu }), line("curve", { source: "cpu", temp: 67, duty: 45 }));
  assert.deepEqual(says({}, { readings: hotCpu, held: "gaming" }), line("curve", { source: "gpu", temp: 52, duty: 45 }), "what the rule's profile follows");
  assert.deepEqual(says({ goalDuty: undefined }), line("curve", { source: "gpu", temp: 52, duty: 40 }), "an older service has no goal");
  assert.deepEqual([says({ control: "fixed", goalDuty: 60 }), says({ control: "fixed", goalDuty: 0 })], [line("fixed", { duty: 60 }), line("stopped")]);
  for (const control of ["critical", "boost", "identify", "lostSensor"]) assert.equal(says({ control }).kind, control);
  assert.deepEqual([says({ control: "bios" }).kind, says({ control: "override" }).kind], ["board", "hand"]);
  assert.equal(says({ stalled: true, control: "boost" }).kind, "stalled", "what is wrong comes first");
  assert.deepEqual([says({ control: "bios" }, { patch: { controllable: false } }).kind, says({}, { patch: { empty: true } }).kind], ["readOnly", "empty"]);
  assert.deepEqual([fanLine(fanRows(state(), socketsOf(telemetry()))[0], telemetry({ service: null })).kind], ["unknown"]);
});

test("while fans are calibrated, the others say that their turn comes", () => {
  const run = (fan, waiting) => ({ fan, number: 1, total: 2, phase: "slowDown", fraction: 0.3, waiting });
  assert.deepEqual(says({ control: "calibrating", stalled: true }, { run: run("nct6793d/1", []) }), line("calibrating", { phase: "slowDown" }));
  assert.equal(says({}, { run: run("nct6793d/2", ["nct6793d/1"]) }).kind, "queued");
  assert.equal(says({}, { run: run("nct6793d/2", undefined) }).kind, "curve", "an older service does not name them");
});

test("another mode starts where the fan is and brings its own curve back", () => {
  const [free, own] = fanRows(state(), socketsOf(telemetry()));
  assert.deepEqual(withMode(free, "fixed", 43.4, 20).mode, { kind: "fixed", duty: 43 });
  assert.equal(withMode(free, "fixed", 4, 25).mode.duty, 25, "never below the slowest it turns");
  assert.deepEqual([withMode(own, "curve", 43, 20).mode.points, withMode({ ...own, kept: null }, "curve", 43, 20).mode.points], [KEPT, BALANCED]);
  assert.ok(withMode({ ...free, shared: settings({ kind: "fixed", duty: 100 }) }, "curve", 43, 20).mode.points.length >= 2, "the Max profile has no curve to lend");
  assert.deepEqual(withMode(own, "bios", 43, 20).mode, { kind: "bios" });
});

test("how slow a fan turns: the setting, calibration, the processor's fan, or what the service learned", () => {
  const [row] = fanRows(state(), socketsOf(telemetry()));
  const live = (floorDuty, minSpinDuty) =>
    service({ engine: engine({ fans: { [row.id]: { control: "curve", floorDuty } } }), calibrations: minSpinDuty === undefined ? {} : { [row.id]: { connected: true, minSpinDuty, maxRpm: 1500, startDuty: 30 } } });
  const low = { ...row.settings, minDuty: 10 };
  assert.deepEqual([floorOf(row, low, null), floorOf({ ...row, cpu: true }, low, null), floorOf(row, low, live(25, 25))], [10, 20, 25]);
  assert.equal(floorOf(row, low, live(20)), 10, "20 is the setting that is used now, not something learned");
  assert.equal(floorOf(row, low, live(35)), 35, "learned");
  assert.deepEqual([0, 9, 12, 25, 60].map((d) => snapDuty(d, 25, true)), [0, 0, 0, 25, 60]);
  assert.deepEqual([0, 13, 24].map((d) => snapDuty(d, 25, false)), [25, 25, 25], "one that must not stop");
  assert.deepEqual([0, 900, 1000, 1001, 1250, 2100].map(rpmScale), [1000, 1000, 1000, 1500, 1500, 2500]);
});

test("a copied curve leaves the other fan its own slowest speed", () => {
  const from = { ...settings({ kind: "curve", points: KEPT }), sensors: ["gpu"], hysteresisC: 6, minDuty: 10, zeroRpm: true };
  const to = { ...settings({ kind: "fixed", duty: 60 }), minDuty: 35 };
  assert.deepEqual(copyCurve(from, to), { ...to, mode: from.mode, sensors: ["gpu"], hysteresisC: 6 });
  assert.deepEqual(Object.keys(copyCurve(from, to)), Object.keys(to), "compared as text elsewhere");
  const rows = fanRows(state(), socketsOf(telemetry({}, { fans: [fan(1), fan(2), fan(3, { controllable: false }), fan(4, { cpu: true })] })));
  assert.deepEqual(copyTargets(rows, "nct6793d/1").map((t) => [t.fan.id, t.locked]), [["nct6793d/2", false], ["nct6793d/4", true]]);
});

test("the temperature below which a fan slows down, when it can", () => {
  const on = (tempC) => ({ control: "curve", tempC });
  assert.equal(slowsBelow(settings(), on(52.3), 20), 49);
  assert.equal(slowsBelow(settings(), on(52.3), 50), null, "it is at its slowest");
  assert.equal(slowsBelow(settings(), on(30), 20), null, "the curve is flat there");
  assert.equal(slowsBelow(settings(), { control: "boost", tempC: null }, 20), null);
  assert.equal(slowsBelow(settings({ kind: "fixed", duty: 60 }), on(52), 20), null);
});

test("the sensor a curve follows", () => {
  for (const source of ["cpu", "gpu", "max"]) assert.equal(sourceOf(withSource(settings(), source)), source);
  assert.deepEqual(withSource(settings(), "max").sensors, ["cpu", "gpu"]);
  const { readings } = telemetry();
  assert.deepEqual(["cpu", "gpu", "max"].map((s) => sourceTemp(s, readings)), [48, 52, 52]);
  assert.equal(sourceTemp("cpu", { ...readings, cpu: { ...readings.cpu, tempC: null } }), null);
  assert.equal(sourceTemp("max", { ...readings, gpus: [] }), 48);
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

// ── To send along ─────────────────────────────────────────────────────────

test("the copied diagnosis has the versions and the sockets, and nothing the user wrote", () => {
  const boardFans = [fan(1, { cpu: true }), fan(2, { rpm: null })];
  const chips = [{ name: "NCT6793D", id: 0xd121, revision: 1, baseAddress: 0x290, readOnly: false }];
  const live = service({
    engine: engine({ critical: true, fans: { "nct6793d/1": { control: "curve", targetDuty: 40, goalDuty: 45, floorDuty: 20, tempC: 50, stalled: true } }, warnings: [{ code: "hardware.fanStalled", message: "Ahmet'in fanı" }] }),
    calibrations: { "nct6793d/1": { connected: true, maxRpm: 1500, minSpinDuty: 22, startDuty: 30 } },
  });
  const named = state({ fans: [label(1, { name: "Ahmet'in fanı", protected: true })], status: { state: "running" } });
  const text = hardwareDiagnosis("0.1.0", named, telemetry({ service: live }, { fans: boardFans, board: { name: "ROG STRIX", chips, temps: [] } }));
  for (const part of ["Vanta Deck 0.1.0", "VantaDeckHw: running", "PawnIO: 2.2.0", "profile: balanced", "critical", "hardware.fanStalled", "NCT6793D, id 0xd121, revision 0x1, at 0x290", "nct6793d/1 FAN1: 900 RPM, 40%, curve -> 45%, floor 20%, calibrated 22-100% up to 1500 RPM [CPU, protected, stalled]", "nct6793d/2 FAN2: ?, 40%"]) {
    assert.ok(text.includes(part), `${part}\n${text}`);
  }
  for (const own of ["Ahmet", "ROG", "\\", "undefined", "null"]) assert.ok(!text.includes(own), own);
  const stopped = hardwareDiagnosis("0.1.0", state({ status: { state: "error", code: "hardware.serviceFailed", message: "C:\\Users\\x" }, pawnioVersion: null, updateAvailable: true }), null);
  assert.match(stopped, /error \(hardware\.serviceFailed\)\n.*another build.*\n.*PawnIO: none/);
  assert.ok(!stopped.includes("Users"));
});

// ── Words ─────────────────────────────────────────────────────────────────

test("profiles, calibration and the promises of the setup card have a text in both languages", () => {
  for (const { hardware } of [tr, en]) {
    assert.deepEqual(Object.keys(hardware.profiles), FAN_PROFILES, "also the order of the selector");
    for (const phase of ["spinUp", "slowDown", "startUp"]) assert.ok(hardware.calibration.phases[phase], phase);
    assert.match(hardware.setup.points.join(" "), /vanta-hw-service.*PawnIO.*SHA-256.*%ProgramFiles%\\Vanta Deck\\hardware\\.*0 RAM \/ 0 CPU/);
    assert.ok(hardware.remove.points.join(" ").includes("PawnIO"), "says that the shared driver stays");
  }
  assert.deepEqual(Object.values(tr.hardware.profiles), ["Anakart", "Sessiz", "Dengeli", "Oyun", "Maks"]);
  assert.match(tr.hardware.boost.hint, /bir dakika/, "the button only says Boost");
});

test("fan cards spread over the rows instead of leaving one alone", () => {
  // 667 px (a 1080 portrait screen at 110 %) holds three cards.
  assert.equal(fanColumns(4, 667), 2);
  assert.equal(fanColumns(3, 667), 3);
  assert.equal(fanColumns(5, 667), 3);
  assert.equal(fanColumns(7, 667), 3);
  // A wide page takes them in one row.
  assert.equal(fanColumns(4, 1296), 4);
  assert.equal(fanColumns(7, 1296), 4);
  // Never fewer than one, nothing to place keeps the room's own count.
  assert.equal(fanColumns(2, 100), 1);
  assert.equal(fanColumns(0, 667), 3);
});
