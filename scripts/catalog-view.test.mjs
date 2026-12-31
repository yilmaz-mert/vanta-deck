// Run with `pnpm test`: the catalog view's pure rules (filters, paging, magnet routing, lazy covers).
import assert from "node:assert/strict";
import { test } from "node:test";
import {
  buildQuery,
  cardAction,
  changeFilter,
  coversToAsk,
  cyclePick,
  DEFAULT_FILTER,
  MAX_COVER_TITLES,
  PAGE_SIZE,
  pageCount,
  pageWindow,
  pageWithin,
  visibleSources,
  withCover,
} from "../src/features/catalog/catalog-view.ts";
import { startAtNewest, useCatalogPage } from "../src/features/catalog/catalog-page.ts";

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
  installedBytes: null,
  hasMagnet: true,
  directHosts: [],
  uploadTs: 1_700_000_000,
  coverPath: null,
  coverChecked: false,
  libraryMatch: "none",
  ...over,
});

test("the query carries trimmed words, the filters and a fixed page size", () => {
  const q = buildQuery({ text: "  hollow   knight ", picks: { 3: "only" }, sort: "size_desc", page: 2 }, [1, 3]);
  assert.deepEqual(q, { query: "hollow knight", sourceIds: [3], sort: "size_desc", page: 2, limit: PAGE_SIZE });
  assert.equal(buildQuery({ ...DEFAULT_FILTER, page: 0 }, []).page, 1);
  assert.equal(buildQuery({ ...DEFAULT_FILTER, page: Number.NaN }, []).page, 1);
  assert.equal(buildQuery(DEFAULT_FILTER, [1]).query, "", "blank = newest of everything");
});

test("changing a filter goes back to page 1", () => {
  const onPage4 = { ...DEFAULT_FILTER, page: 4 };
  assert.equal(changeFilter(onPage4, { picks: { 2: "hide" } }).page, 1);
  assert.equal(changeFilter(onPage4, { text: "x" }).page, 1);
});

test('a source chip goes only → hidden → none, and "only" wins over "hide"', () => {
  const once = cyclePick({}, 2);
  const twice = cyclePick(once, 2);
  assert.deepEqual([once, twice, cyclePick(twice, 2)], [{ 2: "only" }, { 2: "hide" }, {}]);
  assert.equal(visibleSources([1, 2, 3], {}), null, "nothing is filtered");
  assert.deepEqual(visibleSources([1, 2, 3], { 2: "hide" }), [1, 3]);
  assert.deepEqual(visibleSources([1, 2, 3], { 1: "only", 2: "hide", 3: "only" }), [1, 3]);
  assert.deepEqual(visibleSources([1], { 1: "hide" }), [], "everything is hidden");
  assert.equal(visibleSources([1], { 9: "only" }), null, "a switched-off source counts for nothing");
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

const { addAll, notAdded, parseAddresses } = await import("../src/features/catalog/bulk-add.ts");

test("suggested catalogs: only the ones not added yet, in the list's order", () => {
  const list = [{ url: "https://a.test/1.json" }, { url: "https://a.test/2.json" }, { url: "https://a.test/3.json" }];
  assert.deepEqual(notAdded(list, [{ url: "https://a.test/2.json" }]), [list[0], list[2]]);
  assert.deepEqual(notAdded(list, []), list);
  assert.deepEqual(notAdded([], [{ url: "https://a.test/1.json" }]), []);
});

test("pasted addresses: one per line, blank lines and repeats dropped", () => {
  const text = "  https://a.example.com/x.json\r\n\r\nhttps://b.example.com/y.json\nhttps://a.example.com/x.json\n";
  assert.deepEqual(parseAddresses(text), ["https://a.example.com/x.json", "https://b.example.com/y.json"]);
  assert.deepEqual(parseAddresses(" \n "), []);
});

test("addresses are added in turn and a failing one does not stop the rest", async () => {
  const log = [];
  let open = 0;
  const add = async (url) => {
    assert.equal(++open, 1, "never two at once");
    log.push(url);
    await new Promise((resolve) => setTimeout(resolve, 1));
    open -= 1;
    if (url === "b") throw new Error("bad");
  };
  const started = [];
  const result = await addAll(["a", "b", "c"], add, (e) => e.message, (i) => started.push(i));
  assert.deepEqual(log, ["a", "b", "c"]);
  assert.deepEqual(started, [0, 1, 2]);
  assert.deepEqual(result, { added: 2, failed: [{ url: "b", message: "bad" }] });
});

test("with only the first on, the first address that is added is told so, even after a failure", async () => {
  const seen = [];
  const add = async (url, first) => {
    seen.push([url, first]);
    if (url === "a") throw new Error("bad");
  };
  const result = await addAll(["a", "b", "c"], add, (e) => e.message);
  assert.deepEqual(seen, [["a", true], ["b", true], ["c", false]]);
  assert.equal(result.added, 2);
});

test("a list that got shorter shows its last page, not an empty one", () => {
  assert.equal(pageWithin(9, 100), 5, "100 games are 5 pages");
  assert.equal(pageWithin(3, 100), 3);
  assert.equal(pageWithin(5, 100), 5);
  assert.equal(pageWithin(9, 0), 1, "nothing at all: page 1 says so");
});

test("the page keeps its search, sources, order and page until a list of the newest is followed", () => {
  const { setText, change, search, goTo } = useCatalogPage.getState();
  const filter = () => useCatalogPage.getState().filter;
  change({ picks: { 2: "hide" }, sort: "title" });
  setText(" hollow ");
  assert.equal(filter().text, "", "still typing");
  search();
  goTo(3);
  // The page opened again: the field has what was searched for, nothing goes back to page 1.
  const left = filter();
  search();
  assert.equal(filter(), left, "the same words are no new search");
  assert.deepEqual(filter(), { text: "hollow", picks: { 2: "hide" }, sort: "title", page: 3 });
  assert.equal(useCatalogPage.getState().text, " hollow ");
  setText("knight");
  search();
  assert.equal(filter().page, 1);
  startAtNewest();
  assert.deepEqual([useCatalogPage.getState().text, filter()], ["", DEFAULT_FILTER]);
});

const { firstRead, toolShare } = await import("../src/features/catalog/catalog-view.ts");
const own = { id: 1, enabled: true, lastError: null };
const json = { id: 2, enabled: true, lastError: null };
const unread = { sourceId: 1, ready: false, step: null };

test("the first reading stands in place of the list until it is done", () => {
  assert.equal(firstRead([own], unread), "running");
  assert.equal(firstRead([own], { ...unread, step: { phase: "reading", posts: 3, total: 9 } }), "running");
  assert.equal(firstRead([own], { ...unread, ready: true }), null);
  assert.equal(firstRead([own], null), null);
});

test("a failed first reading says so, and is running again once it is tried again", () => {
  const failed = { ...own, lastError: "x" };
  assert.equal(firstRead([failed], unread), "failed");
  assert.equal(firstRead([failed], { ...unread, step: { phase: "downloading", posts: 0, total: null } }), "running");
});

test("a JSON catalog that is on keeps the list, one that is off does not", () => {
  assert.equal(firstRead([own, json], unread), null);
  assert.equal(firstRead([own, { ...json, enabled: false }], unread), "running");
  assert.equal(firstRead([{ ...own, enabled: false }, json], unread), null);
  assert.equal(firstRead([{ ...own, enabled: false }], unread), null);
});

test("how far the tool is: only while the site said how much there is, and never past the end", () => {
  assert.equal(toolShare(null), null);
  assert.equal(toolShare({ phase: "downloading", posts: 0, total: null }), null);
  assert.equal(toolShare({ phase: "reading", posts: 40, total: null }), null);
  assert.equal(toolShare({ phase: "reading", posts: 0, total: 0 }), null);
  assert.equal(toolShare({ phase: "reading", posts: 25, total: 100 }), 0.25);
  assert.equal(toolShare({ phase: "reading", posts: 120, total: 100 }), 1);
  assert.equal(toolShare({ phase: "storing", posts: 0, total: null }), 1);
});
