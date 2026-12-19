import assert from "node:assert/strict";
import { afterEach, beforeEach, test } from "node:test";
import { everyWhileVisible, whenVisible } from "../src/lib/visible-interval.ts";

let page;
beforeEach(() => {
  page = Object.assign(new EventTarget(), { hidden: false });
  globalThis.document = page;
});
afterEach(() => delete globalThis.document);

const show = (shown) => {
  page.hidden = !shown;
  page.dispatchEvent(new Event("visibilitychange"));
};

test("ticks only while the window can be seen, and at once when it is back", (t) => {
  t.mock.timers.enable({ apis: ["setInterval"] });
  let ticks = 0;
  const stop = everyWhileVisible(() => ticks++, 1000);
  assert.equal(ticks, 0, "the first run is the caller's");
  t.mock.timers.tick(2000);
  assert.equal(ticks, 2);

  show(false);
  t.mock.timers.tick(60_000);
  assert.equal(ticks, 2, "nothing runs in the tray");

  show(true);
  assert.equal(ticks, 3, "nothing old is shown");
  t.mock.timers.tick(1000);
  assert.equal(ticks, 4);

  stop();
  show(false);
  show(true);
  t.mock.timers.tick(5000);
  assert.equal(ticks, 4, "gone with the component");
});

test("a component that mounts in a hidden window waits", (t) => {
  t.mock.timers.enable({ apis: ["setInterval"] });
  page.hidden = true;
  let ticks = 0;
  const stop = everyWhileVisible(() => ticks++, 1000);
  t.mock.timers.tick(5000);
  assert.equal(ticks, 0);
  show(true);
  assert.equal(ticks, 1);
  stop();
});

test("once visible: at once on screen, else when the window comes out of the tray", () => {
  let runs = 0;
  whenVisible(() => runs++);
  assert.equal(runs, 1);

  page.hidden = true;
  const cancel = whenVisible(() => runs++);
  show(false);
  assert.equal(runs, 1, "nothing walks the disk in the tray");
  show(true);
  assert.equal(runs, 2);
  show(false);
  show(true);
  assert.equal(runs, 2, "only once");
  cancel();

  page.hidden = true;
  whenVisible(() => runs++)();
  show(true);
  assert.equal(runs, 2, "gone with the component");
});
