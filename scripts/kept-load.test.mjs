import assert from "node:assert/strict";
import { test } from "node:test";
import { forgetFailedLoads, keepLoad } from "../src/lib/kept-load.ts";

test("loaded ahead, it can be read at once: one load, one promise, status and value on it", async () => {
  let loads = 0;
  const view = keepLoad(async () => `code ${++loads}`);
  await view.preload();
  const promise = view.open();
  assert.equal(promise.status, "fulfilled");
  assert.equal(promise.value, "code 1");
  assert.equal(view.open(), promise);
  await view.preload();
  assert.equal(loads, 1);
});

test("opened before it is there, it is waited for, and its value stands before anyone waiting hears of it", async () => {
  const view = keepLoad(async () => "code");
  const promise = view.open();
  assert.equal(promise.status, undefined);
  let seen;
  await promise.then(() => (seen = promise.status));
  assert.equal(seen, "fulfilled");
});

test("a load that fails ahead of use is forgotten: opening tries again", async () => {
  let loads = 0;
  const view = keepLoad(async () => {
    if (++loads === 1) throw new Error("no file");
    return "code";
  });
  await view.preload();
  assert.equal(await view.open(), "code");
});

test("one that fails while it is waited for stays failed until it has been shown", async () => {
  let loads = 0;
  const view = keepLoad(async () => {
    if (++loads === 1) throw new Error("no file");
    return "code";
  });
  // Begun ahead of use, opened before it was over.
  const ahead = view.preload();
  const promise = view.open();
  await ahead;
  assert.equal(promise.status, "rejected");
  assert.equal(promise.reason.message, "no file");
  assert.equal(view.open(), promise, "rendering again must not load again");
  assert.equal(loads, 1);

  forgetFailedLoads();
  assert.equal(await view.open(), "code");
  forgetFailedLoads();
  assert.equal(view.open().status, "fulfilled", "what is there stays");
  assert.equal(loads, 2);
});
