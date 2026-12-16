// Run with `pnpm test`: success is told from failure, never from the value.
import assert from "node:assert/strict";
import { test } from "node:test";
import { succeeded, valueOr } from "../src/lib/outcome.ts";

test("a command without a result succeeded although it answers null", async () => {
  // How `AppResult<()>` arrives. Read as a failure, it kept a removed folder
  // on screen and the remove dialog of a game open.
  assert.equal(await succeeded(async () => null, assert.fail), true);
  assert.equal(await succeeded(async () => undefined, assert.fail), true);
});

test("a failure is reported once and told apart", async () => {
  const seen = [];
  const boom = new Error("disk");
  assert.equal(await succeeded(() => Promise.reject(boom), (e) => seen.push(e)), false);
  assert.equal(await valueOr(() => Promise.reject(boom), (e) => seen.push(e)), null);
  assert.deepEqual(seen, [boom, boom]);
});

test("a result comes back as it is, an empty list included", async () => {
  assert.deepEqual(await valueOr(async () => [], assert.fail), []);
  assert.deepEqual(await valueOr(async () => ({ id: 1 }), assert.fail), { id: 1 });
});
