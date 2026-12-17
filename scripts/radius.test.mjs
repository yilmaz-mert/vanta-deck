import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";
import { nested, RADIUS } from "../src/lib/radius.ts";

const css = readFileSync(new URL("../src/index.css", import.meta.url), "utf8");

test("the px corners are those of the classes", () => {
  const base = Number(/--radius:\s*([\d.]+)rem;/.exec(css)?.[1]) * 16;
  for (const [name, px] of Object.entries(RADIUS)) {
    const rule = new RegExp(`--radius-${name}:\\s*(?:var\\(--radius\\)|calc\\(var\\(--radius\\) ([+-]) (\\d+)px\\));`).exec(css);
    assert.ok(rule, `--radius-${name} in index.css`);
    const offset = rule[1] === undefined ? 0 : Number(`${rule[1]}${rule[2]}`);
    assert.equal(px, base + offset, name);
  }
});

test("a corner inside another shares its centre, and stays a corner", () => {
  assert.equal(nested(RADIUS.lg, 3), 9);
  assert.equal(nested(RADIUS.lg, 4), RADIUS.sm);
  assert.equal(nested(RADIUS.lg, 0), RADIUS.lg);
  assert.equal(nested(7, 6), 3);
});

// Their labels carry the hover and focus shape as a class, which Tailwind has to find as text.
test("a pill and the label it fills have the same corner", () => {
  const read = (path) => readFileSync(new URL(`../src/${path}`, import.meta.url), "utf8");
  assert.match(read("components/ui/segmented.tsx"), /nested\(RADIUS\.lg, 3\)[^]*"relative rounded-\[9px\] /);
  assert.match(read("features/hardware/TopBar.tsx"), /nested\(RADIUS\.lg, 4\)[^]*h-7 cursor-pointer items-center rounded-sm /);
});
