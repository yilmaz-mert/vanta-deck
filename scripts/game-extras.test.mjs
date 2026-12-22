// Run with `pnpm test`: the game page's technical badges, launch/notes form and viewer rules.
import assert from "node:assert/strict";
import { test } from "node:test";
import { afterSave, readDraft, unsaved, withDraft } from "../src/app/extras-draft.ts";
import { step, techBadges } from "../src/features/library/game-extras.ts";
import { en } from "../src/i18n/en/index.ts";
import { tr } from "../src/i18n/tr/index.ts";
import { describeError, readErrorCode } from "../src/lib/error-text.ts";

test("only what the wiki knows becomes a badge", () => {
  assert.deepEqual(techBadges({ ultrawide: "hackable", highFps: "true", hdr: "false", controller: "partial" }), [
    { feature: "ultrawide", state: "patch" },
    { feature: "highFps", state: "supported" },
    { feature: "hdr", state: "unsupported" },
    { feature: "controller", state: "partial" },
  ]);
  assert.deepEqual(techBadges({ ultrawide: "unknown", highFps: "unknown", hdr: "unknown", controller: "full" }), [
    { feature: "controller", state: "supported" },
  ]);
});

test("every badge state and screenshot source has a text in both languages", () => {
  for (const m of [tr, en]) {
    for (const state of ["supported", "partial", "patch", "unsupported"]) assert.ok(m.library.tech.states[state]);
    for (const source of ["steam", "nvidia", "amd", "gameBar"]) assert.ok(m.library.shots.sources[source]);
  }
});

test("an untouched form follows the stored values and has nothing to save", () => {
  const stored = { launchArgs: "-dx11", notes: "a" };
  assert.deepEqual(readDraft({ launchArgs: null, notes: null }, stored), { ...stored, dirty: false });
  assert.equal(readDraft({ launchArgs: " -dx11 ", notes: null }, stored).dirty, false);
  assert.equal(readDraft({ launchArgs: "", notes: null }, stored).dirty, true, "clearing is a change");
  assert.equal(readDraft({ launchArgs: null, notes: "a\n" }, stored).dirty, true);
});

test("a draft waits for its own game until it is saved", () => {
  let drafts = withDraft({}, "a", { launchArgs: null, notes: "x" });
  drafts = withDraft(drafts, "b", { launchArgs: "-dx12", notes: null });
  assert.deepEqual(drafts.a, { launchArgs: null, notes: "x" }, "another game's page leaves it alone");
  drafts = withDraft(drafts, "a", { launchArgs: null, notes: null });
  assert.deepEqual(drafts, { b: { launchArgs: "-dx12", notes: null } }, "nothing typed, nothing kept");
});

test("a note saves itself, the launch arguments wait for the button", () => {
  const stored = { launchArgs: "", notes: "a" };
  assert.deepEqual(unsaved({ launchArgs: "-dx12", notes: "ab" }, stored), { launchArgs: "-dx12", notes: "ab" });
  assert.deepEqual(unsaved({ launchArgs: " ", notes: "a" }, stored), { launchArgs: null, notes: null }, "typed back to what is stored");
  assert.equal(unsaved({ launchArgs: null, notes: "" }, stored).notes, "", "clearing is a change");
  assert.deepEqual(afterSave({ launchArgs: "-dx12", notes: "ab" }, { launchArgs: null, notes: "ab" }), { launchArgs: "-dx12", notes: null });
});

test("text typed while saving is kept", () => {
  const sent = { launchArgs: "-dx12", notes: "a" };
  assert.deepEqual(afterSave({ launchArgs: "-dx12", notes: "ab" }, sent), { launchArgs: null, notes: "ab" });
});

test("the viewer wraps around", () => {
  assert.equal(step(0, -1, 3), 2);
  assert.equal(step(2, 1, 3), 0);
  assert.equal(step(0, 1, 0), 0);
});

test("refused arguments and notes are worded in both languages", () => {
  const refusal = (code, params = {}) => readErrorCode({ kind: "invalidInput", message: "x", code, params });
  assert.equal(describeError("x", refusal("launchArgs.unclosedQuote"), tr), "Başlatma argümanlarında kapanmamış tırnak var");
  assert.equal(describeError("x", refusal("launchArgs.unclosedQuote"), en), "A quote in the launch arguments is never closed");
  for (const m of [tr, en]) {
    assert.notEqual(describeError("x", refusal("launchArgs.control"), m), "x");
    assert.match(describeError("x", refusal("launchArgs.tooLong", { max: 2000 }), m), /2000/);
    assert.match(describeError("x", refusal("notes.tooLong", { max: 10000 }), m), /10000/);
  }
});
