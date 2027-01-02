// What one writes or picks on has to be seen in every palette, on every ground and on paper; the main text stays the strongest.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";
import { inflateSync } from "node:zlib";
import { contrast } from "../src/lib/contrast.ts";

const css = readFileSync(new URL("../src/index.css", import.meta.url), "utf8").replaceAll("\r", "");
const channels = (hex) => [1, 3, 5].map((i) => Number.parseInt(hex.slice(i, i + 2), 16));
const toHex = (c) => `#${c.map((v) => Math.round(v).toString(16).padStart(2, "0")).join("")}`;
const mix = (a, share, b) => toHex(channels(a).map((v, i) => v * share + channels(b)[i] * (1 - share)));

const PALETTES = [...css.matchAll(/\[data-palette="([\w-]+)"\] \{\n {2}color-scheme: (\w+);/g)].map(([, name, scheme]) => {
  // Every block of the palette's own, in order: the later one wins.
  const bodies = [...css.matchAll(new RegExp(`\\[data-palette="${name}"\\] \\{([^}]*)\\}`, "g"))].map((m) => m[1]);
  return { name, dark: scheme === "dark", token: (key) => bodies.map((body) => new RegExp(`--${key}: (#\\w{6});`).exec(body)?.[1]).filter(Boolean).at(-1) };
});
/** What `index.css` mixes into a ground for `--name`: on the light pages, or on the dark ones; null where there is nothing. */
const share = (p, name, of) => {
  const body = new RegExp(`--${name}: light-dark\\((.*)\\);`).exec(css)[1];
  const [light, dark] = [body.slice(0, body.lastIndexOf(", color-mix") < 0 ? body.lastIndexOf(",") : body.lastIndexOf(", color-mix")), body.slice(body.lastIndexOf(", color-mix") < 0 ? body.lastIndexOf(",") : body.lastIndexOf(", color-mix"))];
  const found = new RegExp(`var\\(--${of}\\) (\\d+)%`).exec(p.dark ? dark : light);
  return found ? Number(found[1]) / 100 : null;
};
const tone = (p, name, of, ground) => mix(p.token(of), share(p, name, of), ground);
const grounds = (p) => ["canvas", "surface", "elevated", "popover"].map(p.token).filter(Boolean);
/** Where fields and buttons stand: the page, a card, what floats, a card of the catalog. */
const CARD_LIFT = Number(/\.poster-card \{\n {2}--ground: light-dark\(var\(--surface\), color-mix\(in srgb, var\(--text\) (\d+)%, var\(--canvas\)\)\);/.exec(css)[1]) / 100;
const WHITE = Number(/--sheet: color-mix\(in srgb, white (\d+)%, var\(--surface\)\);/.exec(css)[1]) / 100;
const SHEET = Number(/\.bg-surface \{\n {2}--ground: var\(--surface\);\n {2}--sheet: color-mix\(in srgb, var\(--text\) (\d+)%, var\(--surface\)\);/.exec(css)[1]) / 100;
const places = (p) =>
  [
    ["page", p.token("canvas")],
    ["card", p.token("surface")],
    ["float", p.token("popover") ?? p.token("surface")],
    ["poster", p.dark ? mix(p.token("text"), CARD_LIFT, p.token("canvas")) : p.token("surface")],
  ].map(([place, ground]) => ({
    at: `${p.name}, ${place}`,
    page: place === "page",
    ground,
    field: p.dark ? tone(p, "field", "text", ground) : place === "page" ? mix("#ffffff", WHITE, p.token("surface")) : mix(p.token("text"), SHEET, ground),
    button: tone(p, "button", "text", ground),
    pressed: tone(p, "button-hover", "text", ground),
    segment: tone(p, "segment", "text", ground),
    edge: tone(p, "field-border", "text-faint", ground),
  }));
const reads = (what, a, b, least) => assert.ok(contrast(a, b) >= least, `${what}: ${contrast(a, b).toFixed(2)} < ${least}`);

/** As dark as the paper's hollows get, but for one pixel in twenty. */
const hollow = (() => {
  const png = readFileSync(new URL("../src/assets/paper.png", import.meta.url));
  const side = png.readUInt32BE(16);
  const data = [];
  for (let at = 8; at < png.length; at += 12 + png.readUInt32BE(at)) if (png.toString("latin1", at + 4, at + 8) === "IDAT") data.push(png.subarray(at + 8, at + 8 + png.readUInt32BE(at)));
  const rows = inflateSync(Buffer.concat(data));
  const pixels = Array.from({ length: side * side }, (_, i) => {
    const at = Math.floor(i / side) * (side * 2 + 1) + 1 + (i % side) * 2;
    return [rows[at], rows[at + 1] / 255];
  });
  const known = new Map();
  return (ground) => {
    if (known.has(ground)) return known.get(ground);
    const count = new Map();
    for (const [v, a] of pixels) {
      const hex = toHex(channels(ground).map((c) => c * (1 - a) + v * a));
      count.set(hex, (count.get(hex) ?? 0) + 1);
    }
    let left = pixels.length / 20;
    const [dark] = [...count].sort(([a], [b]) => contrast("#000000", a) - contrast("#000000", b)).find(([, n]) => (left -= n) < 0);
    known.set(ground, dark);
    return dark;
  };
})();

test("a field is told from its ground by its fill, and its edge helps", () => {
  assert.equal(PALETTES.length, 14);
  for (const p of PALETTES) {
    for (const { at, page, ground, field, edge } of places(p)) {
      reads(`${at}, fill`, field, ground, 1.07);
      reads(`${at}, edge`, edge, ground, 1.7);
      // A white sheet on the light page, a tone darker on a light card, a tone lighter on the dark.
      assert.equal(contrast("#000000", field) > contrast("#000000", ground), p.dark || page, `${at}: the wrong way`);
    }
    if (!p.dark) reads(`${p.name}, edge in the paper's hollow`, places(p)[0].edge, hollow(p.token("canvas")), 1.5);
  }
});

test("a button is stronger than a field everywhere", () => {
  for (const p of PALETTES) {
    for (const { at, page, ground, field, button } of places(p)) {
      reads(`${at}, button`, button, ground, 1.15);
      if (p.dark || !page) assert.ok(contrast(button, ground) > contrast(field, ground), at);
    }
  }
});

test("everything written on a field, a button or a row of radios is read", () => {
  for (const p of PALETTES) {
    const [text, muted, faint] = ["text", "text-muted", "text-faint"].map(p.token);
    for (const { at, ground, field, button, pressed, segment } of places(p)) {
      // No field stands on a card of the catalog.
      if (!at.endsWith("poster")) for (const [name, t] of [["text", text], ["muted", muted], ["faint", faint]]) reads(`${at}, ${name} in a field`, t, field, 4.5);
      for (const fill of [button, pressed]) reads(`${at}, a button's word`, text, fill, 4.5);
      reads(`${at}, a radio's word`, muted, segment, 4.5);
      reads(`${at}, the faint text`, faint, ground, 4.5);
    }
  }
});

test("a switch, known by its shape alone, keeps a strong edge on every ground, and on paper", () => {
  for (const p of PALETTES) {
    const line = tone(p, "control-edge", "text-faint", p.token("surface"));
    for (const ground of [...grounds(p), ...(p.dark ? [] : [hollow(p.token("canvas"))])]) reads(`${p.name} on ${ground}`, line, ground, 3);
  }
});

test("the words of a button that deletes are read while it is pointed at", () => {
  const part = Number(/--danger-hover: color-mix\(in srgb, var\(--destructive\) (\d+)%, var\(--surface\)\);/.exec(css)[1]) / 100;
  for (const p of PALETTES) {
    const [red, card] = [p.token("destructive"), p.token("surface")];
    reads(p.name, red, mix(red, part, card), 4.5);
  }
});

test("what is picked and the filled button keep their edge in every palette", () => {
  for (const p of PALETTES) {
    // Without its own, the edge is the fill's colour.
    const control = p.token("brand-control") ?? p.token("brand-strong") ?? p.token("brand");
    for (const ground of ["canvas", "surface"].map(p.token)) reads(`${p.name} on ${ground}`, control, ground, 3);
    // In a row of radios it is the only sign of the choice.
    for (const { at, segment } of places(p).slice(0, 3)) reads(`${at}, the picked one`, control, segment, 3);
  }
});

test("the main text is the strongest, the faint one the weakest, with and without paper", () => {
  const keep = Number(/--faint: color-mix\(in srgb, var\(--text-faint\) (\d+)%, black\)/.exec(css)[1]) / 100;
  for (const p of PALETTES) {
    const order = (texts, ground) => {
      const read = texts.map((t) => contrast(t, ground));
      assert.ok(read[0] >= read[1] && read[1] >= read[2], `${p.name} on ${ground}: ${read.map((r) => r.toFixed(2)).join(" / ")}`);
    };
    const [text, muted, faint] = ["text", "text-muted", "text-faint"].map(p.token);
    for (const ground of grounds(p)) order([text, muted, faint], ground);
    if (!p.dark) for (const ground of [p.token("canvas"), p.token("surface"), hollow(p.token("canvas"))]) order([text, ...[muted, faint].map((t) => toHex(channels(t).map((c) => c * keep)))], ground);
  }
});
