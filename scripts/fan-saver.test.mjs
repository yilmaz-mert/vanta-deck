// Run with `pnpm test`: saving fans without waiting, and taking it back.
import assert from "node:assert/strict";
import { test } from "node:test";
import { createSaver, NOTHING_UNSAVED, remembered, takeBack, withChanges, withUnsaved } from "../src/features/hardware/fan-saver.ts";

const fixed = (duty) => ({ mode: { kind: "fixed", duty }, minDuty: 20 });
const profile = (fans = {}) => ({ id: "silent", name: "Sessiz", fans, others: fixed(30), curves: {} });
const duties = (changes) => Object.fromEntries(Object.entries(changes).map(([fan, s]) => [fan, s === null ? null : s.mode.duty]));

/** Rust, whose answers come when the test says so. */
function world() {
  const open = [];
  const seen = { sent: [], saved: 0, failed: [], unsaved: NOTHING_UNSAVED };
  const saver = createSaver({
    send: (job) => {
      seen.sent.push(job.what === "profile" ? job.profile : duties(job.changes));
      return new Promise((resolve, reject) => open.push({ resolve, reject }));
    },
    saved: () => seen.saved++,
    failed: (job) => seen.failed.push(job.what),
    show: (unsaved) => (seen.unsaved = unsaved),
  });
  const settle = async (how) => {
    open.shift()[how]({});
    await new Promise((resolve) => setImmediate(resolve));
  };
  return { saver, seen, answer: () => settle("resolve"), refuse: () => settle("reject") };
}

test("a change shows at once, and of those that come meanwhile only the newest is sent", async () => {
  const { saver, seen, answer } = world();
  saver.setFans("silent", { a: fixed(40) });
  for (const duty of [50, 60, 70]) saver.setFans("silent", { a: fixed(duty) });
  saver.setFans("silent", { b: null });
  assert.deepEqual(seen.sent, [{ a: 40 }], "one request at a time");
  assert.deepEqual(duties(seen.unsaved.changes.silent), { a: 70, b: null });
  await answer();
  assert.deepEqual(seen.sent, [{ a: 40 }, { a: 70, b: null }], "together, in one request");
  assert.deepEqual(duties(seen.unsaved.changes.silent), { a: 70, b: null }, "the first answer does not bring the old value back");
  await answer();
  assert.deepEqual([seen.saved, seen.unsaved], [2, NOTHING_UNSAVED]);
  saver.setFans("silent", {});
  assert.equal(seen.sent.length, 2, "nothing to say");
});

test("profiles picked in a row: only the last one is set, and fans keep their own profile", async () => {
  const { saver, seen, answer } = world();
  saver.setProfile("silent");
  saver.setProfile("gaming");
  saver.setFans("silent", { a: fixed(40) });
  saver.setProfile("max");
  saver.setFans("max", { a: fixed(90) });
  assert.equal(seen.unsaved.profile, "max");
  for (let i = 0; i < 4; i++) await answer();
  assert.deepEqual(seen.sent, ["silent", "max", { a: 40 }, { a: 90 }]);
  assert.deepEqual(seen.unsaved, NOTHING_UNSAVED);
});

test("what was refused disappears from the page and the rest goes on", async () => {
  const { saver, seen, answer, refuse } = world();
  saver.setFans("silent", { a: fixed(40) });
  saver.setFans("silent", { b: fixed(50) });
  await refuse();
  assert.deepEqual([seen.failed, seen.saved, duties(seen.unsaved.changes.silent)], [["fans"], 0, { b: 50 }]);
  await answer();
  assert.deepEqual([seen.saved, seen.unsaved], [1, NOTHING_UNSAVED]);
});

test("the page shows Rust's state with the newest wishes on it", () => {
  const state = { activeProfile: "balanced", heldProfile: "gaming", profiles: [profile({ a: fixed(40), b: fixed(50) })] };
  const shown = withUnsaved(state, { profile: null, changes: { silent: { a: null, c: fixed(60) } } });
  assert.deepEqual(shown.profiles[0].fans, { b: fixed(50), c: fixed(60) });
  assert.equal(shown.heldProfile, "gaming");
  assert.deepEqual(withUnsaved(state, { profile: "max", changes: {} }).heldProfile, null, "the user's pick ends the rule's");
  assert.deepEqual(state.profiles[0].fans, { a: fixed(40), b: fixed(50) });
});

test("a curve left for a fixed speed is kept before Rust says so", () => {
  const mine = { mode: { kind: "curve", points: [{ temp: 30, duty: 25 }, { temp: 70, duty: 90 }] }, minDuty: 20 };
  const left = withChanges(withChanges(profile({ a: mine }), { a: fixed(40) }), { a: fixed(50) });
  assert.deepEqual(left.curves, { a: mine.mode.points });
  assert.deepEqual([withChanges(left, { a: mine }).curves, withChanges(left, { a: null }).curves], [{}, {}]);
});

// ── Taking it back ────────────────────────────────────────────────────────

/** A profile and its history, changed like the page does it. */
function session(fans) {
  let [now, history, number] = [profile(fans), {}, 0];
  return {
    change: (changes) => {
      history = remembered(history, now, changes, ++number);
      now = withChanges(now, changes);
    },
    /** Refused by Rust: the page has the old value again, the history the step. */
    refused: (changes) => (history = remembered(history, now, changes, ++number)),
    back: (fan) => {
      const step = takeBack(history, now, fan);
      if (step === null) return null;
      history = step.history;
      now = withChanges(now, step.changes);
      return duties(step.changes);
    },
    now: () => duties(now.fans),
  };
}

test("one fan goes back step by step, down to the profile's own setting", () => {
  const s = session({});
  for (const duty of [40, 50, 40]) s.change({ a: fixed(duty) });
  s.refused({ a: fixed(90) });
  assert.deepEqual([s.back("a"), s.back("a"), s.back("a"), s.back("a")], [{ a: 50 }, { a: 40 }, { a: null }, null]);
  assert.equal(s.back("b"), null);
});

test("fans changed together go back together, except one that was changed again", () => {
  const s = session({ a: fixed(30), b: fixed(31), c: fixed(32) });
  s.change({ a: null, b: null, c: null });
  s.change({ c: fixed(70) });
  assert.deepEqual(s.back("a"), { a: 30, b: 31 }, "c's newest change is another one");
  assert.deepEqual(s.now(), { a: 30, b: 31, c: 70 });
  assert.deepEqual([s.back("c"), s.back("c")], [{ c: null }, { c: 32 }]);
});

test("only the last steps are kept", () => {
  const s = session({});
  for (let duty = 1; duty <= 60; duty++) s.change({ a: fixed(duty) });
  let steps = 0;
  while (s.back("a") !== null) steps++;
  assert.equal(steps, 20);
  assert.deepEqual(s.now(), { a: 40 });
});
