// Run with `pnpm test`: what main's page leaves for the next one when it goes to deep sleep.
import assert from "node:assert/strict";
import { test } from "node:test";
import { leave, readWoke } from "../src/app/woke.ts";

const PAGES = ["overview", "library", "downloads", "media"];
const on = (page, detailGameId = null, detailTitleId = null) => ({ page, detailGameId, detailTitleId });
const past = (id, extra = {}) => ({ id, tone: "info", title: `n${id}`, at: 1000 + id, seen: false, ...extra });

test("what is left reads back the same, through JSON", () => {
  const left = leave(on("library", "g7"), [past(2, { kind: "backup", subject: "Hades", lines: ["a"] }), past(1, { seen: true })], {});
  const back = readWoke(JSON.parse(JSON.stringify(left)), PAGES);
  assert.deepEqual(back, {
    page: "library",
    detailGameId: "g7",
    detailTitleId: null,
    history: [
      { id: 2, tone: "info", title: "n2", message: undefined, kind: "backup", subject: "Hades", aside: undefined, lines: ["a"], at: 1002, seen: false },
      { id: 1, tone: "info", title: "n1", message: undefined, kind: undefined, subject: undefined, aside: undefined, lines: undefined, at: 1001, seen: true },
    ],
    drafts: {},
  });
});

test("the page of a film is open again after the sleep", () => {
  const back = readWoke(JSON.parse(JSON.stringify(leave(on("media", null, "t3"), [], {}))), PAGES);
  assert.deepEqual([back?.page, back?.detailGameId, back?.detailTitleId], ["media", null, "t3"]);
  assert.equal(readWoke({ page: "media", detailTitleId: 7 }, PAGES)?.detailTitleId, null);
});

test("text typed and not saved yet is there again after the sleep", () => {
  const drafts = { g7: { launchArgs: "-dx12", notes: null }, g8: { launchArgs: null, notes: "Yama: 1.2" } };
  const back = readWoke(JSON.parse(JSON.stringify(leave(on("library", "g7"), [], drafts))), PAGES);
  assert.deepEqual(back?.drafts, drafts);
  const broken = { g1: { launchArgs: 3, notes: "a" }, g2: "x", g3: { launchArgs: null, notes: null }, g4: { launchArgs: null, notes: "b" } };
  assert.deepEqual(readWoke({ page: "library", drafts: broken }, PAGES)?.drafts, { g4: { launchArgs: null, notes: "b" } });
});

test("a notice's button does not cross: the notice does, without it", () => {
  const left = leave(on("overview"), [past(1, { action: { label: "Göster", run: () => {} } })], {});
  assert.equal("action" in left.history[0], false);
  assert.equal(readWoke(JSON.parse(JSON.stringify(left)), PAGES)?.history.length, 1);
});

test("nothing, or a page that is not there, wakes nothing", () => {
  for (const value of [undefined, null, 3, "library", {}, { page: "settings" }, { page: 5 }]) {
    assert.equal(readWoke(value, PAGES), null, JSON.stringify(value));
  }
});

test("a notice that does not read is left out, the rest stays", () => {
  const history = [past(1), { ...past(2), tone: "loud" }, { ...past(3), title: 7 }, { ...past(4), lines: [1] }, past(5)];
  const back = readWoke({ page: "downloads", detailGameId: 9, history }, PAGES);
  assert.deepEqual(back?.history.map((n) => n.id), [1, 5]);
  assert.equal(back?.detailGameId, null, "a game id is text");
  assert.deepEqual(readWoke({ page: "overview", history: "x" }, PAGES)?.history, []);
});
