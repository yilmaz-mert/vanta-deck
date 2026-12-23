// Run with `pnpm test`: what the UI works out from the copies of one game.
import assert from "node:assert/strict";
import { test } from "node:test";
import { cardSource, copiesRow, oncePerGame, playtimeOfPlayed, shownOrigin } from "../src/lib/copies.ts";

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

const about = (over) => ({ group: "f", twin: true, parts: [], joined: [], offered: [], apart: [], ...over });
const other = (node, over = {}) => ({ node, title: "Hades", source: "steam", removed: false, secs: 7200, ...over });

test("the card names a store always, a repack only beside another copy", () => {
  const game = (store, origin, twin) => ({ store, origin, copies: twin === null ? null : about({ twin }) });
  assert.equal(cardSource(game("epic", null, null)), "epic");
  assert.equal(cardSource(game("steam", "dodi", true)), "steam", "linked to a store later");
  assert.equal(cardSource(game(null, "fitgirl", true)), "fitgirl");
  assert.equal(cardSource(game(null, null, true)), "other");
  assert.equal(cardSource(game(null, "fitgirl", false)), null, "only a removed copy");
  assert.equal(cardSource(game(null, "fitgirl", null)), null);
  assert.equal(shownOrigin(game(null, "fitgirl", true)), "fitgirl");
  assert.equal(shownOrigin(game(null, null, true)), null, "not known: the page says nothing");
  assert.equal(shownOrigin(game("steam", "dodi", true)), null);
  assert.equal(shownOrigin(game(null, "fitgirl", false)), null);
});

test("an open question comes first, then what is added up, then what is kept apart", () => {
  assert.equal(copiesRow(null), null);
  assert.equal(copiesRow(about({})), null, "nothing was asked or answered");

  const steam = other("steam:1");
  const all = about({ offered: [steam], joined: ["k"], parts: [{ source: "steam", removed: false, secs: 1 }], apart: ["x"] });
  assert.deepEqual(copiesRow(all), { kind: "offer", copies: [steam], removedSecs: null, others: ["steam:1"] });
  assert.deepEqual(copiesRow({ ...all, offered: [] }), { kind: "joined", parts: all.parts, others: ["k"] });
  assert.deepEqual(copiesRow({ ...all, offered: [], joined: [] }), { kind: "apart", others: ["x"] });
});

test("one button is about every copy that is offered", () => {
  const row = copiesRow(about({ offered: [other("steam:1"), other("d", { source: "dodi", removed: true })] }));
  assert.deepEqual([row.others, row.removedSecs], [["steam:1", "d"], null]);
});

test("the time in a removed copy is named when there is some", () => {
  const removed = (secs) => copiesRow(about({ offered: [other("k", { removed: true, secs })] })).removedSecs;
  assert.equal(removed(43_500), 43_500);
  assert.equal(removed(59), null);
  assert.equal(copiesRow(about({ offered: [other("k")] })).removedSecs, null, "still in the library");
});
