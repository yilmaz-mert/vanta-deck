// What the colours of every palette have to keep apart: an install, a download, a warning.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";
import { fromHex } from "../src/lib/accent-space.ts";
import { accentColors, APART, companionTone, contrast, distance } from "../src/lib/contrast.ts";
import { pastelColors } from "../src/lib/pastel.ts";

/** What `paintAccent` makes of a picked accent: pastel on a light palette. */
const picked = (accent, p) => (p.dark ? accentColors(accent, p.surfaces, true) : pastelColors(accent, p.surfaces));

const read = (path) => readFileSync(new URL(`../src/${path}`, import.meta.url), "utf8").replaceAll("\r", "");
const css = read("index.css");

const PALETTES = [...css.matchAll(/\[data-palette="([\w-]+)"\] \{\n {2}color-scheme: (\w+);([^}]*)\}/g)].map(([, name, scheme, body]) => {
  const token = (key) => new RegExp(`--${key}: (#\\w{6});`).exec(body)?.[1];
  return {
    name,
    dark: scheme === "dark",
    surfaces: ["canvas", "surface", "elevated"].map(token),
    text: token("text"),
    quiet: token("text-muted"),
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

test("the sidebar's row reads on the work that fills it", () => {
  const share = { light: 12, dark: 18 };
  for (const [scheme, mixed] of Object.entries(share)) assert.ok(css.includes(`currentColor ${mixed}%, transparent)`), scheme);
  const channels = (hex) => [1, 3, 5].map((i) => Number.parseInt(hex.slice(i, i + 2), 16));
  const over = (tone, ground, k) => `#${channels(tone).map((v, i) => Math.round((v * k + channels(ground)[i] * (100 - k)) / 100).toString(16).padStart(2, "0")).join("")}`;
  const presets = [...read("app/appearance.ts").matchAll(/\{ id: "\w+", dark: "(#\w{6})", light: "(#\w{6})" \}/g)];
  for (const p of PALETTES) {
    const [canvas, , elevated] = p.surfaces;
    const accents = presets.map(([, dark, light]) => picked(p.dark ? dark : light, p).ink);
    for (const tone of [p.brand, p.download, ...accents]) {
      // Its text is quiet on the canvas, and the full colour on the open page's highlight.
      const onCanvas = contrast(p.quiet, over(tone, canvas, share[p.dark ? "dark" : "light"]));
      const onPill = contrast(p.text, over(tone, elevated, share[p.dark ? "dark" : "light"]));
      assert.ok(onCanvas >= 4.5 && onPill >= 4.5, `${p.name} on ${tone}: ${onCanvas.toFixed(2)}, open ${onPill.toFixed(2)}`);
    }
  }
});

test("with a picked accent the download still stands apart from it", () => {
  const presets = [...read("app/appearance.ts").matchAll(/\{ id: "\w+", dark: "(#\w{6})", light: "(#\w{6})" \}/g)];
  assert.equal(presets.length, 6);
  for (const p of PALETTES) {
    for (const accent of [...presets.map(([, dark, light]) => (p.dark ? dark : light)), "#ffffff", "#000000", "#8b5cf6", "#38bdf8"]) {
      const { ink } = picked(accent, p);
      const tone = companionTone(ink, p.download, p.surfaces, p.dark);
      assert.ok(distance(tone, ink) >= APART, `${p.name} with ${accent}: ${tone} beside ${ink}`);
      assert.ok(p.surfaces.every((b) => contrast(tone, b) >= 3), `${p.name} with ${accent}: ${tone}`);
    }
  }
  assert.equal(companionTone("#7c6cff", "#4fc3d9", ["#09090b"], true), "#4fc3d9", "far enough already: the palette's own");
  assert.notEqual(companionTone("#38bdf8", "#4fc3d9", ["#09090b"], true), "#4fc3d9");
});

test("the light palettes are pastel and keep every role: ink reads, labels read, a download is not an install, amber is the warning's", () => {
  const light = PALETTES.filter((p) => !p.dark);
  assert.equal(light.length, 6);
  for (const p of light) {
    const { name } = p;
    // Every block of the palette's own, in order: the later one wins (the switch's edge, the download).
    const bodies = [...css.matchAll(new RegExp(`\\[data-palette="${name}"\\] \\{([^}]*)\\}`, "g"))].map((m) => m[1]);
    const token = (key) => bodies.map((body) => new RegExp(`--${key}: (#\\w{6});`).exec(body)?.[1]).filter(Boolean).at(-1);
    const [ink, fill, hover, onFill, control] = ["brand", "brand-strong", "brand-strong-hover", "primary-foreground", "brand-control"].map(token);
    assert.ok(control && fromHex(fill).l > 0.75, `${name}: a soft fill (${fill}) and its own switch edge`);
    const download = p.download;
    assert.ok(p.surfaces.every((b) => contrast(ink, b) >= 4.5 && contrast(download, b) >= 4.5), `${name}: ink and download as text`);
    assert.ok(contrast(onFill, fill) >= 4.5 && contrast(onFill, hover) >= 4.5, `${name}: the label on the fill`);
    assert.ok(p.surfaces.every((b) => contrast(control, b) >= 3), `${name}: a switch's edge`);
    assert.ok(distance(ink, download) >= APART, `${name}: ${distance(ink, download).toFixed(1)}`);
    for (const tone of [ink, fill, download]) assert.ok(distance(p.warning, tone) >= 10, `${name}: ${tone} beside the warning`);
  }
});
