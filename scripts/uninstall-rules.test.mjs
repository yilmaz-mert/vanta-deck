// Run with `pnpm test`: the pure rules of removing an installed game, and which repacks only take up room.
import assert from "node:assert/strict";
import { test } from "node:test";
import { leftoverSetups } from "../src/features/maintenance-hub/care.ts";
import { gameIn, holdsLibraryGame, libraryLine, setupsOf, sharesFolder } from "../src/features/torrent/library-game.ts";
import { endAfter, endOf, planOnReturn, removalView, sameWait, saveAdvice, uninstallBlock, whatStayed } from "../src/lib/uninstall-rules.ts";

test("what keeps a game from being removed", () => {
  const idle = { running: false, movingId: null, removingId: null };
  assert.equal(uninstallBlock("g", idle), null);
  assert.equal(uninstallBlock("g", { ...idle, running: true }), "running");
  assert.equal(uninstallBlock("g", { ...idle, movingId: "g" }), "moving");
  assert.equal(uninstallBlock("g", { ...idle, movingId: "other" }), null, "another game's move is no obstacle");
  assert.equal(uninstallBlock("g", { ...idle, removingId: "other" }), "busy", "one removal at a time");
  assert.equal(uninstallBlock("g", { ...idle, removingId: "g", running: true }), null, "its own button reopens the dialog");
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

test("a second try that deletes nothing does not make the game whole again", () => {
  assert.equal(endAfter(null, "untouched"), "untouched");
  assert.equal(endAfter("untouched", "untouched"), "untouched");
  assert.equal(endAfter("stuck", "untouched"), "stuck");
  assert.equal(endAfter("rest", "untouched"), "stuck");
  assert.equal(endAfter("stuck", "done"), "done");
});

test("what the dialog is about", () => {
  const ended = (end, left = 2, links = 0) => ({ end, report: { left, links } });
  assert.equal(removalView(null, null), "ask", "refused by Rust: only the list is left to choose");
  assert.equal(removalView("folder", null), "ask");
  for (const method of ["steam", "own", "windows"]) assert.equal(removalView(method, null), "others");
  assert.equal(removalView("folder", ended("untouched")), "ask", "nothing was deleted: the same question, with the reason");
  assert.equal(removalView(null, ended("stuck")), "stuck", "from the start, while the folder is read");
  assert.equal(removalView("folder", ended("stuck")), "stuck");
  assert.equal(removalView("folder", ended("rest")), "rest");
  assert.equal(removalView("windows", ended("rest")), "others", "somebody else still knows what is left");
  assert.equal(removalView(null, ended("kept")), "others", "its uninstaller was closed: it can be opened again");
  assert.equal(removalView("folder", ended("stuck", 0, 1)), "links", "no deletion takes a link, so none is offered");
  assert.equal(removalView("folder", ended("rest", 3, 1)), "rest", "files stayed too");
  for (const end of [null, ended("stuck"), ended("untouched"), ended("rest")]) assert.equal(removalView("record", end), "missing", "the folder went by hand");
});

test("a plan read again under the open dialog brings new numbers and moves nothing", () => {
  const plan = (files, over = {}) => ({ method: "folder", unsure: false, files, waitsFor: null, ...over });
  assert.equal(planOnReturn(null, plan(3)).files, 3);
  assert.equal(planOnReturn(plan(9), plan(3)).files, 3, "a part was deleted by hand");
  assert.equal(planOnReturn(plan(9), plan(3, { unsure: true })).files, 9, "a new warning would push the rest down");
  assert.equal(planOnReturn(plan(9), plan(3, { method: "windows" })).files, 9);
  assert.equal(planOnReturn(plan(9), plan(0, { method: "record" })).method, "record", "a folder that is gone always counts");
  const waits = { waitsFor: { kind: "saves" } };
  assert.equal(planOnReturn(plan(9, waits), plan(3, { method: "own" })).waitsFor, null, "what it waited for is over all the same");
});

test("whether a dialog still waits for the same thing", () => {
  const program = (name) => ({ kind: "program", name });
  assert.equal(sameWait(null, null), true);
  assert.equal(sameWait({ kind: "saves" }, { kind: "saves" }), true);
  assert.equal(sameWait({ kind: "saves" }, null), false);
  assert.equal(sameWait({ kind: "download" }, { kind: "sharing" }), false);
  assert.equal(sameWait(program("h.exe"), program("h.exe")), true);
  assert.equal(sameWait(program("h.exe"), program("crash.exe")), false);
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

test("the setup files a game was installed from, and nobody else's", () => {
  const hades = { id: "h", title: "Hades", installDir: "D:\\Games\\Hades", exePath: "D:\\Games\\Hades\\h.exe" };
  const item = (over = {}) => ({ id: 1, folder: "D:\\Downloads\\Hades [FitGirl]", present: true, inPlace: false, setupWiped: false, holdsGame: false, suggestedName: "Hades", installed: { at: 1, folder: "D:\\Games\\Hades" }, ...over });
  const found = (items, rows = [], games = [hades]) => setupsOf(hades, items, rows, games).map((x) => x.id);
  assert.deepEqual(found([item()]), [1]);
  assert.deepEqual(found([item(), item({ id: 2, folder: "E:\\Hades" })]), [1, 2], "downloaded twice");
  assert.deepEqual(found([item({ installed: null })]), [], "not installed from here");
  assert.deepEqual(found([item({ installed: { at: 1, folder: "D:\\Games\\Celeste" }, suggestedName: "Celeste" })]), [], "another game's");
  for (const over of [{ present: false }, { inPlace: true }, { setupWiped: true }, { holdsGame: true }]) assert.deepEqual(found([item(over)]), [], JSON.stringify(over));
  assert.deepEqual(found([item()], [{ folder: "d:/downloads/hades [fitgirl]" }]), [], "a running download has them too");
  const other = { id: "c", title: "Celeste", installDir: "D:\\Downloads\\Hades [FitGirl]\\Celeste", exePath: "D:\\Downloads\\Hades [FitGirl]\\Celeste\\c.exe" };
  assert.deepEqual(found([item()], [], [hades, other]), [], "a game is played from that folder");
  const two = { id: "h2", title: "Hades II", installDir: "D:\\Games\\Hades II", exePath: "D:\\Games\\Hades II\\h.exe" };
  const shared = (suggestedName) => item({ installed: { at: 1, folder: "D:\\Games" }, suggestedName });
  assert.deepEqual(found([shared("Hades II")], [], [hades, two]), [], "its sequel's, installed into the folder both live in");
  assert.deepEqual(found([shared("Hades II")]), [], "also when the library does not know the sequel");
  assert.deepEqual(found([shared("HADES")], [], [hades, two]), [1]);
  assert.deepEqual(found([item()], [], []), [], "the game left the library meanwhile");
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
