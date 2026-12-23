// Run with `pnpm test`: which game stands in front in the tray panel, which ones on its shelf, and what it says about the work under them.
import assert from "node:assert/strict";
import { test } from "node:test";
import { bringForward, lastGame, modePausedDownloads, modeSentence, panelWork, playingGame, shelfGames } from "../src/features/tray/tray-view.ts";
import { en } from "../src/i18n/en/index.ts";
import { tr } from "../src/i18n/tr/index.ts";
import { summarizeDownloads } from "../src/lib/torrent-summary.ts";

const game = (id, lastPlayedAt, addedAt = 0, copies = null) => ({ id, title: id, lastPlayedAt, addedAt, totalPlaytimeSecs: 0, copies });
const ids = (games) => games.map((g) => g.id);

test("in front: the game that has run longest, else the last played, else the newest", () => {
  const games = [game("a", 100), game("b", 300), game("c", 200), game("d", null, 900)];
  assert.equal(playingGame(games, { c: 1000, a: 900 })?.game.id, "a");
  assert.equal(playingGame(games, {}), null);
  assert.equal(lastGame(games)?.id, "b", "a new one does not push the last played away");
  assert.equal(lastGame([game("x", null, 5), game("y", null, 9)])?.id, "y");
  assert.equal(lastGame([]), null);
});

test("the shelf: running games, then what was played or added last; never the one in front", () => {
  const games = [game("a", 100), game("b", 300), game("c", 200), game("new", null, 250), game("e", 50), game("f", 40)];
  assert.deepEqual(ids(shelfGames(games, {}, games[1])), ["new", "c", "a", "e"]);
  assert.deepEqual(ids(shelfGames(games, { f: 1 }, games[1])), ["f", "new", "c", "a"]);
  assert.deepEqual(ids(shelfGames([games[0]], {}, games[0])), []);
});

test("a folder scan does not empty the shelf of the played games", () => {
  const scanned = ["n1", "n2", "n3", "n4", "n5"].map((id, i) => game(id, null, 1000 + i));
  const games = [game("a", 100), game("b", 300), game("c", 200), ...scanned];
  assert.deepEqual(ids(shelfGames(games, {}, games[1])), ["n5", "n4", "c", "a"]);
  // Nothing else to show: the new ones fill it.
  assert.deepEqual(ids(shelfGames([games[0], ...scanned], {}, games[0])), ["n5", "n4", "n3", "n2"]);
});

test("joined copies stand once, and not beside the copy in front", () => {
  const copies = { group: "s" };
  const [steam, fitgirl, other] = [game("s", 300, 0, copies), game("f", 200, 0, copies), game("o", 100)];
  assert.deepEqual(ids(shelfGames([steam, fitgirl, other], {}, steam)), ["o"]);
  assert.deepEqual(ids(shelfGames([steam, fitgirl, other], {}, other)), ["s"]);
  assert.deepEqual(ids(shelfGames([steam, fitgirl, other], { f: 1 }, steam)), ["f", "o"], "a running copy is never hidden");
});

test("a picked game changes places with the one in front; one that is gone changes nothing", () => {
  const [a, b, c] = [game("a"), game("b"), game("c")];
  const swapped = bringForward(a, [b, c], "c");
  assert.equal(swapped.front.id, "c");
  assert.deepEqual(ids(swapped.shelf), ["b", "a"]);
  assert.deepEqual(bringForward(a, [b, c], "x"), { front: a, shelf: [b, c] });
  assert.deepEqual(bringForward(a, [b, c], null), { front: a, shelf: [b, c] });
});

const row = (status, extra = {}) => ({ id: 1, name: "Blue Prince [Repack]", status, progressBytes: 50, totalBytes: 100, progressKnown: status !== "error", downloadSpeed: 10, etaSecs: 60, ...extra });
const install = { name: "Hades II", phase: "running", engine: "arc", percent: 61, stage: "installing", etaSecs: 130, cancelRequested: false };
const work = (rows, running = null, byMode = false) => panelWork(summarizeDownloads(rows), running, byMode);

test("the work: an install before the downloads, and only the numbers that are its own", () => {
  const both = work([row("downloading"), row("paused")], install);
  assert.deepEqual([both.kind, both.word, both.ratio, both.etaSecs, both.speed, both.others, both.action], ["install", "installing", 0.61, 130, null, 1, null]);
  assert.equal(work([], { ...install, phase: "completed" }), null);
  const stopping = work([], { ...install, cancelRequested: true });
  assert.deepEqual([stopping.word, stopping.state, stopping.etaSecs], ["stopping", "muted", null]);
  const wizard = work([], { ...install, engine: "wizard", percent: null, etaSecs: null });
  assert.deepEqual([wizard.word, wizard.ratio, wizard.state], ["wizard", null, "normal"]);
});

test("the downloads: what the one named does, how many more there are, and what its word does", () => {
  const two = work([row("downloading"), row("downloading")]);
  assert.deepEqual([two.name, two.word, two.speed, two.others, two.action], ["Blue Prince", "downloading", 20, 1, "pause"]);
  assert.equal(work([row("checking")]).word, "checking");
  const paused = work([row("paused")]);
  assert.deepEqual([paused.word, paused.state, paused.etaSecs, paused.speed, paused.action], ["paused", "muted", null, null, "resume"]);
  assert.equal(work([row("paused")], null, true).word, "pausedByMode");
  const failed = work([row("error")]);
  assert.deepEqual([failed.word, failed.ratio, failed.action], ["failed", null, null], "nothing to pause or resume");
  assert.equal(work([row("seeding")]), null);
  assert.equal(work([row("downloading", { name: "[Repack]" })]).name, "[Repack]", "a name is never emptied");
});

test("what game mode did is one sentence; what failed comes before it", () => {
  const settings = { fanProfile: "gaming", dpi: "light" };
  const view = (parts, on = true) => ({ on, settings, parts: parts.map(([part, outcome]) => ({ part, outcome })) });
  const all = view([["downloads", "applied"], ["power", "applied"], ["fans", "applied"], ["dpi", "applied"]]);
  assert.deepEqual(modeSentence(all, "running", tr), { failed: "", done: "İndirmeler durdu, güç planı yüksek, fan profili Oyun, DPI hafif" });
  assert.equal(modeSentence(all, "stopped", en).done, "Downloads paused, power plan high, fan profile Gaming");
  assert.deepEqual(modeSentence(view([["downloads", "untouched"], ["power", "failed"]]), null, tr), { failed: "Güç planı: Yapılamadı.", done: "" });
  assert.equal(modeSentence(view([["downloads", "untouched"]]), null, tr), null);
  assert.equal(modeSentence(view([["downloads", "applied"]], false), null, tr), null);
  assert.equal(modeSentence(null, null, tr), null);
  assert.equal(modePausedDownloads(all), true);
  assert.equal(modePausedDownloads(view([["downloads", "untouched"]])), false);
  assert.equal(modePausedDownloads(null), false);
});
