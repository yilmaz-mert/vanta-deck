// Run with `pnpm test`: the folder map's layout, which entries get a box, and what kind each is.
import assert from "node:assert/strict";
import { test } from "node:test";
import { labelSize, mapEntries, mapKind, mapTone, nests, squarify } from "../src/features/maintenance-hub/treemap.ts";

const items = (values) => values.map((value, item) => ({ item, value }));

test("boxes fill the space exactly, in proportion, without spilling over", () => {
  const values = [290, 56, 36, 29, 18, 15, 13, 12, 7, 4, 2, 0.5];
  const tiles = squarify(items(values), 900, 440);
  assert.equal(tiles.length, values.length);
  const total = values.reduce((s, v) => s + v, 0);
  const area = tiles.reduce((s, t) => s + t.w * t.h, 0);
  assert.ok(Math.abs(area - 900 * 440) < 1e-6, `${area}`);
  for (const t of tiles) {
    assert.ok(t.x >= -1e-9 && t.y >= -1e-9 && t.x + t.w <= 900 + 1e-6 && t.y + t.h <= 440 + 1e-6, JSON.stringify(t));
    assert.ok(Math.abs((t.w * t.h) / (900 * 440) - values[t.item] / total) < 1e-9, "area follows the value");
  }
  assert.equal(tiles[0].item, 0, "the biggest first, top left");
  assert.deepEqual([tiles[0].x, tiles[0].y], [0, 0]);
});

test("boxes stay close to square", () => {
  const tiles = squarify(items([6, 6, 4, 3, 2, 2, 1]), 600, 400);
  const worst = Math.max(...tiles.map((t) => Math.max(t.w / t.h, t.h / t.w)));
  assert.ok(worst < 3, `${worst}`);
});

test("nothing to lay out lays out nothing", () => {
  assert.deepEqual(squarify(items([0, -1]), 100, 100), []);
  assert.deepEqual(squarify(items([5]), 0, 100), []);
});

test("small entries add up to one box", () => {
  const entries = [{ bytes: 1000 }, { bytes: 10 }, { bytes: 3 }, { bytes: 0 }, { bytes: 2 }];
  const { shown, rest } = mapEntries(entries, 36, 0.004);
  assert.deepEqual(shown.map((e) => e.bytes), [1000, 10]);
  assert.deepEqual(rest, { count: 2, bytes: 5 }, "zero-byte entries are not boxes at all");
  assert.equal(mapEntries([{ bytes: 5 }, { bytes: 4 }, { bytes: 3 }], 2).rest?.count, 1, "at most `max` boxes");
  assert.equal(mapEntries([{ bytes: 5 }]).rest, null);
});

test("a game's folder, one that holds games and one inside a game are games; the downloads are downloads", () => {
  const games = ["D:\\Games\\Hades II", "C:\\Program Files (x86)\\Steam\\steamapps\\common\\Celeste\\"];
  const downloads = "D:\\Games\\İndirilenler";
  const dir = (path) => ({ path, isDir: true });
  assert.equal(mapKind(dir("D:\\Games"), games, downloads), "games", "holds a game (and the downloads): games first");
  assert.equal(mapKind(dir("d:\\games\\hades ii"), games, downloads), "games", "case does not matter");
  assert.equal(mapKind(dir("D:\\Games\\Hades II\\Content"), games, downloads), "games");
  assert.equal(mapKind(dir("C:\\Program Files (x86)"), games, downloads), "games");
  assert.equal(mapKind(dir("D:\\Games\\İndirilenler"), games, downloads), "downloads");
  assert.equal(mapKind(dir("D:\\Games\\Hades"), games, downloads), "other", "a name that only starts the same is not the game");
  assert.equal(mapKind(dir("C:\\Users"), games, null), "other");
  assert.equal(mapKind({ path: "D:\\Games\\Hades II\\game.exe", isDir: false }, games, downloads), "games");
  assert.equal(mapKind({ path: "D:\\Games\\notes.txt", isDir: false }, games, downloads), "other", "a file beside the games is not one");
});

test("the tone steps with the share", () => {
  assert.deepEqual([0.5, 0.15, 0.1, 0.05, 0.01].map(mapTone), [0, 0, 1, 1, 2]);
});

test("labels grow with the box", () => {
  assert.deepEqual([labelSize(300, 200), labelSize(150, 60), labelSize(60, 30), labelSize(40, 20)], ["big", "medium", "small", "none"]);
});

test("only a big folder with things inside opens up in the map", () => {
  const inside = { isDir: true, children: [{ bytes: 5 }, { bytes: 3 }] };
  assert.equal(nests(inside, 0.8, 600, 400), true);
  assert.equal(nests(inside, 0.1, 600, 400), false, "a small share");
  assert.equal(nests(inside, 0.8, 200, 400), false, "too narrow to read");
  assert.equal(nests({ isDir: true, children: [{ bytes: 5 }, { bytes: 0 }] }, 0.8, 600, 400), false, "one child is no map");
  assert.equal(nests({ isDir: false, children: [] }, 0.8, 600, 400), false);
});
