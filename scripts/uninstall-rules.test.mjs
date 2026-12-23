// Run with `pnpm test`: the pure rules of removing an installed game, and which repacks only take up room.
import assert from "node:assert/strict";
import { test } from "node:test";
import { leftoverSetups } from "../src/features/maintenance-hub/care.ts";
import { gameIn, holdsLibraryGame, libraryLine, sharesFolder } from "../src/features/torrent/library-game.ts";
import { byHand, endOf, onlyLinksLeft, planOnReturn, removalChoice, saveAdvice, uninstallBlock, whatStayed } from "../src/lib/uninstall-rules.ts";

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
  const report = (gone, files, left, links = 0) => ({ gone, files, left, links });
  assert.equal(endOf("steam", report(false, 0, 0)), "handedOver");
  assert.equal(endOf("windows", report(false, 0, 0)), "handedOver");
  assert.equal(endOf("record", report(true, 0, 0)), "done");
  assert.equal(endOf("own", report(true, 10, 0)), "done");
  assert.equal(endOf("own", report(true, 10, 2)), "rest");
  assert.equal(endOf("own", report(false, 0, 12)), "kept", "the uninstaller was closed without removing");
  assert.equal(endOf("folder", report(true, 12, 0)), "done");
  assert.equal(endOf("folder", report(false, 8, 4)), "stuck");
  assert.equal(endOf("folder", report(false, 0, 12)), "untouched");
  assert.equal(endOf("folder", report(false, 12, 0, 1)), "stuck");
  assert.equal(endOf("folder", report(false, 0, 0, 1)), "stuck", "only a link is left: the game itself went before");
  assert.equal(endOf("own", report(true, 10, 0, 1)), "rest");
});

test("what is left to do by hand after files stayed", () => {
  const ended = (end, left) => ({ end, report: { left } });
  const [folder, record] = [{ method: "folder" }, { method: "record" }];
  assert.equal(byHand(ended("stuck", 2), null), "explorer", "from the start, while the folder is read");
  assert.equal(byHand(ended("stuck", 2), folder), "explorer");
  assert.equal(byHand(ended("stuck", 2), record), "gone");
  assert.equal(byHand(ended("untouched", 5), folder), "explorer");
  assert.equal(byHand(ended("untouched", 5), record), "gone");
  assert.equal(byHand(ended("stuck", 0), folder), null, "links only: nothing failed");
  assert.equal(byHand(ended("stuck", 0), record), null);
  assert.equal(byHand(ended("rest", 3), folder), null, "what the uninstaller left is Vanta's to delete");
  assert.equal(byHand(null, record), null, "gone before anything was tried: the ordinary dialog says it");
});

test("links are never deleted: with nothing else left no deletion is offered", () => {
  const ended = (left, links) => ({ report: { left, links } });
  assert.equal(onlyLinksLeft(ended(0, 1)), true);
  assert.equal(onlyLinksLeft(ended(3, 1)), false, "files stayed too");
  assert.equal(onlyLinksLeft(ended(3, 0)), false);
  assert.equal(onlyLinksLeft(ended(0, 0)), false);
  assert.equal(onlyLinksLeft(null), false);
});

test("a plan read again under the open dialog brings new numbers and moves nothing", () => {
  const plan = (files, over = {}) => ({ method: "folder", unsure: false, files, ...over });
  assert.equal(planOnReturn(null, plan(3)).files, 3);
  assert.equal(planOnReturn(plan(9), plan(3)).files, 3, "a part was deleted by hand");
  assert.equal(planOnReturn(plan(9), plan(3, { unsure: true })).files, 9, "a new warning would push the rest down");
  assert.equal(planOnReturn(plan(9), plan(3, { method: "windows" })).files, 9);
});

test("why something stayed: open elsewhere, refused by Windows, or a link", () => {
  assert.deepEqual(whatStayed({ left: 1, held: 1, links: 0 }), [{ why: "held", count: 1 }]);
  assert.deepEqual(whatStayed({ left: 4, held: 0, links: 0 }), [{ why: "refused", count: 4 }], "a refusal is never blamed on another program");
  assert.deepEqual(whatStayed({ left: 0, held: 0, links: 2 }), [{ why: "links", count: 2 }]);
  assert.deepEqual(
    whatStayed({ left: 5, held: 2, links: 1 }).map(({ why, count }) => [why, count]),
    [["held", 2], ["refused", 3], ["links", 1]],
  );
});

test("repacks that only take up room: installed, still there, no game played from them", () => {
  const item = (id, over = {}) => ({ id, present: true, inPlace: false, holdsGame: false, totalBytes: id, setups: [{}], installed: { at: 1, folder: "D:\\Games" }, ...over });
  const list = [item(1), item(5), item(2, { present: false }), item(3, { installed: null }), item(4, { inPlace: true }), item(6, { setups: [] }), item(7, { holdsGame: true })];
  assert.deepEqual(
    leftoverSetups(list).map((x) => x.id),
    [5, 1],
    "the biggest first",
  );
});

test("a library game in a download's folder, by its folder or its program", () => {
  const game = (installDir, exePath) => [{ installDir, exePath }];
  const folder = "D:\\Downloads\\Hades";
  assert.equal(holdsLibraryGame(game("d:/downloads/HADES/", "d:/downloads/HADES/h.exe"), folder), true, "the folder itself, written otherwise");
  assert.equal(holdsLibraryGame(game("D:\\Downloads\\Hades\\Game", "D:\\Downloads\\Hades\\Game\\h.exe"), folder), true);
  assert.equal(holdsLibraryGame(game("D:\\Downloads", "D:\\Downloads\\Hades\\h.exe"), folder), true, "only its program");
  assert.equal(holdsLibraryGame(game("D:\\Downloads\\Hades II", "D:\\Downloads\\Hades II\\h.exe"), folder), false, "a longer name is another folder");
  assert.equal(holdsLibraryGame([], folder), false);
});

test("the files of a folder two downloads use are not offered for deletion", () => {
  const folder = "D:\\Downloads\\Hades";
  const item = { folder, setupWiped: false };
  assert.equal(sharesFolder(folder, [], [item]), false, "only itself");
  assert.equal(sharesFolder(folder, [], [item, { folder: "d:/downloads/HADES/", setupWiped: false }]), true);
  assert.equal(sharesFolder(folder, [], [item, { folder, setupWiped: true }]), false, "its files went after the install");
  assert.equal(sharesFolder(folder, [{ folder }], [item]), true, "one that still runs");
  assert.equal(sharesFolder(folder, [{ folder: "D:\\Downloads\\Hades (2)" }], [item]), false);
  assert.equal(sharesFolder(folder, [{ folder }], []), false);
});

test("the game installed in a folder: its own, one further down, never another one in a shared folder", () => {
  const game = (id, title, installDir) => ({ id, title, installDir, exePath: `${installDir}\\x64\\game.exe` });
  const found = (games, folder, name) => gameIn(games, folder, name)?.id ?? null;
  const celeste = game("c", "Celeste", "D:\\Games\\Celeste");
  const hades = game("h", "Hades", "d:/games/HADES/");
  assert.equal(found([celeste, hades], "D:\\Games\\Hades", "Hades"), "h");
  assert.equal(found([game("d", "God of Rogues", "D:\\Games\\Hades\\Hades v1")], "D:\\Games\\Hades", "Hades"), "d", "the folder is its own by its name");
  assert.equal(found([game("p", "Parent", "D:\\Games\\Hades\\old"), hades], "D:\\Games\\Hades", "Hades"), "h", "the folder's own game comes first");
  assert.equal(found([celeste], "D:\\Games", "Hades"), null, "another game in the folder the user chose");
  assert.equal(found([celeste, hades], "D:\\Games", "Hades"), "h");
  assert.equal(found([celeste], "D:\\Games\\Hades", "Hades"), null);
  assert.equal(found([game("g", "God of War Ragnarök", "D:\\Games\\GoW")], "D:\\Games", "God of War Ragnarok"), "g", "accents aside");
  for (const [title, name] of [["Baldur's Gate 3", "Baldurs Gate III"], ["Ori & the Blind Forest™", "Ori and the Blind Forest"], ["Pokémon Kılıç", "Pokemon Kilic"]]) {
    assert.equal(found([game("s", title, "D:\\Games\\Other")], "D:\\Games", name), "s", `${title}: written like Rust's rule`);
  }
  assert.equal(found([], "D:\\Games\\Hades", "Hades"), null);
});

test("what the result window says of the library", () => {
  const report = (problemCount, filesOk = 5) => ({ problemCount, filesOk, filesMd5: 5 });
  const done = (library, extra = {}) => ({ phase: "completed", library, report: null, ...extra });
  assert.equal(libraryLine(done(null), null, true), "asking");
  assert.equal(libraryLine(done("added"), "g", false), "added");
  assert.equal(libraryLine(done("already"), "g", false), "already");
  assert.equal(libraryLine(done("pick"), null, false), "pick");
  assert.equal(libraryLine(done("pick"), "g", false), "added", "the user picked it since");
  assert.equal(libraryLine(done("pick", { report: report(2) }), null, false), "damaged");
  assert.equal(libraryLine(done("pick", { report: report(0, 4) }), null, false), "damaged");
  assert.equal(libraryLine(done(null), null, false, true), "damaged", "the chain's check failed");
  assert.equal(libraryLine(done("added"), null, false), null, "taken out since");
  assert.equal(libraryLine(done("pick"), undefined, false), null, "the library is not read yet");
  assert.equal(libraryLine({ ...done(null), phase: "uncertain" }, null, false), null);
});
