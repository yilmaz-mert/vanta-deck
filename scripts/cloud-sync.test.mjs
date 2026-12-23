// Run with `pnpm test`: what a cloud-save phase means and which jobs on screen are over.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";
import { isActivePhase, isCancellablePhase, isSyncPhase, versionsPlace, withoutLostJobs } from "../src/lib/cloud-sync.ts";

const job = (gameId, phase) => ({ gameId, title: gameId.toUpperCase(), phase, progress: null, message: null });
const status = (activeJobs = [], waitingJobs = []) => ({ activeJobs, waitingJobs });

test("every phase Rust can send is understood, a cancelled one too", () => {
  const rust = readFileSync(new URL("../src-tauri/src/modules/cloud_save/model.rs", import.meta.url), "utf8");
  const body = /pub enum SyncPhase \{([^}]*)\}/.exec(rust)?.[1] ?? "";
  const phases = body
    .split("\n")
    .map((line) => /^\s*([A-Z]\w*),/.exec(line)?.[1])
    .filter((name) => name !== undefined)
    .map((name) => name[0].toLowerCase() + name.slice(1));
  assert.ok(phases.includes("cancelled") && phases.length >= 11, phases.join());
  assert.deepEqual(phases.filter((phase) => !isSyncPhase(phase)), []);
  assert.ok(!isSyncPhase("toString") && !isSyncPhase(3) && !isSyncPhase("gone"));
});

test("a cancelled backup is over; a restore is at work but cannot be stopped", () => {
  assert.ok(!isActivePhase("cancelled") && !isCancellablePhase("cancelled"));
  assert.ok(isActivePhase("restoring") && !isCancellablePhase("restoring"));
  assert.ok(isActivePhase("queued") && isCancellablePhase("scanning"));
});

test("the versions open on the game page only for a game the library holds, while Drive is connected", () => {
  const games = [{ gameId: "hades", lastErrorFrom: null }];
  const unmatched = [{ gameId: "old" }];
  assert.deepEqual(versionsPlace("hades", { games, unmatched, connected: true }), { on: "game", id: "hades" });
  // Saves without a game, a game that left the library, and a list that was not read yet.
  assert.deepEqual(versionsPlace("gone", { games, unmatched, connected: true }), { on: "cloudSave", id: "gone" });
  assert.equal(versionsPlace("hades", { games: null, unmatched, connected: true }).on, "cloudSave");
  assert.equal(versionsPlace("hades", { games, unmatched, connected: false }).on, "cloudSave");
});

test("a cut-off restore of an unmatched backup leads to that backup until it is the game's own", () => {
  const cut = { connected: true, games: [{ gameId: "hades", lastErrorFrom: "old" }] };
  assert.deepEqual(versionsPlace("hades", { ...cut, unmatched: [{ gameId: "other" }, { gameId: "old" }] }), { on: "cloudSave", id: "old" });
  assert.deepEqual(versionsPlace("hades", { ...cut, unmatched: [{ gameId: "other" }] }), { on: "game", id: "hades" });
});

test("a job Rust no longer knows leaves the screen, a waiting one does not", () => {
  const jobs = { gone: job("gone", "scanning"), lost: job("lost", "queued"), waits: job("waits", "queued"), works: job("works", "uploading") };
  const left = withoutLostJobs(jobs, jobs, status(["works"], ["waits"]));
  assert.deepEqual(Object.keys(left), ["waits", "works"]);
});

test("what was heard after the question outranks the answer, and an outcome stays for its moment", () => {
  const asked = { a: job("a", "scanning") };
  const now = { a: job("a", "packing"), b: job("b", "queued"), c: job("c", "cancelled") };
  assert.equal(withoutLostJobs(now, asked, status()), now, "the same object: nothing is drawn again");
});
