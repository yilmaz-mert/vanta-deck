// Run with `pnpm test`: where a cover flight starts, and when it is not flown at all.
import assert from "node:assert/strict";
import { test } from "node:test";
import { flightFrom, inView } from "../src/features/library/flight-geometry.ts";

const box = (left, top, width, height) => ({ left, top, width, height });

test("a cover already in place needs no movement", () => {
  assert.deepEqual(flightFrom(box(40, 60, 128, 192), box(40, 60, 128, 192)), { move: "translate(0px, 0px)", size: "scale(1)" });
});

test("a grid card is moved and scaled onto the game page's cover", () => {
  // A 200 px card at the right of the grid; the page's cover is 128 px.
  assert.deepEqual(flightFrom(box(1100, 300, 200, 300), box(120, 400, 128, 192)), { move: "translate(980px, -100px)", size: "scale(1.5625)" });
});

test("going back, the page's cover is drawn at the card's size", () => {
  assert.deepEqual(flightFrom(box(120, 400, 128, 192), box(1100, 300, 200, 300)), { move: "translate(-980px, 100px)", size: "scale(0.64)" });
});

test("fractions are rounded, and an empty target does not divide by zero", () => {
  assert.deepEqual(flightFrom(box(10.333, 0.1666, 100, 150), box(0, 0, 300, 450)), { move: "translate(10.33px, 0.17px)", size: "scale(0.3333)" });
  assert.deepEqual(flightFrom(box(0, 0, 100, 150), box(0, 0, 0, 0)), { move: "translate(0px, 0px)", size: "scale(1)" });
});

test("a landing place is flown to only if at least half of it can be seen", () => {
  const view = box(0, 0, 1200, 800);
  assert.equal(inView(box(100, 100, 200, 300), view), true);
  assert.equal(inView(box(100, 600, 200, 300), view), true); // 200 of 300 px visible
  assert.equal(inView(box(100, 700, 200, 300), view), false); // 100 of 300 px visible
  assert.equal(inView(box(100, 900, 200, 300), view), false); // scrolled out of sight
  assert.equal(inView(box(-150, 100, 200, 300), view), false); // only a quarter visible
  assert.equal(inView(box(100, 100, 0, 0), view), false);
});
