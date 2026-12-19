// Run with `pnpm test`: which games "Yer açma önerisi" offers (Step 16.18).
import assert from "node:assert/strict";
import { test } from "node:test";
import { freedBytes, freeSpaceSuggestion, IDLE_DAYS, MAX_PICKS, MIN_BYTES } from "../src/features/maintenance-hub/free-space.ts";

const DAY = 86_400;
const GB = 1024 ** 3;
const NOW = 1_800_000_000;

const game = (gameId, gb, idleDays, extra = {}) => ({
  gameId,
  sizeBytes: gb === null ? null : gb * GB,
  lastPlayedAt: idleDays === null ? null : NOW - idleDays * DAY,
  ...extra,
});

const input = (over = {}) => ({ now: NOW, addedAt: new Map(), keep: new Set(), hidden: new Set(), ...over });
const ids = (s) => s.picks.map((p) => p.game.gameId);

test("offers big games idle for at least 90 days", () => {
  const s = freeSpaceSuggestion([game("old", 40, IDLE_DAYS), game("recent", 80, IDLE_DAYS - 1)], input());
  assert.deepEqual(ids(s), ["old"]);
  assert.equal(s.picks[0].idleDays, IDLE_DAYS);
  assert.equal(s.picks[0].never, false);
});

test("small games and missing folders are left out", () => {
  const s = freeSpaceSuggestion(
    [game("small", MIN_BYTES / GB - 1, 400), game("edge", MIN_BYTES / GB, 400), game("gone", null, 400)],
    input(),
  );
  assert.deepEqual(ids(s), ["edge"]);
});

test("never played counts from when it was added; no date at all is left out", () => {
  const s = freeSpaceSuggestion(
    [game("never", 30, null), game("unknown", 90, null)],
    input({ addedAt: new Map([["never", NOW - 120 * DAY]]) }),
  );
  assert.deepEqual(ids(s), ["never"]);
  assert.equal(s.picks[0].never, true);
  assert.equal(s.picks[0].idleDays, 120);
});

test("favourites and running games are never offered nor counted", () => {
  const s = freeSpaceSuggestion([game("fav", 100, 500), game("run", 100, 500), game("x", 10, 100)], input({ keep: new Set(["fav", "run"]) }));
  assert.deepEqual(ids(s), ["x"]);
  assert.equal(s.hidden, 0);
});

test("'Bunu önerme' leaves the game out and counts it, only while it would be offered", () => {
  const s = freeSpaceSuggestion(
    [game("hid", 60, 200), game("hidRecent", 60, 10), game("x", 10, 100)],
    input({ hidden: new Set(["hid", "hidRecent", "uninstalled"]) }),
  );
  assert.deepEqual(ids(s), ["x"]);
  assert.equal(s.hidden, 1);
});

test("biggest and idlest first, at most three", () => {
  const s = freeSpaceSuggestion(
    [game("a", 20, 90), game("b", 20, 300), game("c", 60, 90), game("d", 10, 90), game("e", 15, 90)],
    input(),
  );
  // a: 20×4 = 80, b: 20×11 = 220, c: 60×4 = 240, e: 15×4 = 60, d: 40.
  assert.deepEqual(ids(s), ["c", "b", "a"]);
  assert.equal(s.picks.length, MAX_PICKS);
  assert.equal(freedBytes(s.picks), 100 * GB);
});

test("equal weight keeps a stable order", () => {
  const s = freeSpaceSuggestion([game("z", 20, 90), game("m", 20, 90)], input());
  assert.deepEqual(ids(s), ["m", "z"]);
});
