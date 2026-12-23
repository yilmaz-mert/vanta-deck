// Run with `pnpm test`: the SteamGridDB suggestion and what is pasted into its window.
import assert from "node:assert/strict";
import { test } from "node:test";
import { inPlaces, notLookedFor, notTaken, readPaste, suggestedCovers } from "../src/lib/cover-key.ts";

const KEY = "7f3a9c21d84e5b607f3a9c21d84e5b60";

test("a key is found in what was copied along with it", () => {
  for (const text of [KEY, `  ${KEY}\r\n`, `API Key: "${KEY}"`, `${KEY} ${KEY}`, KEY.toUpperCase()]) {
    const paste = readPaste(text);
    assert.equal(paste.is, "key", text);
    assert.equal(paste.key.toLowerCase(), KEY);
  }
});

test("a paste without a key says what it is instead", () => {
  assert.deepEqual(readPaste(" \n"), { is: "empty" });
  assert.deepEqual(readPaste("https://www.steamgriddb.com/profile/preferences/api"), { is: "link" });
  assert.deepEqual(readPaste("steamgriddb.com/profile"), { is: "link" });
  assert.deepEqual(readPaste("K7QF2"), { is: "steamCode" });
  assert.deepEqual(readPaste("AAAAA-BBBBB-CCCC1"), { is: "steamCode" });
  assert.deepEqual(readPaste(KEY.slice(0, 31)), { is: "length", length: 31 });
  assert.deepEqual(readPaste(KEY + KEY), { is: "length", length: 64 });
  assert.deepEqual(readPaste("merhaba dünya"), { is: "other" });
  assert.deepEqual(readPaste(`${KEY} ${KEY.replace("7", "8")}`), { is: "other" }, "which of two keys?");
});

test("only SteamGridDB's own refusal blames the key", () => {
  assert.equal(notTaken("sgdb.keyRefused"), "refused");
  assert.equal(notTaken("sgdb.unreachable"), "offline");
  assert.equal(notTaken("sgdb.busy"), "busy");
  assert.equal(notTaken("sgdb.keyNotStored"), "notStored");
  assert.equal(notTaken(null), "busy");
});

test("the suggestion waits for two games that were looked for in vain", () => {
  const now = { keyStored: false, looking: false, closed: false };
  const bare = { coverPath: null, artLooked: true };
  const fresh = { coverPath: null, artLooked: false };
  const covered = { coverPath: "a.png", artLooked: true };
  assert.equal(suggestedCovers([bare, covered], now), 0);
  assert.equal(suggestedCovers([bare, covered, bare], now), 2);
  assert.equal(suggestedCovers([bare, fresh, fresh], now), 0, "just added: their covers may still come");
  for (const off of [{ keyStored: true }, { keyStored: null }, { looking: true }, { closed: true }]) {
    assert.equal(suggestedCovers([bare, bare], { ...now, ...off }), 0);
  }
});

test("a run that broke off left every missing cover unasked", () => {
  assert.equal(notLookedFor(null, 3), 3);
  assert.equal(notLookedFor({ failed: 0 }, 2), 0);
  assert.equal(notLookedFor({ failed: 5 }, 2), 2, "the rest failed on another picture");
});

test("every missing cover can be reached to be picked, also those beyond the places", () => {
  const game = (id, coverPath) => ({ id, coverPath });
  const games = [game("a", "a.png"), game("b", null), game("c", "c.png"), game("d", null), game("e", "e.png")];
  const ids = (list) => list.map((g) => g.id).join("");
  assert.equal(ids(inPlaces(games, 3, false)), "abc", "nothing moves while they come");
  assert.equal(ids(inPlaces(games, 3, true)), "dbc", "the others keep their places");
  assert.equal(ids(inPlaces([game("a", null), ...games.slice(1)], 3, true)), "abd");
});
