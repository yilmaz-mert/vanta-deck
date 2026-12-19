// Run with `pnpm test`: the notice history behind the title bar's "3 bildirim" chip.
import assert from "node:assert/strict";
import { test } from "node:test";
import { HELD_LIMIT, HISTORY_LIMIT, hold, holds, remember, seenAll, seenOne, summarize, unseen } from "../src/app/notice-log.ts";

const notice = (id, tone = "info") => ({ id, tone, title: `n${id}` });

test("newest first, and the oldest falls off past the limit", () => {
  let history = [];
  for (let id = 1; id <= HISTORY_LIMIT + 5; id++) history = remember(history, notice(id), id * 1000);
  assert.equal(history.length, HISTORY_LIMIT);
  assert.equal(history[0].id, HISTORY_LIMIT + 5);
  assert.equal(history[0].at, (HISTORY_LIMIT + 5) * 1000);
  assert.equal(history.at(-1).id, 6);
  assert.ok(history.every((n) => !n.seen));
});

test("a notice on screen is not unseen yet; one that faded is", () => {
  const history = remember(remember([], notice(1), 1), notice(2, "error"), 2);
  assert.deepEqual(
    unseen(history, [{ id: 2 }]).map((n) => n.id),
    [1],
  );
  assert.deepEqual(
    unseen(history, []).map((n) => n.id),
    [2, 1],
  );
});

test("closing one by hand reads only that one", () => {
  const history = remember(remember([], notice(1), 1), notice(2), 2);
  const after = seenOne(history, 1);
  assert.deepEqual(
    unseen(after, []).map((n) => n.id),
    [2],
  );
  // A notice no longer in the history (or already read) changes nothing.
  assert.equal(seenOne(after, 1), after);
  assert.equal(seenOne(after, 99), after);
});

test("opening the list reads everything, and a second open changes nothing", () => {
  const history = remember(remember([], notice(1), 1), notice(2), 2);
  const read = seenAll(history);
  assert.equal(unseen(read, []).length, 0);
  assert.equal(seenAll(read), read);
});

test("while a game runs only background notices wait, and never an error", () => {
  assert.equal(holds({ tone: "success", kind: "download" }, true), true);
  assert.equal(holds({ tone: "info", kind: "rule" }, true), true);
  assert.equal(holds({ tone: "error", kind: "download" }, true), false);
  // Something the user did right now (no kind) is shown at once.
  assert.equal(holds({ tone: "success" }, true), false);
  assert.equal(holds({ tone: "success", kind: "download" }, false), false);
});

test("the summary groups by kind in a fixed order and counts each game once", () => {
  const groups = summarize([
    { kind: "rule", subject: "Quiet fans" },
    { kind: "download", subject: "Crusader Kings III" },
    { kind: "backup", subject: "Silksong" },
    { kind: "download", subject: "Disco Elysium" },
    { kind: "download", subject: "Disco Elysium" },
  ]);
  assert.deepEqual(groups, [
    { kind: "download", count: 2, subjects: ["Crusader Kings III", "Disco Elysium"] },
    { kind: "backup", count: 1, subjects: ["Silksong"] },
    { kind: "rule", count: 1, subjects: ["Quiet fans"] },
  ]);
});

test("more kinds than points: the last point counts the rest", () => {
  const groups = summarize([
    { kind: "download", subject: "A" },
    { kind: "install", subject: "B" },
    { kind: "backup", subject: "C" },
    { kind: "rule", subject: "D" },
    { kind: "rule", subject: "E" },
    { kind: "other" },
  ]);
  assert.equal(groups.length, 3);
  assert.deepEqual(groups.map((g) => g.kind), ["download", "install", "other"]);
  assert.equal(groups[2].count, 4);
  assert.deepEqual(groups[2].subjects, []);
  assert.deepEqual(summarize([]), []);
});

test("what waits stays bounded and sums up the same", () => {
  const notices = [
    { kind: "download", subject: "Disco Elysium" },
    { kind: "backup", subject: "Silksong" },
    { kind: "download", subject: "Disco Elysium" },
    { kind: "other" },
    { kind: "other" },
    { kind: "backup", subject: "Disco Elysium" },
  ];
  let held = [];
  for (const n of notices) held = hold(held, n);
  assert.equal(held.length, 5, "the same game under the same kind waits once");
  assert.deepEqual(summarize(held), summarize(notices));

  // A long quiet spell: one rule firing every few minutes for days.
  for (let i = 0; i < 10_000; i++) held = hold(held, { kind: "rule", subject: "Quiet fans" });
  assert.equal(held.length, 6);
  for (let i = 0; i < 10_000; i++) held = hold(held, { kind: "other" });
  assert.equal(held.length, HELD_LIMIT, "the oldest fall off");
  assert.deepEqual(held[0], { kind: "other", subject: undefined });
  assert.equal(hold([], { kind: "rule", subject: "A" }, 1).length, 1);
});
