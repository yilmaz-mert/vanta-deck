/** Run by `pnpm test`: the time left of the catalog's first reading. */
import assert from "node:assert/strict";
import { test } from "node:test";
import { calmMinutes, secondsLeft, withSample } from "../src/features/catalog/read-pace.ts";

/** One event a second, `pace` pages each. */
const reading = (count, pace, total = 8500) => Array.from({ length: count }, (_, i) => ({ at: i * 1000, posts: i * pace, total })).reduce((samples, sample) => withSample(samples, sample), []);

test("the time left comes from the pace of the last events", () => {
  assert.equal(secondsLeft(reading(6, 100)), 80);
  assert.equal(secondsLeft(reading(60, 100)), 26);
  assert.equal(secondsLeft(reading(6, 100, 400)), 0, "a total that has grown past is no negative time");
});

test("it says nothing before the pace is known", () => {
  assert.equal(secondsLeft([]), null);
  assert.equal(secondsLeft(reading(4, 100)), null);
  assert.equal(secondsLeft(reading(20, 0)), null, "the same count again is no event");
});

test("a reading that began again starts its own pace", () => {
  const again = { at: 60_000, posts: 50, total: 8500 };
  assert.deepEqual(withSample(reading(10, 100), again), [again]);
  // Continued after a break: only what was left is counted, and it is further than before.
  const continued = { at: 600_000, posts: 1200, total: 7493 };
  assert.deepEqual(withSample(reading(10, 100), continued), [continued]);
});

test("the minutes go down with the work and up only when the pace has changed", () => {
  assert.equal(calmMinutes(null, 100), 2);
  assert.equal(calmMinutes(1, 100), 1, "a slow moment");
  assert.equal(calmMinutes(1, 200), 3);
  assert.equal(calmMinutes(2, 59), 0);
});
