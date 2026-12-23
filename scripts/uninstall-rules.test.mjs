// Run with `pnpm test`: the pure rules of removing an installed game, and which repacks only take up room.
import assert from "node:assert/strict";
import { test } from "node:test";
import { leftoverSetups } from "../src/features/maintenance-hub/care.ts";
import { endOf, removalChoice, saveAdvice, uninstallBlock } from "../src/lib/uninstall-rules.ts";

test("what keeps a game from being removed", () => {
  const idle = { running: false, movingId: null, removingId: null };
  assert.equal(uninstallBlock("g", idle), null);
  assert.equal(uninstallBlock("g", { ...idle, running: true }), "running");
  assert.equal(uninstallBlock("g", { ...idle, movingId: "g" }), "moving");
  assert.equal(uninstallBlock("g", { ...idle, movingId: "other" }), null, "another game's move is no obstacle");
  assert.equal(uninstallBlock("g", { ...idle, removingId: "other" }), "busy", "one removal at a time");
  assert.equal(uninstallBlock("g", { ...idle, removingId: "g", running: true }), null, "its own button reopens the dialog");
});

test("a folder that may hold other things starts with the library, not the disk", () => {
  const plan = (method, unsure = false) => ({ method, unsure });
  const open = { refused: false, leftover: false };
  assert.equal(removalChoice(null, null, open), "disk", "while the folder is read");
  assert.equal(removalChoice(null, plan("folder"), open), "disk");
  assert.equal(removalChoice(null, plan("folder", true), open), "library");
  assert.equal(removalChoice("disk", plan("folder", true), open), "disk", "the user's own click counts");
  assert.equal(removalChoice(null, plan("folder", true), { ...open, leftover: true }), "disk", "what is left can still be deleted");
  assert.equal(removalChoice("disk", plan("record"), open), "library");
  assert.equal(removalChoice("disk", null, { ...open, refused: true }), "library");
});

test("the saves: in the folder, elsewhere or not found", () => {
  const dir = "D:\\Games\\Hades";
  const saves = (resolved, state, found = true) => ({ state, paths: [{ template: "", source: "manifest", resolved, found }] });
  assert.equal(saveAdvice(saves("D:/games/HADES/saves", "changed"), dir, "folder"), "insideUnsaved");
  assert.equal(saveAdvice(saves("D:\\Games\\Hades\\", "neverBackedUp"), dir, "own"), "insideUnsaved", "the folder itself");
  assert.equal(saveAdvice(saves("D:\\Games\\Hades\\saves", "upToDate"), dir, "folder"), "insideSaved");
  assert.equal(saveAdvice(saves("D:\\Games\\Hades II\\saves", "neverBackedUp"), dir, "folder"), "unsaved", "a longer name is another folder");
  assert.equal(saveAdvice(saves("C:\\Users\\x\\Saved Games", "upToDate"), dir, "folder"), "saved");
  assert.equal(saveAdvice(saves("D:\\Games\\Hades\\saves", "noFiles", false), dir, "folder"), "unknown");
  assert.equal(saveAdvice(null, dir, "folder"), "unknown");
  assert.equal(saveAdvice(null, dir, "own"), "unknown", "the same words before and after the plan: nothing moves");
  assert.equal(saveAdvice(null, dir, "steam"), null, "Steam leaves what it did not install");
  assert.equal(saveAdvice(saves("D:\\Games\\Hades\\saves", "changed"), dir, "record"), null, "there is nothing left to save");
});

test("how a removal ended", () => {
  const report = (gone, files, left) => ({ gone, files, left });
  assert.equal(endOf("steam", report(false, 0, 0)), "handedOver");
  assert.equal(endOf("windows", report(false, 0, 0)), "handedOver");
  assert.equal(endOf("record", report(true, 0, 0)), "done");
  assert.equal(endOf("own", report(true, 10, 0)), "done");
  assert.equal(endOf("own", report(true, 10, 2)), "rest");
  assert.equal(endOf("own", report(false, 0, 12)), "kept", "the uninstaller was closed without removing");
  assert.equal(endOf("folder", report(true, 12, 0)), "done");
  assert.equal(endOf("folder", report(false, 8, 4)), "stuck");
  assert.equal(endOf("folder", report(false, 0, 12)), "denied");
});

test("repacks that only take up room: installed, still there, not the game's own folder", () => {
  const item = (id, over = {}) => ({ id, present: true, inPlace: false, totalBytes: id, setups: [{}], installed: { at: 1, folder: "D:\\Games" }, ...over });
  const list = [item(1), item(5), item(2, { present: false }), item(3, { installed: null }), item(4, { inPlace: true }), item(6, { setups: [] })];
  assert.deepEqual(
    leftoverSetups(list).map((x) => x.id),
    [5, 1],
    "the biggest first",
  );
});
