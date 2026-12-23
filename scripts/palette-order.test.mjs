// Run with `pnpm test`: what the command palette lists before and after something is typed.
import assert from "node:assert/strict";
import { test } from "node:test";
import { listCommands } from "../src/features/command-palette/palette-order.ts";

const c = (title, group, whenEmpty) => ({ title, group, ...(whenEmpty ? { whenEmpty } : {}) });
const all = [c("Overview", "Pages"), c("Quit", "Window"), c("Back up", "Cloud"), c("Copy: Ori", "Cloud"), c("Play: Ori", "Games", "top"), c("Details: Ori", "Games", "hidden"), c("Play: Hades", "Games", "hidden")];
const score = (title, search, keywords) => (title.toLowerCase().includes(search) ? 1 / title.length : keywords.some((k) => k.toLowerCase().includes(search)) ? 0.01 : 0);
const seen = (search) => listCommands(all, search, ["Pages", "Window"], score).map(({ group, commands }) => [group, ...commands.map((x) => x.title)]);

test("nothing typed: the recent games, the pages, the window commands, then the rest", () => {
  assert.deepEqual(seen(""), [["Games", "Play: Ori"], ["Pages", "Overview"], ["Window", "Quit"], ["Cloud", "Back up", "Copy: Ori"]]);
  assert.deepEqual(seen("  "), seen(""));
});

test("typed: every row answers, the best first, a game to play before the same name elsewhere; the group's name counts as a term", () => {
  assert.deepEqual(seen("ori"), [["Games", "Play: Ori", "Details: Ori"], ["Cloud", "Copy: Ori"]]);
  assert.deepEqual(seen("games").flat().slice(1).sort(), ["Details: Ori", "Play: Hades", "Play: Ori"]);
  assert.deepEqual(seen("nothing"), []);
});
