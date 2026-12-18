// "Pastel accents" reach a picked accent too: soft fill, its own deep label, readable ink.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";
import { fromHex, pastelColors, pastelFill } from "../src/lib/accent-space.ts";
import { contrast } from "../src/lib/contrast.ts";

const css = readFileSync(new URL("../src/index.css", import.meta.url), "utf8").replaceAll("\r", "");
const LIGHT = [...css.matchAll(/\[data-palette="([\w-]+)"\] \{\n {2}color-scheme: light;([^}]*)\}/g)].map(([, name, body]) => ({
  name,
  surfaces: ["canvas", "surface", "elevated"].map((key) => new RegExp(`--${key}: (#\\w{6});`).exec(body)?.[1]).filter(Boolean),
}));

// Presets, greys, loud and dark picks, and a sweep round the hue circle.
const ACCENTS = ["#7c6cff", "#3b82f6", "#f59e0b", "#f43f5e", "#10b981", "#ffffff", "#000000", "#808080", "#ffff00", "#00ffff", "#2a2a40"];
for (let h = 0; h < 360; h += 30) ACCENTS.push(`#${[0, 120, 240].map((o) => Math.round(127 + 127 * Math.cos(((h - o) * Math.PI) / 180)).toString(16).padStart(2, "0")).join("")}`);

test("every light palette is read from index.css", () => {
  assert.ok(LIGHT.length >= 4, `found ${LIGHT.length}`);
  for (const p of LIGHT) assert.equal(p.surfaces.length, 3, p.name);
});

test("a picked accent's pastel reads like the palettes' own", () => {
  for (const { name, surfaces } of LIGHT) {
    for (const accent of ACCENTS) {
      const c = pastelColors(accent, surfaces);
      const at = `${name} ${accent}`;
      for (const s of surfaces) {
        assert.ok(contrast(c.ink, s) >= 4.5, `${at}: ink ${c.ink} on ${s}`);
        assert.ok(contrast(c.control, s) >= 3, `${at}: control ${c.control} on ${s}`);
      }
      assert.ok(contrast(c.onFill, c.fill) >= 4.5, `${at}: label ${c.onFill} on ${c.fill}`);
      assert.ok(contrast(c.onFill, c.fillHover) >= 4.5, `${at}: label ${c.onFill} on hover ${c.fillHover}`);
      // Soft: a light fill, not the picked colour itself.
      assert.ok(fromHex(c.fill).l > 0.8, `${at}: fill ${c.fill} is not soft`);
    }
  }
});

test("the pastel keeps the picked colour's hue", () => {
  const surfaces = LIGHT[0].surfaces;
  for (const accent of ["#3b82f6", "#f43f5e", "#10b981", "#f59e0b"]) {
    const want = fromHex(accent).h;
    const got = fromHex(pastelColors(accent, surfaces).fill).h;
    const off = Math.abs((((got - want) % 360) + 540) % 360 - 180);
    assert.ok(off < 12, `${accent}: hue ${want.toFixed(0)} became ${got.toFixed(0)}`);
  }
});

test("a light swatch shows the fill the button gets, on every light palette", () => {
  for (const { surfaces } of LIGHT) for (const accent of ACCENTS) assert.equal(pastelFill(accent), pastelColors(accent, surfaces).fill, accent);
});
