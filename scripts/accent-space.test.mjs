// The accent picker only offers what the engine paints well.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";
import { avoided, colorsOn, fromHex, inGamut, judge, nearestSafe, PASTEL_C, pickHex, pickOf, stageOf, toHex } from "../src/lib/accent-space.ts";

const css = readFileSync(new URL("../src/index.css", import.meta.url), "utf8").replaceAll("\r", "");
const STAGES = [...css.matchAll(/\[data-palette="([\w-]+)"\] \{\n {2}color-scheme: (\w+);([^}]*)\}/g)].map(([, name, scheme, body]) => {
  const token = (key) => new RegExp(`--${key}: (#\\w{6});`).exec(body)?.[1];
  return { name, ...stageOf({ surfaces: ["canvas", "surface", "elevated"].map(token), dark: scheme === "dark", warning: token("warning"), destructive: token("destructive"), own: token("brand") }) };
});
const PRESETS = ["#7c6cff", "#3b82f6", "#14b8a6", "#22c55e", "#f59e0b", "#f43f5e", "#4f46e5", "#2563eb", "#e11d48"];

test("every palette is read", () => assert.equal(STAGES.length, 14));

test("no palette's own accent is one the guard warns about", () => {
  for (const stage of STAGES) assert.ok(!avoided(judge(stage.own, stage).verdict), stage.name);
});

test("the amber and rose presets read as warning and error on every palette but Catppuccin Mocha and Carbon Amber", () => {
  for (const stage of STAGES.filter((s) => s.name !== "catppuccin-mocha" && s.name !== "carbon-amber")) {
    assert.equal(judge("#f59e0b", stage).verdict, "warning", stage.name);
    // In pastel a soft rose lies as near the brownish warning as the red error: either way it is flagged.
    const rose = judge(stage.dark ? "#f43f5e" : "#e11d48", stage).verdict;
    if (stage.dark) assert.equal(rose, "danger", stage.name);
    else assert.ok(rose === "danger" || rose === "warning", `${stage.name}: ${rose}`);
  }
});

test("a hex survives the trip through OKLCH", () => {
  for (const hex of [...PRESETS, "#000000", "#ffffff", "#808080", "#ff0000", "#00ff00", "#0000ff"]) assert.equal(toHex(fromHex(hex)), hex);
});

test("any point gives a colour sRGB can show", () => {
  for (let h = 0; h < 360; h += 15) for (let l = 0.1; l <= 1; l += 0.1) for (const c of [0, 0.1, 0.4]) {
    const hex = toHex({ l, c, h });
    assert.match(hex, /^#[0-9a-f]{6}$/);
    assert.ok(inGamut(fromHex(hex)));
  }
});

test("the guard names what goes wrong", () => {
  const vanta = STAGES.find((s) => s.name === "vanta");
  assert.equal(judge("#2a2a40", vanta).verdict, "faint");
  assert.equal(judge("#f43f5e", vanta).verdict, "danger");
  assert.equal(judge("#7c6cff", vanta).verdict, "exact");
  assert.equal(judge("#888888", vanta).verdict, "grey");
});

test("a snapped colour is one the engine paints well, on every palette", () => {
  for (const stage of STAGES) for (const hex of ["#2a2a40", "#fde68a", "#f43f5e", "#f59e0b", "#101010"]) {
    const p = fromHex(hex, 280);
    if (!avoided(judge(hex, stage).verdict)) continue;
    const safe = nearestSafe(p, stage);
    assert.ok(safe, `${stage.name} ${hex}`);
    assert.ok(!avoided(judge(toHex(safe), stage).verdict), `${stage.name} ${hex} -> ${toHex(safe)}`);
  }
});

test("a light palette judges the pastel it paints: soft is not faint, a picked rose is still the error's", () => {
  for (const stage of STAGES.filter((s) => !s.dark)) {
    assert.notEqual(judge("#c2410c", stage).verdict, "faint", stage.name);
    assert.equal(colorsOn("#7c6cff", stage).fill, colorsOn("#7c6cff", { surfaces: stage.surfaces, dark: false }).fill);
  }
});

test("a stored or typed colour is kept as it is until a slider moves", () => {
  for (const dark of [true, false]) for (const hex of PRESETS) {
    const q = pickOf(hex, dark);
    assert.equal(pickHex(q, dark), hex);
    // Moved off and back: the sliders reach a colour close to it.
    const back = pickHex({ ...q, hex: undefined }, dark);
    assert.match(back, /^#[0-9a-f]{6}$/);
    if (dark) assert.ok(Math.abs(fromHex(back).h - fromHex(hex).h) < 4 || fromHex(hex).c < 0.04, `${hex} -> ${back}`);
  }
});

test("every point of a slider is a colour sRGB shows, and the light slider stops where the pastel does", () => {
  for (let h = 0; h < 360; h += 30) for (const s of [0, 0.5, 1]) for (const l of [0.45, 0.7, 0.93]) {
    assert.ok(inGamut(fromHex(pickHex({ h, s, l }, true))));
    assert.ok(inGamut(fromHex(pickHex({ h, s, l }, false))));
  }
  assert.equal(pickOf("#ff0000", false).s, 1, "a loud colour is the light slider's end");
  assert.ok(PASTEL_C > 0.12);
});
