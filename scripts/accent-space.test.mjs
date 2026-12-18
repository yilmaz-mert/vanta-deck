// The accent picker only offers what the engine paints well.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";
import { avoided, cusp, fromHex, gamutEdge, harmonies, inGamut, judge, nearestSafe, nudge, planeLight, stageOf, toHex } from "../src/lib/accent-space.ts";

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
    assert.equal(judge(stage.dark ? "#f43f5e" : "#e11d48", stage).verdict, "danger", stage.name);
  }
});

// Pastel accents (`data-pastel`): the light palettes' own tone moves, the surfaces and status colours stay.
const PASTEL = [...css.matchAll(/\[data-pastel\]\[data-palette="([\w-]+)"\] \{([^}]*)\}/g)].map(([, name, body]) => {
  const base = STAGES.find((s) => s.name === name);
  const own = /--brand: (#\w{6});/.exec(body)?.[1];
  return { name, ...stageOf({ surfaces: base.surfaces, dark: base.dark, warning: base.warning, destructive: base.destructive, own }) };
});

test("every light palette has a pastel stage, and its own accent passes the guard", () => {
  assert.equal(PASTEL.length, STAGES.filter((s) => !s.dark).length);
  for (const stage of PASTEL) assert.ok(!avoided(judge(stage.own, stage).verdict), stage.name);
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

test("harmonies are never a colour the guard warns about", () => {
  for (const stage of STAGES) for (const hex of PRESETS) for (const h of harmonies(fromHex(hex), stage)) assert.ok(!avoided(judge(h.hex, stage).verdict), `${stage.name} ${hex} ${h.turn}`);
});

test("the plane's outline runs along the edge of what sRGB shows", () => {
  for (const h of [0, 75, 140, 220, 290]) {
    const edge = cusp(h).c;
    const outline = gamutEdge(h, edge, 48);
    assert.equal(outline.length, 49);
    outline.forEach((share, i) => {
      const l = planeLight(i / 48);
      assert.ok(share > 0 && share <= 1, `${h} ${i}`);
      assert.ok(inGamut({ l, c: share * edge * 0.999, h }), `${h} ${i} inside`);
      if (share < 0.999) assert.ok(!inGamut({ l, c: share * edge * 1.01 + 0.001, h }), `${h} ${i} beyond`);
    });
  }
  // The cusp touches the right side.
  assert.ok(Math.max(...gamutEdge(140, cusp(140).c, 96)) > 0.98);
});

test("arrows nudge, Shift takes a big step, hue wraps", () => {
  const p = { l: 0.6, c: 0.1, h: 359.5 };
  assert.ok(nudge(p, "ArrowUp", true, "plane", 0.3).l - p.l > nudge(p, "ArrowUp", false, "plane", 0.3).l - p.l);
  assert.ok(nudge(p, "ArrowRight", false, "hue", 0).h < 1);
  assert.equal(nudge(p, "Enter", false, "plane", 0.3), null);
});
