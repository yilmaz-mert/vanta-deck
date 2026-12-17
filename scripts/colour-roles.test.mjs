// What the colours of every palette have to keep apart: an install, a download, a warning.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";
import { accentColors, APART, companionTone, contrast, distance } from "../src/lib/contrast.ts";

const read = (path) => readFileSync(new URL(`../src/${path}`, import.meta.url), "utf8").replaceAll("\r", "");
const css = read("index.css");

const PALETTES = [...css.matchAll(/\[data-palette="([\w-]+)"\] \{\n {2}color-scheme: (\w+);([^}]*)\}/g)].map(([, name, scheme, body]) => {
  const token = (key) => new RegExp(`--${key}: (#\\w{6});`).exec(body)?.[1];
  return {
    name,
    dark: scheme === "dark",
    surfaces: ["canvas", "surface", "elevated"].map(token),
    brand: token("brand"),
    warning: token("warning"),
    download: new RegExp(`\\[data-palette="${name}"\\] \\{\\n  --work-download: (#\\w{6});`).exec(css)?.[1] ?? token("brand-alt"),
  };
});

test("a download and an install are told apart in every palette", () => {
  assert.equal(PALETTES.length, 14);
  for (const p of PALETTES) {
    assert.ok(distance(p.brand, p.download) >= APART, `${p.name}: ${distance(p.brand, p.download).toFixed(1)}`);
    for (const tone of [p.brand, p.download]) assert.ok(p.surfaces.every((b) => contrast(tone, b) >= 3), `${p.name}: ${tone} on its surfaces`);
  }
});

test("a warning reads, and is neither of the two", () => {
  for (const p of PALETTES) {
    assert.ok(p.surfaces.every((b) => contrast(p.warning, b) >= 4.5), `${p.name}: ${p.warning} as text`);
    for (const tone of [p.brand, p.download]) assert.ok(distance(p.warning, tone) >= 10, `${p.name}: ${distance(p.warning, tone).toFixed(1)} from ${tone}`);
  }
});

test("with a picked accent the download still stands apart from it", () => {
  const presets = [...read("app/appearance.ts").matchAll(/\{ id: "\w+", dark: "(#\w{6})", light: "(#\w{6})" \}/g)];
  assert.equal(presets.length, 6);
  for (const p of PALETTES) {
    for (const accent of [...presets.map(([, dark, light]) => (p.dark ? dark : light)), "#ffffff", "#000000", "#8b5cf6", "#38bdf8"]) {
      const { ink } = accentColors(accent, p.surfaces, p.dark);
      const tone = companionTone(ink, p.download, p.surfaces, p.dark);
      assert.ok(distance(tone, ink) >= APART, `${p.name} with ${accent}: ${tone} beside ${ink}`);
      assert.ok(p.surfaces.every((b) => contrast(tone, b) >= 3), `${p.name} with ${accent}: ${tone}`);
    }
  }
  assert.equal(companionTone("#7c6cff", "#4fc3d9", ["#09090b"], true), "#4fc3d9", "far enough already: the palette's own");
  assert.notEqual(companionTone("#38bdf8", "#4fc3d9", ["#09090b"], true), "#4fc3d9");
});
