// Run with `pnpm test`: the shared download counts, the progress bars' states and the accent's contrast.
import assert from "node:assert/strict";
import { test } from "node:test";
import { accentColors, contrast, darkenedFor } from "../src/lib/contrast.ts";
import { en } from "../src/i18n/en/index.ts";
import { tr } from "../src/i18n/tr/index.ts";
import { installBarState, installRatio, isInstalling, longestLeft, neverLoaded, rowBarState, rowRatio, shownWork, summarizeDownloads, totalShare } from "../src/lib/torrent-summary.ts";

const row = (id, status, extra = {}) => ({ id, status, downloadSpeed: 0, progressBytes: 10, totalBytes: 100, progressKnown: true, ...extra });

test("every screen counts the same: running, failed, paused and seeding apart", () => {
  const rows = [
    row(1, "paused"),
    row(2, "checking"),
    row(3, "downloading", { downloadSpeed: 300 }),
    row(4, "downloading", { downloadSpeed: 50 }),
    row(5, "error"),
    row(6, "seeding", { downloadSpeed: 7 }),
    row(7, "completed"),
  ];
  const s = summarizeDownloads(rows);
  assert.deepEqual([s.active, s.failed, s.paused, s.seeding, s.speed], [3, 1, 1, 1, 350], "a checked one counts as active, a seeding one does not");
  assert.equal(s.lead.id, 3, "one that downloads is named before one being checked");
  assert.deepEqual(summarizeDownloads(null), { active: 0, seeding: 0, paused: 0, failed: 0, speed: 0, lead: null });
});

test("the download named is the one that needs eyes: running, failed, paused; never a finished one", () => {
  const lead = (...rows) => summarizeDownloads(rows).lead?.id ?? null;
  assert.equal(lead(row(1, "paused"), row(2, "error"), row(3, "checking")), 3);
  assert.equal(lead(row(1, "paused"), row(2, "error")), 2);
  assert.equal(lead(row(1, "paused")), 1);
  assert.equal(lead(row(1, "seeding"), row(2, "completed")), null);
});

test("a saved download that never got into the engine is told from one that stopped", () => {
  assert.deepEqual(["driveMissing", "notLoaded", "diskFull", "other", null].map((error) => neverLoaded({ error })), [true, true, false, false, false]);
});

test("a download's bar: its share, or nothing when nobody knows", () => {
  assert.equal(rowRatio(row(1, "downloading")), 0.1);
  assert.equal(rowRatio(row(1, "downloading", { progressBytes: 200 })), 1);
  assert.equal(rowRatio(row(1, "checking", { progressBytes: 0, totalBytes: 0 })), 0);
  assert.equal(rowRatio(row(1, "error", { progressKnown: false })), null);
  assert.deepEqual(["checking", "downloading", "paused", "error", "seeding"].map((status) => rowBarState({ status })), ["neutral", "normal", "muted", "error", "normal"]);
});

test("an install's bar is neutral while files are checked and muted once it is stopping", () => {
  const run = (extra) => ({ phase: "running", percent: null, stage: "installing", cancelRequested: false, ...extra });
  assert.equal(installRatio(run({})), null);
  assert.equal(installRatio(run({ percent: 42.5 })), 0.425);
  assert.equal(installBarState(run({})), "normal");
  assert.equal(installBarState(run({ stage: "verifying" })), "neutral");
  assert.equal(installBarState(run({ stage: "checking", cancelRequested: true })), "muted");
  assert.equal(isInstalling(null), false);
  assert.equal(isInstalling(run({})), true);
  assert.equal(isInstalling(run({ phase: "completed" })), false);
});

test("one row shows what the taskbar button does: the install before the downloads", () => {
  const install = (extra) => ({ phase: "running", engine: "arc", percent: 42, stage: "installing", cancelRequested: false, ...extra });
  const rows = [
    row(1, "downloading", { progressBytes: 10, totalBytes: 100 }),
    row(2, "downloading", { progressBytes: 290, totalBytes: 300 }),
    row(3, "paused", { progressBytes: 0, totalBytes: 500 }),
    row(4, "error"),
  ];
  const downloads = { kind: "download", state: "normal", ratio: 0.75, beside: null };
  assert.deepEqual(shownWork(rows, null), downloads, "one share of all their bytes, as in torrent/taskbar.rs");
  assert.deepEqual(shownWork(rows, install()), { kind: "install", state: "normal", ratio: 0.42, beside: 0.75 });
  assert.deepEqual(shownWork(null, install({ cancelRequested: true })), { kind: "install", state: "muted", ratio: 0.42, beside: null });
  assert.deepEqual(shownWork(rows, install({ phase: "completed" })), downloads);

  const wizard = install({ engine: "wizard", percent: null });
  assert.deepEqual(shownWork(rows, wizard), downloads, "it says nothing about itself: the download does");
  assert.deepEqual(shownWork([row(1, "paused")], wizard), { kind: "install", state: "normal", ratio: null, beside: null });

  assert.deepEqual(shownWork([row(1, "checking"), row(2, "paused")], null), { kind: "download", state: "neutral", ratio: null, beside: null });
  assert.equal(shownWork([row(1, "downloading", { progressKnown: false })], null).ratio, null);
  assert.equal(shownWork([row(1, "paused"), row(2, "error"), row(3, "seeding")], null), null, "nothing runs");
  assert.equal(shownWork(null, null), null);
});

test("a picked accent is darkened on light surfaces only as far as reading it takes", () => {
  const latte = ["#e6e9ef", "#eff1f5", "#e1e5ec"];
  for (const accent of ["#7c6cff", "#3b82f6", "#14b8a6", "#22c55e", "#f59e0b", "#f43f5e", "#ffffff"]) {
    const ink = darkenedFor(accent, latte);
    assert.ok(latte.every((b) => contrast(ink, b) >= 4.5), `${accent} → ${ink}`);
  }
  assert.equal(darkenedFor("#1d4ed8", latte), "#1d4ed8", "dark enough already: as picked");
  assert.ok(latte.every((b) => contrast("#8f5200", b) >= 4.5), "Latte's warning text");
  for (const accent of ["#7c6cff", "#3b82f6", "#14b8a6", "#22c55e", "#f59e0b", "#f43f5e", "#ffffff", "#000000"]) {
    for (const [surfaces, dark] of [[latte, false], [["#1d222c", "#252b37", "#2f3746"], true]]) {
      const c = accentColors(accent, surfaces, dark);
      assert.ok(contrast(c.onFill, c.fill) >= 4.5, `${accent}: label on ${c.fill}`);
      assert.ok(contrast(c.onFill, c.fillHover) >= 4.5, `${accent}: hover`);
      assert.ok(surfaces.every((b) => contrast(c.ink, b) >= 3 && contrast(c.control, b) >= 3), `${accent}: ring and switch`);
    }
  }
  const amber = accentColors("#f59e0b", latte, false);
  assert.equal(amber.fill, "#f59e0b", "two tones: the fill stays bright, the ink is deep");
  assert.ok(contrast(amber.onFill, amber.fill) >= 7 && amber.ink !== amber.fill);
  assert.equal(accentColors("#f43f5e", latte, false).onFill, "#ffffff", "close to readable: darkened, the label stays white");
});

test("the total of the downloads: the share the sidebar shows, and the time until the last is here", () => {
  const rows = [row(1, "downloading", { etaSecs: 60, progressBytes: 30 }), row(2, "downloading", { etaSecs: 8_760 }), row(3, "paused", { etaSecs: null, progressBytes: 90 })];
  assert.equal(totalShare(rows), shownWork(rows, null).ratio);
  assert.equal(longestLeft(rows), 8_760, "a paused one is not waited for");
  assert.equal(longestLeft([...rows, row(4, "downloading", { etaSecs: null })]), null, "one that nobody can tell");
  assert.equal(longestLeft([...rows, row(4, "checking", { etaSecs: null })]), null);
  assert.equal(longestLeft([row(1, "paused", { etaSecs: null })]), null);
  // While none runs the line keeps its figure: what waits to go on.
  assert.equal(totalShare([row(1, "paused", { progressBytes: 40 }), row(2, "seeding", { progressBytes: 100 })]), 0.4);
  assert.equal(totalShare([row(1, "seeding")]), null);
  assert.equal(totalShare([row(1, "paused", { progressBytes: 90 }), row(2, "checking")]), null, "a check counts what it has read");
});

test("the counts name only what there is", () => {
  assert.equal(tr.torrent.page.summary(2, 0, 0, 0), "2 sürüyor");
  assert.equal(tr.torrent.page.summary(2, 1, 1, 1), "2 sürüyor, 1 paylaşılıyor, 1 duraklatıldı, 1 hatalı");
  assert.equal(en.torrent.page.summary(0, 0, 3, 0), "3 paused");
});
