// Run with `pnpm test`: the catalog view's pure rules (filters, paging, magnet routing, lazy covers).
import assert from "node:assert/strict";
import { test } from "node:test";
import {
  buildQuery,
  cardAction,
  changeFilter,
  coversToAsk,
  DEFAULT_FILTER,
  initialMode,
  MAX_COVER_TITLES,
  PAGE_SIZE,
  pageCount,
  pageWindow,
  withCover,
} from "../src/features/catalog/catalog-view.ts";

const item = (id, over = {}) => ({
  id,
  sourceId: 1,
  sourceName: "A",
  title: `Game ${id} (v1.0) [Repack]`,
  cleanTitle: `Game ${id}`,
  coverKey: `game ${id}`,
  versionHint: "v1.0",
  fileSize: "1 GB",
  fileSizeBytes: 1_073_741_824,
  hasMagnet: true,
  directHosts: [],
  uploadTs: 1_700_000_000,
  coverPath: null,
  coverChecked: false,
  libraryMatch: "none",
  ...over,
});

test("the query carries trimmed words, the filters and a fixed page size", () => {
  const q = buildQuery({ text: "  hollow   knight ", sourceId: 3, onlyMagnet: true, sort: "size_desc", page: 2 });
  assert.deepEqual(q, { query: "hollow knight", sourceId: 3, onlyMagnet: true, sort: "size_desc", page: 2, limit: PAGE_SIZE });
  assert.equal(buildQuery({ ...DEFAULT_FILTER, page: 0 }).page, 1);
  assert.equal(buildQuery({ ...DEFAULT_FILTER, page: Number.NaN }).page, 1);
  assert.equal(buildQuery(DEFAULT_FILTER).query, "", "blank = newest of everything");
});

test("changing a filter goes back to page 1", () => {
  const onPage4 = { ...DEFAULT_FILTER, page: 4 };
  assert.equal(changeFilter(onPage4, { onlyMagnet: true }).page, 1);
  assert.equal(changeFilter(onPage4, { sourceId: 2 }).sourceId, 2);
  assert.equal(changeFilter(onPage4, { text: "x" }).page, 1);
});

test("pages and the pager window", () => {
  assert.equal(pageCount(0), 1);
  assert.equal(pageCount(24), 1);
  assert.equal(pageCount(25), 2);
  assert.equal(pageCount(6_001), 251);
  assert.deepEqual(pageWindow(1, 10), [1, 2, 3, 4, 5]);
  assert.deepEqual(pageWindow(6, 10), [4, 5, 6, 7, 8]);
  assert.deepEqual(pageWindow(10, 10), [6, 7, 8, 9, 10]);
  assert.deepEqual(pageWindow(2, 3), [1, 2, 3]);
  assert.deepEqual(pageWindow(1, 1), [1]);
});

test("a magnet goes to the torrent dialog; without one the card offers its links", () => {
  assert.equal(cardAction({ hasMagnet: true, directHosts: ["files.example.com"] }), "torrent");
  assert.equal(cardAction({ hasMagnet: false, directHosts: ["files.example.com"] }), "links");
  assert.equal(cardAction({ hasMagnet: false, directHosts: [] }), "none");
});

test("covers are asked once per title, only for unknown ones, one call at a time", () => {
  const asked = new Set();
  const page = [
    item(1),
    item(2, { coverChecked: true }),
    item(3, { coverPath: "C:/x.jpg", coverChecked: true }),
    item(4, { coverKey: "game 1", cleanTitle: "Game 1" }),
    item(5),
  ];
  assert.deepEqual(coversToAsk(page, asked), ["Game 1", "Game 5"]);
  assert.deepEqual(coversToAsk(page, asked), [], "not asked twice");
  const many = Array.from({ length: 40 }, (_, i) => item(100 + i));
  assert.equal(coversToAsk(many, new Set()).length, MAX_COVER_TITLES);
});

test("a finished cover reaches every card of that title", () => {
  const list = [item(1), item(2, { coverKey: "game 1" }), item(3)];
  const next = withCover(list, { key: "game 1", imagePath: "C:/c.jpg" });
  assert.deepEqual(
    next.map((i) => [i.coverPath, i.coverChecked]),
    [["C:/c.jpg", true], ["C:/c.jpg", true], [null, false]],
  );
  assert.equal(withCover(list, { key: "nope", imagePath: null }), list, "same list when nothing matches");
  assert.deepEqual(withCover(list, { key: "game 3", imagePath: null })[2].coverChecked, true, "looked up, none");
});

test("the catalog leads once it has a source", () => {
  assert.equal(initialMode(1, 3), "catalog");
  assert.equal(initialMode(0, 0), "catalog", "empty state points to Settings");
  assert.equal(initialMode(0, 2), "rss", "only RSS sources so far");
});
