// Run with `pnpm test`: the install dialog's pure rules.
import assert from "node:assert/strict";
import { test } from "node:test";
import {
  buildOptions,
  chooseEngine,
  DEFAULT_PRIORITY,
  defaultInstallRoot,
  extrasOf,
  gameFolderIn,
  initialSelection,
  isMissing,
  isRefused,
  isTight,
  joinPath,
  languageName,
  languagesOf,
  languageTag,
  leftOut,
  memoryChoices,
  ownOnly,
  parentFolder,
  sameFolderOn,
  startSelection,
  toggleComponent,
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
  assert.equal(chooseEngine({ state: "none" }), "wizard", "no repack");
  assert.equal(chooseEngine({ state: "loading" }), "arc", "expected, so the window does not turn twice");
  assert.equal(chooseEngine({ state: "ready", report: report() }, true), "wizard", "the engine could not unpack it before");
  assert.equal(ownOnly({ state: "ready", report: report() }), false);
  assert.equal(ownOnly({ state: "loading" }), false);
  assert.equal(ownOnly({ state: "error", message: "x" }), true);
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

test("the first language is the app's own when the download has it", () => {
  const r = report();
  assert.deepEqual(languagesOf(r).map((c) => c.name), ["english", "turkish"]);
  assert.deepEqual([...startSelection(r, "tr")].sort(), ["base", "turkish"]);
  assert.deepEqual([...startSelection(r, "en")].sort(), ["base", "english"]);
  assert.deepEqual([...startSelection(r, "de")].sort(), ["base", "english"], "not there: the installer's own");
  const alone = report({ missingArchives: ["turkish"] });
  assert.deepEqual(languagesOf(alone), [], "one is no choice");
  assert.deepEqual([...startSelection(alone, "tr")].sort(), ["base", "english"], "its files are not there");
});

test("what can be added, and what would be installed but was not downloaded", () => {
  const r = report();
  assert.deepEqual(extrasOf(r).map((c) => c.name), ["extras", "voice"]);
  assert.deepEqual(leftOut(r).map((c) => c.name), ["voice"]);
  assert.deepEqual(leftOut(report({ missingArchives: ["base"] })).map((c) => c.name), ["base", "voice"]);
});

test("languages as the user calls them", () => {
  assert.equal(languageTag("English"), "en");
  assert.equal(languageTag("Turkish language pack"), "tr");
  assert.equal(languageTag("Bonus content"), null);
  assert.equal(languageName("English", "tr"), "\u0130ngilizce");
  assert.equal(languageName("Turkish", "en"), "Turkish");
  assert.equal(languageName("Klingon", "tr"), "Klingon");
});

test("the same folder on another drive, and the game's folder in a picked one", () => {
  assert.equal(sameFolderOn("E:\\", "D:\\Oyunlar\\Hades II"), "E:\\Oyunlar\\Hades II");
  assert.equal(sameFolderOn("E:\\", "\\\\nas\\games\\Hades II"), "E:\\Hades II");
  assert.equal(gameFolderIn("E:\\Games", "Hades II"), "E:\\Games\\Hades II");
  assert.equal(gameFolderIn("E:\\Games\\hades ii\\", "Hades II"), "E:\\Games\\hades ii", "it is that folder already");
});

test("only what the engine is sure to refuse is not offered", () => {
  const gb = 1024 ** 3;
  const r = report({ outputBytes: 80 * gb, components: [comp("base", { base: true }), comp("bonus")] });
  const all = initialSelection(r);
  assert.equal(isRefused(r, all, 80.5 * gb, false), true, "it keeps 1 GB free");
  assert.equal(isRefused(r, all, 82 * gb, false), false);
  assert.equal(isRefused(r, all, null, false), false, "the free space is not known");
  assert.equal(isRefused(r, new Set(["base"]), 60 * gb, false), false, "less than the size that was read");
  assert.equal(isRefused(r, all, 60 * gb, true), false, "files that are there are written over");
  assert.equal(isRefused(report({ outputBytes: null }), all, 1, false), false, "only a guess");
});

test("memory limits never above what the computer has", () => {
  const gb = 1024 ** 3;
  assert.deepEqual(memoryChoices(16 * gb), [2, 4, 8, 16]);
  assert.deepEqual(memoryChoices(0), [2, 4, 8, 16], "not known");
  assert.deepEqual(memoryChoices(64 * gb), [2, 4, 8, 16, 32]);
});
