// Run with `pnpm test`: the install dialog's pure rules.
import assert from "node:assert/strict";
import { test } from "node:test";
import {
  buildOptions,
  canCleanPartial,
  chooseEngine,
  DEFAULT_PRIORITY,
  defaultInstallRoot,
  endKind,
  fallbackReason,
  initialSelection,
  isMissing,
  isTight,
  joinPath,
  parentFolder,
  runButtons,
  toggleComponent,
  wizardStep,
} from "../src/features/torrent/install-options.ts";

const comp = (name, over = {}) => ({ name, description: "", defaultOn: true, archivePresent: true, base: false, exclusive: false, ...over });
const report = (over = {}) => ({
  schema: 1,
  engineVersion: "1",
  supported: true,
  reason: null,
  game: "G",
  innoVersion: null,
  components: [
    comp("base", { base: true }),
    comp("english", { exclusive: true }),
    comp("turkish", { exclusive: true, defaultOn: false }),
    comp("extras", { defaultOn: false }),
    comp("voice", { archivePresent: false }),
  ],
  runtimes: [],
  outputBytes: null,
  steps: 1,
  missingArchives: [],
  memory: { totalBytes: 0, autoLimitGb: null, autoHeavyJobs: null },
  ...over,
});

test("probe supported starts with the engine; unsupported or failed falls back to the wizard", () => {
  assert.equal(chooseEngine({ state: "ready", report: report() }), "arc");
  assert.equal(chooseEngine({ state: "ready", report: report({ supported: false }) }), "wizard");
  assert.equal(chooseEngine({ state: "error", message: "x" }), "wizard");
  assert.equal(chooseEngine({ state: "loading" }), "wizard");
  assert.equal(chooseEngine({ state: "ready", report: report() }, true), "wizard", "the engine could not unpack it before");
  assert.equal(fallbackReason({ state: "error", message: "x" }), "failed");
  assert.equal(fallbackReason({ state: "ready", report: report({ supported: false }) }), "unsupported");
  assert.equal(fallbackReason({ state: "ready", report: report() }), null);
});

test("initial selection: base + defaults, never a missing archive", () => {
  assert.deepEqual([...initialSelection(report())].sort(), ["base", "english"]);
});

test("the drive is judged by the unpacked game once its size is known", () => {
  const gb = 1024 ** 3;
  assert.equal(isTight(50 * gb, 30 * gb, 80 * gb), true, "the download would fit, the game does not");
  assert.equal(isTight(50 * gb, 30 * gb, 49.5 * gb), true, "the engine wants 1 GB left over");
  assert.equal(isTight(90 * gb, 30 * gb, 80 * gb), false);
  assert.equal(isTight(50 * gb, 30 * gb, null), false, "the size is not known (yet)");
  assert.equal(isTight(20 * gb, 30 * gb, null), true);
  assert.equal(isTight(null, 30 * gb, 80 * gb), false, "Windows does not say");
});

test("exclusive groups behave like radios, locked and missing never change", () => {
  const r = report();
  let sel = initialSelection(r);
  sel = toggleComponent(r, sel, "turkish");
  assert.ok(sel.has("turkish") && !sel.has("english"));
  assert.deepEqual([...toggleComponent(r, sel, "turkish")].sort(), [...sel].sort(), "exclusive cannot be unticked");
  assert.ok(toggleComponent(r, sel, "base").has("base"), "base stays");
  assert.ok(!toggleComponent(r, sel, "voice").has("voice"), "missing stays off");
  assert.ok(toggleComponent(r, sel, "extras").has("extras"));
});

test("archives not downloaded are disabled, also through missingArchives", () => {
  const r = report({ missingArchives: ["extras"] });
  assert.ok(isMissing(r.components[4], r.missingArchives));
  assert.ok(isMissing(r.components[3], r.missingArchives));
  assert.ok(!toggleComponent(r, initialSelection(r), "extras").has("extras"));
});

test("options: wizard sends no engine settings; default selection omits components", () => {
  const r = report();
  const sel = initialSelection(r);
  assert.deepEqual(buildOptions("wizard", r, sel, { mode: "auto", limitGb: 4 }), { engine: "wizard", priorityMode: "balanced", shortcut: false });
  assert.deepEqual(buildOptions("arc", r, sel, { mode: "auto", limitGb: 4 }), {
    engine: "arc",
    components: null,
    memoryLimitGb: null,
    priorityMode: "balanced",
    wipeSetup: false,
    shortcut: false,
  });
  const custom = buildOptions("arc", r, toggleComponent(r, sel, "extras"), { mode: "custom", limitGb: 6.7 });
  assert.equal(custom.memoryLimitGb, 6);
  assert.ok(custom.components?.includes("extras"));
});

test("after the install: only the engine's may delete the setup files, a shortcut goes with both", () => {
  const r = report();
  const both = { wipeSetup: true, shortcut: true };
  const options = (engine) => buildOptions(engine, r, initialSelection(r), { mode: "auto", limitGb: 4 }, "balanced", both);
  assert.deepEqual([options("arc").wipeSetup, options("arc").shortcut], [true, true]);
  assert.deepEqual([options("wizard").wipeSetup, options("wizard").shortcut], [undefined, true]);
});

test("priority: balanced unless full power was picked, for both ways of installing", () => {
  const r = report();
  const sel = initialSelection(r);
  const memory = { mode: "auto", limitGb: 4 };
  assert.equal(DEFAULT_PRIORITY, "balanced");
  for (const engine of ["arc", "wizard"]) {
    assert.equal(buildOptions(engine, r, sel, memory).priorityMode, "balanced");
    assert.equal(buildOptions(engine, r, sel, memory, "full").priorityMode, "full");
  }
});

test("engine run: only cancel (disabled once requested); wizard run: only dismiss", () => {
  assert.deepEqual(runButtons({ engine: "arc", cancelRequested: false }), { cancel: true, cancelDisabled: false, dismiss: false });
  assert.deepEqual(runButtons({ engine: "arc", cancelRequested: true }), { cancel: true, cancelDisabled: true, dismiss: false });
  assert.deepEqual(runButtons({ engine: "wizard", cancelRequested: false }), { cancel: false, cancelDisabled: false, dismiss: true });
});

test("uncertain, interrupted and partialCleanable views", () => {
  assert.equal(endKind({ phase: "uncertain", interrupted: false }), "uncertain");
  assert.equal(endKind({ phase: "failed", interrupted: true }), "interrupted");
  assert.equal(endKind({ phase: "completed", interrupted: true }), "completed", "it had ended well before the app closed");
  assert.equal(wizardStep({ engine: "arc", phase: "completed", interrupted: true }), null);
  assert.equal(canCleanPartial({ partialCleanable: true, phase: "cancelled" }), true);
  assert.equal(canCleanPartial({ partialCleanable: true, phase: "uncertain" }), true);
  assert.equal(canCleanPartial({ partialCleanable: false, phase: "failed" }), false);
  assert.equal(wizardStep({ engine: "arc", phase: "failed", interrupted: false }), "recommended");
  assert.equal(wizardStep({ engine: "arc", phase: "failed", interrupted: true }), "offered");
  assert.equal(wizardStep({ engine: "wizard", phase: "failed", interrupted: false }), null);
});

test("the next game is proposed beside the last one, never inside its folder", () => {
  const silksong = "D:\\Games\\Hollow Knight - Silksong";
  // Remembered when an install starts: the folder around the game's own.
  const remembered = parentFolder(silksong);
  assert.equal(remembered, "D:\\Games");
  assert.equal(joinPath(defaultInstallRoot(remembered, [{ path: silksong, addedAt: 9 }], []), "Hades II"), "D:\\Games\\Hades II");

  // Nothing remembered yet: "add to library" left the game's own folder as the newest scan root.
  const roots = [{ path: "C:\\Old", addedAt: 1 }, { path: "d:/games/Hollow Knight - Silksong/", addedAt: 5 }];
  assert.equal(defaultInstallRoot(null, roots, [silksong]), "d:/games");
  assert.equal(defaultInstallRoot(null, [{ path: "D:\\Games", addedAt: 5 }], [silksong]), "D:\\Games", "a folder of games stays");
  assert.equal(defaultInstallRoot(null, [], [silksong]), null);
});

test("Steam's own games folder is never proposed", () => {
  const steam = "D:\\SteamLibrary\\steamapps\\common";
  const roots = [{ path: steam, addedAt: 9 }, { path: "D:\\Games", addedAt: 1 }];
  assert.equal(defaultInstallRoot(null, roots, []), "D:\\Games", "the next folder instead");
  assert.equal(defaultInstallRoot(steam, roots, []), "D:\\Games", "an install went there before");
  assert.equal(defaultInstallRoot(null, [{ path: "d:/steam/SteamApps/Common/Hades/", addedAt: 1 }], []), null);
  assert.equal(defaultInstallRoot(null, [{ path: "D:\\SteamLibrary", addedAt: 1 }], []), "D:\\SteamLibrary");
});

test("the folder around a game on a drive's root is the drive", () => {
  assert.equal(parentFolder("D:\\Hades"), "D:\\");
  assert.equal(parentFolder("D:\\Hades\\"), "D:\\");
  assert.equal(parentFolder("D:\\"), "D:\\");
  assert.equal(joinPath("D:\\", "Hades II"), "D:\\Hades II");
});
