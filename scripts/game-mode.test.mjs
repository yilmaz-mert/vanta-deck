// Run with `pnpm test`: game mode's words and states (Step 16.16) in both languages.
import assert from "node:assert/strict";
import { test } from "node:test";
import { dpiAvailable, fansAvailability, hasFailure, onFor, overlaps, partLines, shouldHold } from "../src/app/game-mode-view.ts";
import { en } from "../src/i18n/en/index.ts";
import { tr } from "../src/i18n/tr/index.ts";

const settings = (patch = {}) => ({ autoOnLaunch: false, pauseDownloads: true, highPerformance: true, fanProfile: "gaming", dpi: "leave", ...patch });
const view = (parts, patch = {}) => ({ on: true, source: "manual", since: 1000, settings: settings(), parts, highPerformanceAvailable: true, ...patch });
const running = { hardware: { status: "running", activeProfile: "balanced" }, dpi: "running" };
const applied = [
  { part: "downloads", outcome: "applied" },
  { part: "power", outcome: "applied" },
  { part: "fans", outcome: "applied" },
  { part: "dpi", outcome: "untouched" },
];

test("how long it has been on, in each language", () => {
  assert.equal(onFor({ since: 1000 }, 1000 + 12 * 60 + 40, tr.library.time), "12 dk");
  assert.equal(onFor({ since: 1000 }, 1000 + 65 * 60, tr.library.time), "1 sa 05 dk");
  assert.equal(onFor({ since: 1000 }, 1000 + 65 * 60, en.library.time), "1 h 05 min");
  assert.equal(onFor({ since: 1000 }, 990, tr.library.time), "0 dk", "a clock behind never goes negative");
  assert.equal(onFor(null, 5000, en.library.time), "0 min");
});

test("only a real failure is the amber dot", () => {
  assert.equal(hasFailure(view(applied)), false);
  assert.equal(hasFailure(view([{ part: "power", outcome: "skipped" }])), false, "a missing plan is skipped, not failed");
  assert.equal(hasFailure(view([{ part: "power", outcome: "failed" }])), true);
  assert.equal(hasFailure(view([{ part: "power", outcome: "failed" }], { on: false })), false, "off: nothing to show");
  assert.equal(hasFailure(null), false);
});

test("the chip's list says what each part did, then the held notices", () => {
  const lines = partLines(view(applied), running, tr.gameMode);
  assert.deepEqual(
    lines.map((l) => [l.part, l.tone, l.detail]),
    [
      ["downloads", "ok", "Duraklatıldı"],
      ["power", "ok", "Yüksek performans"],
      ["fans", "ok", "Oyun profili"],
      ["dpi", "idle", "Dokunulmadı"],
      ["notices", "ok", "Bekletiliyor"],
    ],
  );
  const failed = partLines(view([{ part: "power", outcome: "failed" }, { part: "downloads", outcome: "shared" }]), running, en.gameMode);
  assert.deepEqual(failed.map((l) => [l.part, l.tone, l.detail]).slice(0, 2), [["power", "warn", "Could not be done"], ["downloads", "ok", "Shared with a rule"]]);
  const overruled = partLines(view([{ part: "fans", outcome: "overruled" }]), running, tr.gameMode);
  assert.deepEqual([overruled[0].tone, overruled[0].detail], ["idle", "Bir kuralın ayarı geçerli"], "the fans do not run at game mode's own profile");
  const missing = partLines(view([{ part: "power", outcome: "skipped" }]), running, tr.gameMode);
  assert.deepEqual([missing[0].tone, missing[0].detail], ["idle", "Bu bilgisayarda plan yok"]);
});

test("fans and the DPI engine were only asked: a stopped service says so", () => {
  const parts = [{ part: "fans", outcome: "applied" }, { part: "dpi", outcome: "applied" }];
  const stopped = { hardware: { status: "notInstalled", activeProfile: "" }, dpi: "stopped" };
  const lines = partLines(view(parts, { settings: settings({ dpi: "stop" }) }), stopped, tr.gameMode);
  assert.deepEqual(lines.slice(0, 2).map((l) => [l.tone, l.detail]), [["idle", "Donanım servisi çalışmıyor"], ["idle", "DPI motoru çalışmıyor"]]);
  const bios = { hardware: { status: "running", activeProfile: "bios" }, dpi: "running" };
  const fine = partLines(view(parts, { settings: settings({ dpi: "light" }) }), bios, en.gameMode);
  assert.deepEqual(fine.slice(0, 2).map((l) => l.detail), ["Fans are left to the BIOS", "Light profile"]);
  const unknown = { hardware: null, dpi: null };
  assert.equal(partLines(view(parts), unknown, tr.gameMode)[0].detail, "Oyun profili", "not read yet: trust the request");
});

test("which Settings rows can act", () => {
  assert.equal(fansAvailability({ hardware: null, dpi: null }), "ok");
  assert.equal(fansAvailability({ hardware: { status: "notInstalled", activeProfile: "" }, dpi: null }), "notInstalled");
  assert.equal(fansAvailability({ hardware: { status: "stopped", activeProfile: "gaming" }, dpi: null }), "stopped");
  assert.equal(fansAvailability({ hardware: { status: "running", activeProfile: "bios" }, dpi: null }), "bios");
  assert.equal(dpiAvailable({ hardware: null, dpi: "notInstalled" }), false);
  assert.equal(dpiAvailable({ hardware: null, dpi: "stopped" }), true, "installed: the choice is kept for when it runs");
});

test("rules that touch the same thing are named, enabled launch rules only", () => {
  const rule = (name, action, patch = {}) => ({ id: name, name, trigger: "gameLaunched", gameId: null, gameTitle: null, action, enabled: true, createdAt: 0, ...patch });
  const rules = [
    rule("Güç", { kind: "powerPlan", plan: "highPerformance" }),
    rule("Sınır", { kind: "limitDownloads", kbps: 1024 }),
    rule("Kapalı", { kind: "powerPlan", plan: "balanced" }, { enabled: false }),
    rule("Bildir", { kind: "notify" }),
    rule("Çıkış", { kind: "fanProfile", profile: "silent" }, { trigger: "gameExited" }),
    rule("DPI", { kind: "networkDpiProfile", profile: "stop" }),
  ];
  assert.deepEqual(overlaps(settings(), rules), [
    { part: "downloads", rules: ["Sınır"] },
    { part: "power", rules: ["Güç"] },
  ]);
  assert.deepEqual(overlaps(settings({ dpi: "stop", pauseDownloads: false }), rules).map((o) => o.part), ["power", "dpi"], "left alone: no note");
  assert.deepEqual(overlaps(settings(), null), []);
});

test("notices wait while a game runs or game mode is on", () => {
  assert.equal(shouldHold(0, false), false);
  assert.equal(shouldHold(1, false), true);
  assert.equal(shouldHold(0, true), true);
});

test("both languages have every word", () => {
  for (const m of [tr, en]) {
    for (const part of ["downloads", "power", "fans", "dpi", "notices"]) assert.ok(m.gameMode.parts[part]);
    for (const fan of ["silent", "balanced", "gaming", "max"]) assert.ok(m.gameMode.choices.fans[fan]);
    assert.ok(m.gameMode.section.overlap('"X"', m.gameMode.section.overlapWhat.power).includes('"X"'));
  }
  assert.equal(tr.gameMode.choices.leave, "Dokunma");
});
