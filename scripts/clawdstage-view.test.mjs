// Run with `pnpm test`: what the ClawdStage section shows.
import assert from "node:assert/strict";
import { test } from "node:test";
import { changesByItself, connectionOf, elapsed, idleChoices, projectRows, reportChoices, statusOf, updateOf, validApplicationId, whyNoCard } from "../src/features/clawdstage/clawdstage-view.ts";

const OFF = { installed: true, version: "0.0.5", update: null, updating: null, phase: "off", problem: null, enabled: false, agreed: false, pauseInGames: true, pausedByUser: false, pausedByGame: false, hooksMayRemain: false, live: null };
const LIVE = { paused: false, card: null, hooksAgreed: false, hooksInstalled: false };

test("the state says whether it runs, rests or needs the user", () => {
  assert.deepEqual(statusOf(OFF), { status: "off", tone: "idle" });
  assert.deepEqual(statusOf({ ...OFF, phase: "running" }), { status: "running", tone: "ok" });
  assert.deepEqual(statusOf({ ...OFF, phase: "running", live: { ...LIVE, paused: true } }), { status: "paused", tone: "idle" });
  assert.deepEqual(statusOf({ ...OFF, phase: "running", pausedByGame: true, live: LIVE }), { status: "running", tone: "ok" }, "not paused before ClawdStage says so");
  // A game that runs while it is off does not pause anything.
  assert.deepEqual(statusOf({ ...OFF, pausedByGame: true }), { status: "off", tone: "idle" });
  assert.deepEqual(statusOf({ ...OFF, phase: "failed" }), { status: "failed", tone: "error" });
});

test("a newer version keeps its number until it is in place", () => {
  assert.equal(updateOf(OFF, false), null);
  const offered = { ...OFF, enabled: true, update: { version: "0.0.6", needsApp: false } };
  assert.deepEqual(updateOf(offered, false), { version: "0.0.6", doing: "offered" });
  assert.deepEqual(updateOf(offered, true), { version: "0.0.6", doing: "running" });
  // Its files are there, it is being started.
  assert.deepEqual(updateOf({ ...OFF, enabled: true, version: "0.0.6", updating: "0.0.6" }, true), { version: "0.0.6", doing: "running" });
  assert.deepEqual(updateOf({ ...offered, updating: "0.0.6" }, false), { version: "0.0.6", doing: "running" }, "begun before this window was opened");
  assert.equal(updateOf({ ...OFF, updating: "0.0.6" }, true), null, "switched off meanwhile");
  assert.deepEqual(updateOf({ ...OFF, enabled: true, update: { version: "0.1.0", needsApp: true } }, false), { version: "0.1.0", doing: "needsApp" });
});

test("without a card the preview says why", () => {
  const running = { ...OFF, phase: "running", live: LIVE };
  assert.equal(whyNoCard(OFF), "off");
  assert.equal(whyNoCard({ ...running, live: null }), "noAnswer");
  assert.equal(whyNoCard(running), "notConnected", "without the yes none will come");
  assert.equal(whyNoCard({ ...running, live: { ...LIVE, hooksAgreed: true } }), "noCard");
  assert.equal(whyNoCard({ ...running, live: { ...LIVE, card: {} } }), null);
  const paused = { ...running, live: { ...LIVE, card: {}, paused: true } };
  assert.equal(whyNoCard({ ...paused, pausedByUser: true }), "pausedByUser");
  assert.equal(whyNoCard({ ...paused, pausedByUser: true, pausedByGame: true }), "pausedByGame");
});

test("the connection is what ClawdStage says while it answers", () => {
  const running = { ...OFF, agreed: true, phase: "running", live: { ...LIVE, hooksAgreed: true, hooksInstalled: true } };
  assert.deepEqual(connectionOf(running), { said: "connected", connected: true });
  assert.deepEqual(connectionOf({ ...running, live: { ...LIVE, hooksAgreed: true } }), { said: "notThere", connected: true });
  assert.deepEqual(connectionOf({ ...running, live: LIVE }), { said: "notAgreed", connected: false }, "it lost the yes: connecting asks again");
  assert.deepEqual(connectionOf({ ...running, live: { ...LIVE, hooksInstalled: true } }), { said: "hooksLeft", connected: true }, "taken back, but they are still there");
  assert.deepEqual(connectionOf({ ...running, live: null }), { said: "noAnswer", connected: true });
  assert.deepEqual(connectionOf({ ...OFF, agreed: true }), { said: "whileOff", connected: true });
  assert.deepEqual(connectionOf(OFF), { said: "notAgreed", connected: false });
});

test("switched off, nothing is asked again and again", () => {
  assert.equal(changesByItself(OFF), false);
  assert.equal(changesByItself({ ...OFF, phase: "failed" }), false);
  assert.equal(changesByItself({ ...OFF, phase: "stopping" }), true);
  assert.equal(changesByItself({ ...OFF, enabled: true }), true, "it may be started again by itself");
});

test("the time on the card", () => {
  assert.equal(elapsed(1000, 188_000), "3:07");
  assert.equal(elapsed(0, 3_729_000), "1:02:09");
  assert.equal(elapsed(5000, 1000), "0:00", "a clock that is a little off");
});

test("a time set elsewhere is one of the choices", () => {
  assert.deepEqual(reportChoices(20), [10, 20, 60, 120]);
  assert.deepEqual(reportChoices(45), [10, 20, 45, 60, 120]);
  assert.deepEqual(idleChoices(0), [0, 5, 30]);
  assert.deepEqual(idleChoices(30), [0, 5, 30], "the way back to 0 stays");
  assert.deepEqual(idleChoices(12), [0, 5, 12, 30]);
});

test("a hidden project is there once, as the entry that shows it again", () => {
  const live = {
    projects: [
      { path: "C:\\a", name: "a", hidden: false },
      { path: "C:\\work\\client", name: "client", hidden: true },
    ],
    hidden: ["C:\\work", "old"],
  };
  assert.deepEqual(projectRows(live).map((row) => (row.kind === "seen" ? `hide ${row.project.path}` : `show ${row.entry}`)), ["hide C:\\a", "show C:\\work", "show old"]);
});

test("a Discord application id", () => {
  for (const good of ["", " ", "12345678901234567", " 12345678901234567890 "]) assert.ok(validApplicationId(good), good);
  for (const bad of ["1", "1234567890123456", "123456789012345678901", "abc"]) assert.ok(!validApplicationId(bad), bad);
});
