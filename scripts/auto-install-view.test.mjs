// Run with `pnpm test`: how a "Kur ve unut" chain looks on its card (Step 16.17).
import assert from "node:assert/strict";
import { test } from "node:test";
import { chainNotice, chainNotices, completedNews, holdsTheLine, retryOf, startsNow, wayOn } from "../src/lib/auto-install-notice.ts";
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

test("a plan says that it deletes the setup files, puts a shortcut on the desktop and puts the PC to sleep", () => {
  assert.deepEqual(planEffects({ wipeSetup: true, sleepAfter: true, shortcut: true }), ["wipe", "shortcut", "sleep"]);
  assert.deepEqual(planEffects({ wipeSetup: true, sleepAfter: false, shortcut: false }), ["wipe"]);
  assert.deepEqual(planEffects({ wipeSetup: false, sleepAfter: false, shortcut: false }), []);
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
  assert.deepEqual(chainActions(view({ stage: "stopped", stop: "notEmpty" })), ["cancel", "install"]);
  assert.deepEqual(chainActions(view({ stage: "stopped", stop: "noTarget" })), ["cancel", "install"]);
  assert.deepEqual(chainActions(view({ stage: "stopped", stop: "installFailed" })), ["cancel", "install"]);
  assert.deepEqual(chainActions(view({ stage: "stopped", stop: "verifyFailed" })), ["cancel", "details"]);
  assert.deepEqual(chainActions(view({ stage: "installing" })), ["watch"]);
  assert.deepEqual(chainActions(view({ stage: "permission" })), []);
});

test("a missed permission and a full drive go on with the same chain", () => {
  assert.deepEqual(chainActions(view({ stage: "stopped", stop: "permissionDenied" })), ["cancel", "allow"]);
  assert.deepEqual(chainActions(view({ stage: "stopped", stop: "noSpace" })), ["cancel", "retry"]);
  for (const stop of [null, "installFailed", "verifyFailed", "noTarget", "notEmpty", "ownSetup", "missingFiles", "unsupported"]) assert.equal(retryOf(stop), null, String(stop));
});

test("without the download's files the card says so, and names or shows no button that needs them", () => {
  const waiting = ["ownSetup", "missingFiles", "unsupported"].map((stop) => view({ stage: "needsWizard", stop }));
  const stopped = [null, "permissionDenied", "noSpace", "installFailed", "verifyFailed", "noTarget", "notEmpty"].map((stop) => view({ stage: "stopped", stop }));
  for (const files of ["noFolder", "noSetup"]) {
    for (const chain of [...waiting, ...stopped]) {
      assert.deepEqual(chainActions(chain, files), ["cancel"], `${chain.stop} ${files}`);
      assert.equal(chainSentence(chain, files), files, String(chain.stop));
      assert.equal(chainTone(chain, files), "warning", String(chain.stop));
    }
    // The setup files may be meant to be gone, or a step still looks at them itself.
    for (const stage of ["queued", "installing", "done"]) {
      assert.equal(chainSentence(view({ stage }), files), stage);
      assert.equal(chainTone(view({ stage }), files), "neutral");
    }
  }
});

test("done: go to the game, or let the user pick the library entry", () => {
  assert.deepEqual(chainActions(view({ stage: "done", library: "added", gameId: "g1" })), ["openGame"]);
  assert.deepEqual(chainActions(view({ stage: "done", library: "already", gameId: "g1" })), ["openGame"]);
  assert.deepEqual(chainActions(view({ stage: "done", library: "pick" })), ["addToLibrary"]);
  assert.deepEqual(chainActions(view({ stage: "done" })), []);
});

test("done: the library as it is now counts, not as it answered then", () => {
  const added = view({ stage: "done", library: "added", gameId: "g1" });
  const pick = view({ stage: "done", library: "pick" });
  assert.deepEqual(chainActions(pick, "ok", "g2"), ["openGame"], "added by the user since");
  assert.deepEqual(doneParts(pick, "g2"), ["added"]);
  assert.deepEqual(chainActions(added, "ok", null), ["addToLibrary"], "taken out since");
  assert.deepEqual(doneParts(added, null), [], "nothing is unclear about which file starts it");
  assert.deepEqual(doneParts(pick, null), ["pick"]);
  assert.deepEqual(doneParts(view({ stage: "done" }), null), ["pick"]);
  assert.deepEqual(chainActions(view({ stage: "done" }), "ok", null), ["addToLibrary"], "it never answered");
  assert.deepEqual(chainActions(added, "ok", undefined), ["openGame"], "the library is not read yet");
  assert.deepEqual(doneParts(view({ library: "already", gameId: "g1" }), "g1"), ["already"]);
  assert.deepEqual(chainActions(view({ stage: "queued" }), "ok", "g1"), ["cancel"]);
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
  assert.equal(chainSentence(view({ stage: "stopped", stop: "notEmpty" })), "notEmpty");
  for (const stop of ["ownSetup", "missingFiles", "unsupported"]) assert.equal(chainSentence(view({ stage: "needsWizard", stop })), stop);
  assert.equal(chainSentence(view({ stage: "needsWizard" })), "unsupported", "a plan of an older version did not say");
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

const update = (patch) => ({ items: [], justFinished: [], plansDropped: [], ...patch });

test("a finished download is told once, by what comes next", () => {
  const items = [
    { id: 1, autoInstall: null },
    { id: 2, autoInstall: view() },
    { id: 3, autoInstall: view({ stage: "needsWizard", stop: "ownSetup" }) },
    { id: 4, autoInstall: null },
  ];
  const justFinished = [
    { id: 1, name: "Plain", after: "user" },
    { id: 2, name: "Repack", after: "install" },
    { id: 3, name: "Gog", after: "ownSetup" },
    { id: 4, name: "Rar", after: "archive" },
  ];
  const expected = [
    { kind: "finished", id: 1, name: "Plain", planned: false },
    { kind: "finished", id: 2, name: "Repack", planned: true },
    { kind: "dropped", name: "Rar", why: "archive" },
    { kind: "chain", item: items[2], notice: "needsWizard" },
  ];
  assert.deepEqual(completedNews([], update({ items, justFinished })), expected);
  assert.deepEqual(completedNews(null, update({ items, justFinished })), expected, "also the first thing heard after the window slept");
  assert.deepEqual(completedNews(items, update({ items })), [], "the same list again says nothing");
});

test("a finished download's notice opens its window only while there is something to install or to place", () => {
  const item = (patch) => ({ present: true, inPlace: false, holdsGame: false, installed: null, autoInstall: null, setups: [{}], kind: "repack", ...patch });
  assert.equal(wayOn(item()), "install");
  assert.equal(wayOn(item({ kind: "ready", setups: [] })), "place");
  for (const kind of ["archive", "unknown"]) assert.equal(wayOn(item({ kind, setups: [] })), "look");
  const since = [{ present: false }, { installed: { at: 1, folder: "D:\\Games\\X" } }, { autoInstall: view() }, { inPlace: true }, { holdsGame: true }];
  for (const patch of since) {
    assert.equal(wayOn(item(patch)), "look", JSON.stringify(patch));
    assert.equal(wayOn(item({ kind: "ready", setups: [], ...patch })), "look", JSON.stringify(patch));
  }
});

test("a planned install is said to start now only when nothing is ahead of it", () => {
  const items = (stage) => [{ id: 1, autoInstall: view({ stage: "queued" }) }, { id: 2, autoInstall: null }, { id: 3, autoInstall: view({ stage }) }];
  for (const over of ["done", "needsWizard", "stopped"]) assert.equal(startsNow(1, items(over), false), true, over);
  for (const ahead of ["queued", "waitingGame", "permission", "installing", "verifying", "library", "cleaning"]) assert.equal(startsNow(1, items(ahead), false), false, ahead);
  assert.equal(startsNow(1, items("done"), true), false, "a game is open, or an install runs");
});

test("an install holds the next one until its game is checked and the downloaded files are gone", () => {
  assert.equal(holdsTheLine({ phase: "running", setupFate: null }), true);
  for (const fate of ["waiting", "checking"]) assert.equal(holdsTheLine({ phase: "completed", setupFate: fate }), true, fate);
  for (const fate of [null, "deleted", "kept", "failed"]) assert.equal(holdsTheLine({ phase: "completed", setupFate: fate }), false, String(fate));
  assert.equal(holdsTheLine({ phase: "failed", setupFate: "waiting" }), false);
});

test("a plan let go at the start, and a chain that stopped, are told on their own", () => {
  const before = [{ id: 1, autoInstall: view({ stage: "permission" }) }, { id: 2, autoInstall: view({ stage: "permission" }) }];
  const items = [{ id: 1, autoInstall: null }, { id: 2, autoInstall: view({ stage: "stopped", stop: "permissionDenied" }) }];
  assert.deepEqual(completedNews(before, update({ items, plansDropped: [{ name: "Ready", why: "ready" }] })), [
    { kind: "dropped", name: "Ready", why: "ready" },
    { kind: "chain", item: items[1], notice: "stopped" },
  ]);
});
