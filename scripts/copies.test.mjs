// Run with `pnpm test`: what the UI works out from the copies of one game.
import assert from "node:assert/strict";
import { test } from "node:test";
import { oncePerGame, playtimeOfPlayed } from "../src/lib/copies.ts";

const copy = (id, group) => ({ id, copies: group === null ? null : { group, twin: true, parts: [], joined: [], offered: [], apart: [] } });

test("joined copies are one game, the first of them; every other game is its own", () => {
  const games = [copy("steam", "f"), copy("a", null), copy("f", "f"), copy("apart", "apart"), copy("b", null)];
  assert.deepEqual(oncePerGame(games).map((g) => g.id), ["steam", "a", "apart", "b"]);
  assert.deepEqual(oncePerGame([]), []);
});

test("a copy that was never played shows no time beside its own date", () => {
  assert.equal(playtimeOfPlayed({ lastPlayedAt: 5, totalPlaytimeSecs: 7200 }), 7200);
  assert.equal(playtimeOfPlayed({ lastPlayedAt: null, totalPlaytimeSecs: 7200 }), 0, "the hours of another copy");
  assert.equal(playtimeOfPlayed(undefined), 0, "gone from the library since it was measured");
});
