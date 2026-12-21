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
  // 384 KB since the wet drawings and the washi edge (plan 2, 2026-12-22): they only add to the
  // installer, a mask loads when its screen opens.
  assert.ok(total <= 384 * 1024, `all drawings: ${total} bytes`);
});

test("every wet drawing (InkArt's WET) has its dry one, at half its size", () => {
  const block = source.slice(source.indexOf("const WET"), source.indexOf("const dried"));
  const fileOf = Object.fromEntries([...source.matchAll(/import (\w+) from "@\/assets\/ink\/([a-z-]+\.png)"/g)].map((m) => [m[1], m[2]]));
  const wet = [...block.matchAll(/src: (\w+), w:/g)].map((m) => fileOf[m[1]]);
  assert.ok(wet.length > 0);
  for (const file of wet) {
    const dry = file.replace(/-wet\.png$/, ".png");
    assert.ok(files.includes(dry), `${file} without ${dry}`);
    const [a, b] = [header(file), header(dry)];
    assert.deepEqual([a.w, a.h], [Math.floor(b.w / 2), Math.floor(b.h / 2)], file);
  }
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
