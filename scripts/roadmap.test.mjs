// Run with `pnpm test`: the roadmap in Settings stays in one honest shape.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";
import { current, isStep, ROADMAP } from "../src/features/settings/roadmap.ts";

const steps = ROADMAP.flatMap((s) => s.entries.filter(isStep));
const releases = ROADMAP.flatMap((s) => s.entries.filter((e) => !isStep(e)));

test("exactly one step is current", () => {
  assert.equal(steps.filter((s) => s.state === "current").length, 1);
  assert.ok(current());
});

test("done comes before current, current before next and later", () => {
  const rank = { done: 0, current: 1, next: 2, later: 3 };
  const order = steps.map((s) => rank[s.state]);
  assert.deepEqual(order, [...order].sort((a, b) => a - b));
});

test("no step is listed twice", () => {
  assert.equal(new Set(steps.map((s) => s.id)).size, steps.length);
});

test("releases are in order and each one follows a shipped step", () => {
  const versions = releases.map((r) => r.version.split(".").map(Number));
  for (let i = 1; i < versions.length; i++) {
    const [a, b] = [versions[i - 1], versions[i]];
    assert.ok(a[0] < b[0] || (a[0] === b[0] && (a[1] < b[1] || (a[1] === b[1] && a[2] < b[2]))), `${a} before ${b}`);
  }
  for (const stage of ROADMAP)
    stage.entries.forEach((e, i) => {
      if (!isStep(e)) assert.ok(stage.entries.slice(0, i).some((p) => isStep(p) && p.state === "done"), e.version);
    });
});

test("the version in package.json has its release on the roadmap", () => {
  const { version } = JSON.parse(readFileSync(new URL("../package.json", import.meta.url), "utf8"));
  assert.ok(releases.some((r) => r.version === version), `add release("${version}", …) to roadmap.ts`);
});
