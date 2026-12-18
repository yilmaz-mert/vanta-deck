// Run with `pnpm test`: what the title bar and Settings say about an update.
import assert from "node:assert/strict";
import { test } from "node:test";
import { updateChip, updateLine } from "../src/features/update/update-view.ts";

const base = { current: "0.1.0", autoCheck: true, checking: false, checkedAt: null, checkFailed: false, phase: { state: "idle" } };
const at = (phase, more = {}) => ({ ...base, ...more, phase });

test("the title bar stays empty until there is something to do", () => {
  assert.deepEqual(updateChip(null), { kind: "none" });
  assert.deepEqual(updateChip(base), { kind: "none" });
  assert.deepEqual(updateChip(at({ state: "idle" }, { checking: true })), { kind: "none" }, "asking shows nothing");
  assert.deepEqual(updateChip(at({ state: "idle" }, { checkFailed: true })), { kind: "none" }, "offline shows nothing");
  assert.deepEqual(updateChip(at({ state: "available", version: "0.2.0" })), { kind: "available", version: "0.2.0" });
});

test("a download shows how far it is, when the size is known", () => {
  assert.deepEqual(updateChip(at({ state: "downloading", version: "0.2.0", done: 25, total: 100 })), {
    kind: "downloading",
    version: "0.2.0",
    share: 0.25,
  });
  assert.equal(updateChip(at({ state: "downloading", version: "0.2.0", done: 25, total: null })).share, null);
  assert.equal(updateChip(at({ state: "downloading", version: "0.2.0", done: 9, total: 0 })).share, null);
  assert.equal(updateChip(at({ state: "downloading", version: "0.2.0", done: 120, total: 100 })).share, 1);
});

test("waiting, installing and failing keep the version", () => {
  const waiting = [{ kind: "game", title: "Hades II" }];
  assert.deepEqual(updateChip(at({ state: "ready", version: "0.2.0", waiting })), { kind: "ready", version: "0.2.0", waiting });
  assert.deepEqual(updateChip(at({ state: "installing", version: "0.2.0" })), { kind: "installing", version: "0.2.0" });
  assert.deepEqual(updateChip(at({ state: "failed", version: "0.2.0", step: "signature" })), {
    kind: "failed",
    version: "0.2.0",
    signature: true,
  });
  assert.equal(updateChip(at({ state: "failed", version: "0.2.0", step: "download" })).signature, false);
});

test("Settings says where things stand", () => {
  assert.deepEqual(updateLine(base), { kind: "never" });
  assert.deepEqual(updateLine({ ...base, checkedAt: 1_800_000_000 }), { kind: "upToDate", at: 1_800_000_000 });
  assert.deepEqual(updateLine({ ...base, checkedAt: 1_800_000_000, checkFailed: true }), { kind: "unreachable" });
  assert.deepEqual(updateLine({ ...base, checking: true, checkFailed: true }), { kind: "checking" });
  assert.deepEqual(updateLine(at({ state: "available", version: "0.2.0" })), { kind: "offered", version: "0.2.0" });
});
