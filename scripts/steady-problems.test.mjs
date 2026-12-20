// Run with `pnpm test`: a problem that comes and goes with each measurement does not make the hardware page jump.
import assert from "node:assert/strict";
import { test } from "node:test";
import { HIDE_AFTER_MS, SHOW_AFTER_MS, steady } from "../src/features/hardware/steady.ts";

const busy = { code: "hardware.busBusy", message: "" };
const hot = { code: "hardware.critical", message: "" };

/** Feeds one measurement a second; `at(i)` says what the service reported in second `i`. */
function run(seconds, at) {
  let seen = new Map();
  const shown = [];
  for (let i = 0; i < seconds; i++) {
    const out = steady(seen, at(i), i * 1000);
    seen = out.seen;
    shown.push(out.shown.map((p) => p.code).join(","));
  }
  return shown;
}

test("a problem that flickers every second shows once, steadily, and goes after it stops", () => {
  const shown = run(20, (i) => (i < 10 && i % 2 === 0 ? [busy] : []));
  const first = shown.findIndex((s) => s !== "");
  assert.equal(first, SHOW_AFTER_MS / 1000 + (SHOW_AFTER_MS / 1000) % 2, "shown once it has lasted");
  const last = shown.findLastIndex((s) => s !== "");
  assert.ok(shown.slice(first, last + 1).every((s) => s === "hardware.busBusy"), "never closes in between");
  assert.equal(last, 8 + HIDE_AFTER_MS / 1000 - 1, "gone once it has been away long enough");
});

test("a single blip never shows", () => {
  assert.ok(run(12, (i) => (i === 2 ? [busy] : [])).every((s) => s === ""));
});

test("the critical temperature shows at once", () => {
  assert.equal(run(1, () => [hot])[0], "hardware.critical");
});

test("it says when time alone changes the answer", () => {
  const first = steady(new Map(), [busy], 0);
  assert.equal(first.wake, SHOW_AFTER_MS);
  const later = steady(first.seen, [], 1000);
  assert.equal(later.wake, HIDE_AFTER_MS - 1000);
  assert.equal(steady(new Map(), [], 0).wake, null);
});
