import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";
import { inflateSync } from "node:zlib";
import { contrast } from "../src/lib/contrast.ts";

const css = readFileSync(new URL("../src/index.css", import.meta.url), "utf8").replaceAll("\r", "");
const png = readFileSync(new URL("../src/assets/paper.png", import.meta.url));

/** Grey and alpha of every pixel, as `make-paper.mjs` writes them (no row filter). */
function pixels() {
  const side = png.readUInt32BE(16);
  const data = [];
  for (let at = 8; at < png.length; at += 12 + png.readUInt32BE(at)) {
    if (png.toString("latin1", at + 4, at + 8) === "IDAT") data.push(png.subarray(at + 8, at + 8 + png.readUInt32BE(at)));
  }
  const rows = inflateSync(Buffer.concat(data));
  const out = [];
  for (let i = 0; i < side * side; i++) {
    const at = Math.floor(i / side) * (side * 2 + 1) + 1 + (i % side) * 2;
    out.push([rows[at], rows[at + 1] / 255]);
  }
  return { side, out };
}

const channels = (hex) => [1, 3, 5].map((i) => Number.parseInt(hex.slice(i, i + 2), 16));
const toHex = (c) => `#${c.map((v) => Math.round(v).toString(16).padStart(2, "0")).join("")}`;

const LIGHT = [...css.matchAll(/\[data-palette="([\w-]+)"\] \{\n {2}color-scheme: light;([^}]*)\}/g)].map(([, name, body]) => ({
  name,
  token: (key) => new RegExp(`--${key}: (#\\w{6});`).exec(body)?.[1],
}));

test("the tile is drawn at twice the size it is shown at", () => {
  const shown = Number(/paper\.png"\);\s*background-size: (\d+)px \1px;/.exec(css)?.[1]);
  assert.equal(pixels().side, shown * 2);
});

test("with the paper texture quiet text reads at least as well as without it", () => {
  const keep = Number(/--faint: color-mix\(in srgb, var\(--text-faint\) (\d+)%, black\)/.exec(css)?.[1]) / 100;
  assert.equal(LIGHT.length, 6);
  const { out } = pixels();
  for (const { name, token } of LIGHT) {
    const canvas = channels(token("canvas"));
    // As dark as the hollows get, but for one pixel in twenty.
    const ground = out.map(([v, a]) => toHex(canvas.map((c) => c * (1 - a) + v * a))).sort((a, b) => contrast("#000000", a) - contrast("#000000", b));
    const hollow = ground[Math.floor(ground.length / 20)];
    for (const key of ["text-muted", "text-faint"]) {
      const plain = contrast(token(key), token("canvas"));
      const onPaper = contrast(toHex(channels(token(key)).map((c) => c * keep)), hollow);
      assert.ok(onPaper >= Math.max(4.5, plain), `${name} ${key}: ${onPaper.toFixed(2)} on paper, ${plain.toFixed(2)} without`);
    }
  }
});
