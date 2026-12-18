// Brush drawings (src/assets/ink): masks that stay small and match what InkArt.tsx says about them.
import assert from "node:assert/strict";
import { readdirSync, readFileSync } from "node:fs";
import { test } from "node:test";

const DIR = new URL("../src/assets/ink/", import.meta.url);
const files = readdirSync(DIR).filter((f) => f.endsWith(".png"));
const source = readFileSync(new URL("../src/components/brand/InkArt.tsx", import.meta.url), "utf8");

/** Width, height and colour type from the PNG header. */
const header = (file) => {
  const b = readFileSync(new URL(file, DIR));
  assert.equal(b.toString("latin1", 1, 4), "PNG", file);
  return { w: b.readUInt32BE(16), h: b.readUInt32BE(20), type: b[25], bytes: b.length };
};

test("every drawing is a small RGBA mask", () => {
  assert.ok(files.length > 0);
  let total = 0;
  for (const file of files) {
    const { type, bytes } = header(file);
    assert.equal(type, 6, `${file}: RGBA, the colour comes from the theme`);
    assert.ok(bytes <= 64 * 1024, `${file}: ${bytes} bytes`);
    total += bytes;
  }
  assert.ok(total <= 256 * 1024, `all drawings: ${total} bytes`);
});

test("InkArt imports every drawing and knows its real size", () => {
  const imported = [...source.matchAll(/from "@\/assets\/ink\/([a-z-]+\.png)"/g)].map((m) => m[1]).sort();
  assert.deepEqual(imported, [...files].sort());
  const sizes = Object.fromEntries([...source.matchAll(/src: (\w+), w: (\d+), h: (\d+)/g)].map((m) => [m[1], { w: Number(m[2]), h: Number(m[3]) }]));
  for (const [, name, file] of source.matchAll(/import (\w+) from "@\/assets\/ink\/([a-z-]+\.png)"/g)) {
    const { w, h } = header(file);
    assert.deepEqual(sizes[name], { w, h }, file);
  }
});
