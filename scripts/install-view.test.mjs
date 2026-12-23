// Run with `pnpm test`: what the install window shows.
import assert from "node:assert/strict";
import { test } from "node:test";
import { canCleanPartial, canInstallAgain, exeChoices, isSettling, samePath, shownRatio, stepsOf, viewOf, wayOnFrom } from "../src/features/torrent/install-view.ts";

const run = (over = {}) => ({
  phase: "completed",
  engine: "arc",
  planned: false,
  library: "added",
  report: null,
  setupFate: null,
  interrupted: false,
  dismissed: false,
  exitCode: 0,
  writtenBytes: 10,
  ...over,
});
const chain = (stage, over = {}) => ({ stage, stop: null, library: null, wipeSetup: false, ...over });
const kind = (...args) => {
  const v = viewOf(...args);
  return v.why ?? v.step ?? v.kind;
};

test("nothing has run yet: the first page", () => {
  assert.equal(kind(null, null, null), "setup");
});

test("a run started here: install, library, check, ready", () => {
  assert.equal(kind(null, run({ phase: "running", library: null }), null), "install");
  assert.equal(kind(null, run({ phase: "running", engine: "wizard", library: null }), null), "ownOpen");
  assert.equal(kind(null, run({ library: null }), null), "library");
  assert.equal(kind(null, run({ library: "pick", setupFate: "waiting" }), null), "pick", "asked before the check");
  assert.equal(kind(null, run({ setupFate: "checking" }), "g"), "verify");
  assert.equal(kind(null, run({ setupFate: "deleted" }), "g"), "ready");
  assert.equal(kind(null, run(), "g"), "ready");
  assert.equal(kind(null, run({ library: "pick" }), "g"), "ready", "added in the meantime");
  assert.equal(kind(null, run(), null), "pick", "removed from the library since");
  assert.equal(kind(null, run(), undefined), "ready", "the library is not read yet: what the run found holds");
});

test("a chain is followed by its own stage", () => {
  for (const stage of ["queued", "waitingGame", "permission"]) assert.equal(kind(chain(stage), null, null), "wait");
  assert.equal(kind(chain("permission"), run({ phase: "running" }), null), "install", "the run is the newer news");
  assert.equal(kind(chain("verifying"), run({ planned: true, library: null }), null), "verify");
  assert.equal(kind(chain("library"), null, null), "library");
  assert.equal(kind(chain("cleaning"), null, "g"), "clean");
  assert.equal(kind(chain("done", { library: "pick" }), null, null), "pick");
  assert.equal(kind(chain("done", { library: "added" }), null, undefined), "ready");
  assert.equal(kind(chain("needsWizard"), null, null), "setup");
});

test("a stopped chain says why, or shows the page where it can be put right", () => {
  const stopped = (stop, r = null) => kind(chain("stopped", { stop }), r, null);
  assert.equal(stopped("permissionDenied"), "denied");
  assert.equal(stopped("verifyFailed"), "damaged");
  assert.equal(stopped("installFailed"), "interrupted");
  assert.equal(stopped("installFailed", run({ phase: "failed" })), "engine");
  assert.equal(stopped("installFailed", run({ phase: "cancelled" })), "cancelled");
  assert.equal(stopped("noSpace"), "setup");
  assert.equal(stopped("notEmpty"), "setup");
});

test("each bad end of a run has one reason", () => {
  assert.equal(kind(null, run({ phase: "failed" }), null), "engine");
  assert.equal(kind(null, run({ phase: "failed", engine: "wizard" }), null), "own");
  assert.equal(kind(null, run({ phase: "failed", interrupted: true }), null), "interrupted");
  assert.equal(kind(null, run({ phase: "uncertain", engine: "wizard" }), null), "unsure");
  assert.equal(kind(null, run({ phase: "uncertain", engine: "wizard", dismissed: true }), null), "dismissed");
  assert.equal(kind(null, run({ setupFate: "damaged" }), "g"), "damaged");
});

test("only the steps that this install has", () => {
  assert.deepEqual(stepsOf({ wipeSetup: true }, null), ["install", "verify", "library", "clean"]);
  assert.deepEqual(stepsOf({ wipeSetup: false }, null), ["install", "verify", "library"]);
  assert.deepEqual(stepsOf(null, { setupFate: null }), ["install", "library"]);
  assert.deepEqual(stepsOf(null, { setupFate: "waiting" }), ["install", "library", "verify", "clean"]);
});

test("the percentage never says 100 before the end and never goes back", () => {
  assert.equal(shownRatio("install", null), null);
  assert.equal(shownRatio("install", 42), 0.42);
  assert.equal(shownRatio("install", 100), 0.99);
  for (const step of ["verify", "library", "clean"]) assert.equal(shownRatio(step, 100), 0.99);
});

test("one main button for each reason; nothing written means nothing to add", () => {
  assert.equal(wayOnFrom("denied", true), "allow");
  assert.equal(wayOnFrom("engine", false), "own");
  assert.equal(wayOnFrom("elsewhere", true), "show");
  assert.equal(wayOnFrom("unsure", false), "add");
  assert.equal(wayOnFrom("unsure", true), "again");
  for (const why of ["damaged", "own", "cancelled", "interrupted"]) assert.equal(wayOnFrom(why, false), "again");
});

test("nothing new starts while the library is asked or the game checked", () => {
  assert.equal(isSettling(run({ library: null })), true);
  assert.equal(isSettling(run({ setupFate: "checking" })), true);
  assert.equal(isSettling(run({ setupFate: "deleted" })), false);
  assert.equal(isSettling(run({ planned: true, library: null })), false, "its chain sees to it");
  assert.equal(isSettling(null), false);
});

test("an unfinished install can be deleted once nothing runs", () => {
  assert.equal(canCleanPartial({ partialCleanable: true, phase: "cancelled" }), true);
  assert.equal(canCleanPartial({ partialCleanable: true, phase: "running" }), false);
  assert.equal(canCleanPartial({ partialCleanable: false, phase: "failed" }), false);
  assert.equal(canCleanPartial(null), false);
});

test("the best guesses over every folder found, four at most", () => {
  const option = (relative, score) => ({ path: `D:\\G\\${relative}`, relative, sizeBytes: 1, score });
  const found = exeChoices([
    { installDir: "D:\\G", exeOptions: [option("a.exe", 5), option("b.exe", 9), option("c.exe", 1)] },
    { installDir: "D:\\G\\Bonus", exeOptions: [option("d.exe", 7), option("e.exe", 3)] },
  ]);
  assert.deepEqual(found.map((c) => c.relative), ["b.exe", "d.exe", "a.exe", "e.exe"]);
  assert.equal(found[1].installDir, "D:\\G\\Bonus");
  assert.ok(samePath("D:/G/A.exe", "d:\\g\\a.EXE"));
});

test("a game is installed again only from files that are there and hold nothing else", () => {
  const item = (over = {}) => ({ present: true, setups: [{}], inPlace: false, holdsGame: false, installed: { folder: "D:\\G" }, autoInstall: null, ...over });
  assert.equal(canInstallAgain(item()), true);
  assert.equal(canInstallAgain(item({ autoInstall: chain("done") })), true);
  for (const over of [{ present: false }, { setups: [] }, { inPlace: true }, { holdsGame: true }, { installed: null }, { autoInstall: chain("queued") }]) assert.equal(canInstallAgain(item(over)), false);
});
