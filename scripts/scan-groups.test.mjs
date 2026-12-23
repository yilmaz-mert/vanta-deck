// Run with `pnpm test`: how the scan preview groups and ticks what a scan found.
import assert from "node:assert/strict";
import { test } from "node:test";
import { groupRows, markAdded, nameSome, place, startLayout, withGames } from "../src/lib/scan-groups.ts";

const c = (installDir, verdict, alreadyAdded = false) => ({ installDir, verdict, alreadyAdded });
const names = (rows) => rows.map((r) => r.candidate.installDir);
const ticked = (rows) => names(rows.filter((r) => r.include));
const grouped = (rows) => {
  const { games, unsure, not } = groupRows(rows);
  return [names(games), names(unsure), names(not)];
};
const layout = (candidates, installed = false) => startLayout(place(candidates, installed), installed);
const mixed = [c("hades", "sure"), c("tool", "unsure"), c("obs", "no"), c("moon", "sure", true)];
const many = Array.from({ length: 11 }, (_, i) => c(`p${i}`, "unsure"));

test("every candidate is in exactly one group", () => {
  assert.deepEqual(grouped(place(mixed, false)), [["hades", "moon"], ["tool"], ["obs"]]);
});

test("a game of the library stays with the games, whatever its verdict, and is never ticked", () => {
  const rows = place([c("a", "no", true), c("b", "unsure", true)], true);
  assert.deepEqual(grouped(rows)[0], ["a", "b"]);
  assert.deepEqual(ticked(rows), []);
});

test("the games that can be added stand before the ones the library has", () => {
  const rows = place([c("a", "sure", true), c("b", "sure"), c("c", "no", true), c("d", "sure")], false);
  assert.deepEqual(grouped(rows)[0], ["b", "d", "a", "c"]);
});

test("only the sure games are ticked", () => {
  assert.deepEqual(ticked(place(mixed, false)), ["hades"]);
  assert.deepEqual(ticked(place(mixed, true)), ["hades"]);
  assert.deepEqual(ticked(place([c("tool", "unsure")], false)), []);
});

test("select all leaves the other groups and the added games as they are", () => {
  const picked = place(mixed, false).map((r) => (r.candidate.installDir === "tool" ? { ...r, include: true } : r));
  assert.deepEqual(ticked(withGames(picked, false)), ["tool"]);
  assert.deepEqual(ticked(withGames(place(mixed, false), true)), ["hades"]);
});

test("the only thing in the folder of an installed game is that game, and stands among the games", () => {
  for (const verdict of ["unsure", "no"]) {
    const rows = place([c("tiny", verdict)], true);
    assert.deepEqual(ticked(rows), ["tiny"]);
    assert.deepEqual(grouped(rows), [["tiny"], [], []]);
    assert.deepEqual(ticked(withGames(rows, false)), []);
    assert.deepEqual(grouped(withGames(rows, false)), [["tiny"], [], []], "unticking it moves nothing");
  }
  assert.deepEqual(ticked(place([c("tiny", "no"), c("old", "unsure", true)], true)), ["tiny"]);
  assert.deepEqual(ticked(place([c("tiny", "unsure"), c("other", "no")], true)), [], "two: the user picks");
  assert.deepEqual(ticked(place([c("tiny", "unsure"), c("known", "sure", true)], true)), [], "a sure one is there already");
  assert.deepEqual(grouped(place([c("tiny", "unsure")], false)), [[], ["tiny"], []], "a scan the user started");
});

test("the unsure ones are folded in every scan the user starts", () => {
  for (const candidates of [mixed, many, [c("tool", "unsure")], [c("moon", "sure", true), c("tool", "unsure")]]) {
    assert.deepEqual([layout(candidates).open.unsure, layout(candidates).unsureFirst], [false, false]);
  }
});

test("in an installed game's folder what may be it is in sight, and first unless a sure game is there", () => {
  const two = [c("tool", "unsure"), c("moon", "sure", true), c("game", "unsure")];
  assert.deepEqual([layout(two, true).open.unsure, layout(two, true).unsureFirst], [true, true]);
  assert.deepEqual([layout(mixed, true).open.unsure, layout(mixed, true).unsureFirst], [true, false], "either may be it");
  assert.equal(layout([c("moon", "sure", true), c("obs", "no"), c("git", "no")], true).unsureFirst, false);
});

test("the ones that look like programs open only when an installed game's folder holds nothing else", () => {
  assert.equal(layout(mixed).open.not, false);
  assert.equal(layout([c("game", "no"), c("editor", "no")]).open.not, false);
  assert.equal(layout([c("game", "no"), c("editor", "no")], true).open.not, true);
  assert.equal(layout([c("game", "unsure"), c("editor", "no")], true).open.not, false);
});

test("a game added while the list is open is one of the library's there, and no longer ticked", () => {
  const [hades, second] = ["D:\\Hades", "D:\\Hades II"];
  const rows = place([c(hades, "sure"), c(second, "sure")], false);
  assert.deepEqual(ticked(markAdded(rows, new Set())), [hades, second]);
  const after = markAdded(rows, new Set(["d:\\hades\\x64\\server.exe"]));
  assert.deepEqual(ticked(after), [second], "any exe in its folder, and only there");
  assert.deepEqual(grouped(after)[0], [second, hades]);
  assert.deepEqual(ticked(rows), [hades, second], "the list itself is not changed");
});

test("the loose exes are named, the first three", () => {
  assert.deepEqual(nameSome(["D:\\İndirilenler\\a.exe"]), { names: "a.exe", more: 0 });
  assert.deepEqual(nameSome(["D:\\a.exe", "D:\\b.exe", "D:\\x\\c.exe", "D:\\d.exe", "D:\\e.exe"]), { names: "a.exe, b.exe, c.exe", more: 2 });
});
