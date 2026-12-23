// Run with `pnpm test`: what the tray panel's "now" card holds and which games the list under it names.
import assert from "node:assert/strict";
import { test } from "node:test";
import { fitRows, lastGame, librarySummary, listGames, nowCard, playingGame } from "../src/features/tray/tray-view.ts";

const game = (id, lastPlayedAt, addedAt = 0, totalPlaytimeSecs = 0) => ({ id, title: id, lastPlayedAt, addedAt, totalPlaytimeSecs, copies: null });
const idle = { installing: false, downloads: false };

test("a running game takes the card; under it an install, else what game mode changed, else the downloads", () => {
  assert.deepEqual(nowCard({ playing: true, hasGames: true, work: idle, gameModeOn: false }), { top: "playing", below: null });
  assert.deepEqual(nowCard({ playing: true, hasGames: true, work: idle, gameModeOn: true }), { top: "playing", below: "gameMode" });
  // Game mode pauses the downloads: those paused ones do not push its list away.
  assert.deepEqual(nowCard({ playing: true, hasGames: true, work: { installing: false, downloads: true }, gameModeOn: true }), { top: "playing", below: "gameMode" });
  assert.deepEqual(nowCard({ playing: true, hasGames: true, work: { installing: false, downloads: true }, gameModeOn: false }), { top: "playing", below: "downloads" });
  assert.deepEqual(nowCard({ playing: true, hasGames: true, work: { installing: true, downloads: true }, gameModeOn: true }), { top: "playing", below: "install" });
});

test("without a game: the install, the downloads under it; the downloads alone; the last game; nothing", () => {
  assert.deepEqual(nowCard({ playing: false, hasGames: true, work: { installing: true, downloads: true }, gameModeOn: false }), { top: "install", below: "downloads" });
  assert.deepEqual(nowCard({ playing: false, hasGames: true, work: { installing: true, downloads: false }, gameModeOn: false }), { top: "install", below: null });
  assert.deepEqual(nowCard({ playing: false, hasGames: false, work: { installing: false, downloads: true }, gameModeOn: true }), { top: "downloads", below: null });
  assert.deepEqual(nowCard({ playing: false, hasGames: true, work: idle, gameModeOn: false }), { top: "idle", below: "summary" });
  assert.deepEqual(nowCard({ playing: false, hasGames: false, work: idle, gameModeOn: false }), { top: "empty", below: null });
});

test("the card counts the game that has run longest; the list names the others first, never the card's game", () => {
  const games = [game("a", 100), game("b", 300), game("c", 200), game("d", null, 50), game("e", null, 80)];
  const running = { c: 1000, d: 900 };
  assert.equal(playingGame(games, running)?.game.id, "d");
  assert.equal(playingGame(games, {}), null);
  assert.deepEqual(listGames(games, running, "d", 3).map((g) => g.id), ["c", "b", "a"]);
  assert.deepEqual(listGames(games, {}, "b", 9).map((g) => g.id), ["c", "a", "e", "d"]);
  assert.deepEqual(listGames(games, {}, null, 0), []);
  assert.equal(lastGame(games)?.id, "b");
  assert.equal(lastGame([game("x", null, 5), game("y", null, 9)])?.id, "y");
  assert.equal(lastGame([]), null);
});

test("the library's playtime and the games played in the last 7 days", () => {
  const now = 100 * 86_400;
  const games = [game("a", now - 3600, 0, 7200), game("b", now - 6 * 86_400, 0, 60), game("c", now - 8 * 86_400, 0, 600), game("d", null, 0, 0)];
  assert.deepEqual(librarySummary(games, now), { totalSecs: 7860, playedLastWeek: 2 });
  // Two joined copies both show the sum and are one game; the week asks each copy when it was played.
  const joined = [game("s", now - 9 * 86_400, 0, 9000), game("f", now - 60, 0, 9000)].map((g) => ({ ...g, copies: { group: "f" } }));
  assert.deepEqual(librarySummary([...games, ...joined], now), { totalSecs: 16_860, playedLastWeek: 3 });
  assert.deepEqual(librarySummary(joined.map((g) => ({ ...g, lastPlayedAt: now })), now), { totalSecs: 9000, playedLastWeek: 1 });
});

test("only whole rows fit", () => {
  assert.equal(fitRows(97, 48), 2);
  assert.equal(fitRows(95, 48), 1);
  // A subpixel short of two rows (a 1.25 scale) still holds two.
  assert.equal(fitRows(95.6, 48), 2);
  assert.equal(fitRows(47, 48), 0);
  assert.equal(fitRows(0, 48), 0);
  assert.equal(fitRows(-4, 48), 0);
  assert.equal(fitRows(Number.NaN, 48), 0);
});
