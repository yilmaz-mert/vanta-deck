// Run with `pnpm test`: how a "Kur ve unut" chain looks on its card (Step 16.17).
import assert from "node:assert/strict";
import { test } from "node:test";
import { chainNotice, chainNotices } from "../src/lib/auto-install-notice.ts";
import {
  chainActions,
  chainSentence,
  chainSteps,
  chainTone,
  doneParts,
  isChainBusy,
  planEffects,
} from "../src/features/torrent/auto-install-view.ts";

const view = (patch = {}) => ({
  stage: "queued",
  stop: null,
  target: "D:\\Games\\Balatro",
  setupBytes: 88_000_000,
  wipeSetup: true,
  sleepAfter: false,
  waitingFor: null,
  problems: null,
  library: null,
  gameId: null,
  wiped: false,
  unchecked: false,
  ...patch,
});

const strip = (patch) => chainSteps(view(patch)).map((s) => `${s.key}:${s.state}`);

test("a plan says that it deletes the setup files and puts the PC to sleep", () => {
  assert.deepEqual(planEffects({ wipeSetup: true, sleepAfter: true }), ["wipe", "sleep"]);
  assert.deepEqual(planEffects({ wipeSetup: true, sleepAfter: false }), ["wipe"]);
  assert.deepEqual(planEffects({ wipeSetup: false, sleepAfter: false }), []);
});

test("the strip: Temizle only when wiping, Uyut only when sleeping", () => {
  assert.deepEqual(chainSteps(view()).map((s) => s.key), ["install", "verify", "library", "clean"]);
  assert.deepEqual(chainSteps(view({ wipeSetup: false })).map((s) => s.key), ["install", "verify", "library"]);
  assert.deepEqual(chainSteps(view({ sleepAfter: true })).map((s) => s.key), ["install", "verify", "library", "clean", "sleep"]);
});

test("waiting stages leave every step waiting", () => {
  for (const stage of ["queued", "waitingGame", "permission", "needsWizard"]) {
    assert.deepEqual(strip({ stage }), ["install:wait", "verify:wait", "library:wait", "clean:wait"], stage);
  }
});

test("a running step is 'now', the ones before it done", () => {
  assert.deepEqual(strip({ stage: "installing" }), ["install:now", "verify:wait", "library:wait", "clean:wait"]);
  assert.deepEqual(strip({ stage: "verifying" }), ["install:done", "verify:now", "library:wait", "clean:wait"]);
  assert.deepEqual(strip({ stage: "library" }), ["install:done", "verify:done", "library:now", "clean:wait"]);
  assert.deepEqual(strip({ stage: "cleaning" }), ["install:done", "verify:done", "library:done", "clean:now"]);
});

test("done: every step done, sleep still ahead", () => {
  assert.deepEqual(strip({ stage: "done" }), ["install:done", "verify:done", "library:done", "clean:done"]);
  assert.deepEqual(strip({ stage: "done", wipeSetup: false, sleepAfter: true }), ["install:done", "verify:done", "library:done", "sleep:wait"]);
});

test("a stop marks the step it stopped on", () => {
  assert.deepEqual(strip({ stage: "stopped", stop: "permissionDenied" }), ["install:stop", "verify:wait", "library:wait", "clean:wait"]);
  assert.deepEqual(strip({ stage: "stopped", stop: "installFailed" }), ["install:stop", "verify:wait", "library:wait", "clean:wait"]);
  assert.deepEqual(strip({ stage: "stopped", stop: "verifyFailed" }), ["install:done", "verify:stop", "library:wait", "clean:wait"]);
});

test("cancel only where Rust takes it", () => {
  const cancellable = ["queued", "waitingGame", "needsWizard", "stopped"];
  for (const stage of ["queued", "waitingGame", "permission", "installing", "verifying", "library", "cleaning", "done", "needsWizard", "stopped"]) {
    const stop = stage === "stopped" ? "installFailed" : null;
    assert.equal(chainActions(view({ stage, stop })).includes("cancel"), cancellable.includes(stage), stage);
  }
});

test("the way on: Kur for the wizard and failed installs, Ayrıntı for a failed check", () => {
  assert.deepEqual(chainActions(view({ stage: "needsWizard" })), ["cancel", "install"]);
  assert.deepEqual(chainActions(view({ stage: "stopped", stop: "permissionDenied" })), ["cancel", "install"]);
  assert.deepEqual(chainActions(view({ stage: "stopped", stop: "installFailed" })), ["cancel", "install"]);
  assert.deepEqual(chainActions(view({ stage: "stopped", stop: "verifyFailed" })), ["cancel", "details"]);
  assert.deepEqual(chainActions(view({ stage: "installing" })), ["watch"]);
  assert.deepEqual(chainActions(view({ stage: "permission" })), []);
});

test("done: go to the game, or let the user pick the library entry", () => {
  assert.deepEqual(chainActions(view({ stage: "done", library: "added", gameId: "g1" })), ["openGame"]);
  assert.deepEqual(chainActions(view({ stage: "done", library: "already", gameId: "g1" })), ["openGame"]);
  assert.deepEqual(chainActions(view({ stage: "done", library: "pick" })), ["addToLibrary"]);
  assert.deepEqual(chainActions(view({ stage: "done" })), []);
});

test("only a stopped chain is a warning; the wizard case is not", () => {
  assert.equal(chainTone(view({ stage: "needsWizard" })), "neutral");
  assert.equal(chainTone(view({ stage: "waitingGame" })), "neutral");
  assert.equal(chainTone(view({ stage: "stopped", stop: "verifyFailed" })), "warning");
});

test("sentences follow the stage, a stop names its reason", () => {
  assert.equal(chainSentence(view({ stage: "waitingGame" })), "waitingGame");
  assert.equal(chainSentence(view({ stage: "stopped", stop: "verifyFailed" })), "verifyFailed");
  assert.equal(chainSentence(view({ stage: "stopped", stop: null })), "installFailed");
  assert.equal(chainSentence(view({ stage: "stopped", stop: "noSpace" })), "noSpace");
  assert.deepEqual(doneParts(view({ library: "added", wiped: true })), ["added", "wiped"]);
  assert.deepEqual(doneParts(view({ library: "pick", wiped: false })), ["pick"]);
  assert.deepEqual(doneParts(view()), []);
  assert.deepEqual(doneParts(view({ library: "added", unchecked: true })), ["added", "unchecked"], "says why the setup files stayed");
  assert.deepEqual(doneParts(view({ library: "added", unchecked: true, wipeSetup: false })), ["added"], "they were to stay");
});

test("busy stages show a loader", () => {
  assert.deepEqual(
    ["queued", "permission", "installing", "verifying", "library", "cleaning", "done"].filter(isChainBusy),
    ["installing", "verifying", "library", "cleaning"],
  );
});

test("a notice once, when the chain ends, stops or needs the wizard", () => {
  assert.equal(chainNotice(view({ stage: "cleaning" }), view({ stage: "done" })), "done");
  assert.equal(chainNotice(view({ stage: "done" }), view({ stage: "done" })), null);
  assert.equal(chainNotice(view({ stage: "installing" }), view({ stage: "stopped", stop: "installFailed" })), "stopped");
  assert.equal(chainNotice(view({ stage: "stopped", stop: "installFailed" }), view({ stage: "stopped", stop: "installFailed" })), null);
  assert.equal(chainNotice(undefined, view({ stage: "needsWizard" })), "needsWizard");
  assert.equal(chainNotice(view({ stage: "queued" }), view({ stage: "installing" })), null);
  assert.equal(chainNotice(view({ stage: "done" }), null), null);
});

test("the first list after start announces nothing", () => {
  const items = [{ id: 1, autoInstall: view({ stage: "done" }) }];
  assert.deepEqual(chainNotices(null, items), []);
  assert.deepEqual(
    chainNotices([{ id: 1, autoInstall: view({ stage: "cleaning" }) }, { id: 2, autoInstall: null }], [...items, { id: 2, autoInstall: null }]).map((n) => [n.item.id, n.notice]),
    [[1, "done"]],
  );
});
