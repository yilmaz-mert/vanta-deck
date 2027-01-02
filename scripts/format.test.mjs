// Run with `pnpm test` (Node's built-in runner; TypeScript sources load through type stripping).
import assert from "node:assert/strict";
import { readdirSync } from "node:fs";
import { test } from "node:test";
import { fileURLToPath } from "node:url";
import { crowdedSystemDrive, isCrowded, usedPercent } from "../src/features/maintenance-hub/disk.ts";
import { formatBytes, formatEta, formatPercent, formatSize, formatSizeText, formatSpeed } from "../src/lib/format.ts";
import { getT, resolveLocale, setLocale } from "../src/i18n/index.ts";
import { decodeAlpha } from "./ink-png.mjs";
import { announcesEnd, endedAway, endedUnanswered, installedAs, isInstallProgress, justEnded, landedElsewhere, mergeInstall, runStillHolds, setupNews } from "../src/lib/install-progress.ts";

test("zero bytes is 0 B, never 1 KB (regression)", () => {
  assert.equal(formatBytes(0), "0 B");
  assert.notEqual(formatBytes(0), "1 KB");
});

test("a size as a catalog wrote it is written in the interface language", () => {
  const written = {
    "6.98 GB": "6,98 GB",
    "850 MB": "850 MB",
    "from 26 GB": "26 GB+",
    "fom 5.2 GB": "5,2 GB+",
    "fro 4.9 GB": "4,9 GB+",
    "from 53.7/54 GB": "53,7 GB+",
    "from 35.8 GB + 28 GB": "35,8 + 28 GB+",
    "3/3.1 GB": "3–3,1 GB",
    "980 MB/1,3 GB": "980 MB–1,3 GB",
    "1.9/2/2 GB": "1,9–2 GB",
    "26.9/27.3 GB or 34.7/35.1 GB": "26,9–35,1 GB",
    "8,8~9,5 GB SELECTIVE DOWNLOAD": "8,8–9,5 GB",
    "SELECTIVE DOWNLOAD 7,5~20 GB": "7,5–20 GB",
    "34.8 + 33.6 GB": "34,8 + 33,6 GB",
    "88.5/86.1 GB": "86,1–88,5 GB",
    "from 116.1 GB (MR) or from 101 GB (TR)": "from 116.1 GB (MR) or from 101 GB (TR)",
    "1,234 MB": "1234 MB",
    "3 GB (approx.)": "3 GB",
    "from 4.9 GB GB": "4,9 GB+",
    "from 33.3 GB 🙂": "33,3 GB+",
    "6.9 GB [Selected Download]": "6,9 GB",
    "1.3 GB Requires a controller!": "1,3 GB",
    // The site meant 1 GB: the end below the start says nothing.
    "828 MB/1 MB": "828 MB",
  };
  for (const [text, shown] of Object.entries(written)) assert.equal(formatSizeText(text), shown, text);
  for (const text of ["", "unknown", "12", "1.234.567 KB", "2 discs", "GB", "from", "N/A", "XX.VIII GB"]) assert.equal(formatSizeText(text), text, "as it came");
  setLocale("en");
  assert.equal(formatSizeText("from 8,8 GB"), "8.8 GB+");
  assert.equal(formatSizeText("3/3.1 GB"), "3–3.1 GB");
  setLocale("tr");
});

test("odd numbers do not leak NaN or negatives", () => {
  for (const junk of [-1, Number.NaN, Number.POSITIVE_INFINITY, Number.NEGATIVE_INFINITY]) {
    assert.equal(formatBytes(junk), "0 B");
  }
});

test("units step up at their boundaries", () => {
  assert.equal(formatBytes(1), "1 B");
  assert.equal(formatBytes(1023), "1023 B");
  assert.equal(formatBytes(1024), "1 KB");
  assert.equal(formatBytes(1536), "2 KB");
  assert.equal(formatBytes(1024 ** 2), "1,0 MB");
  assert.equal(formatBytes(1024 ** 2 - 100), "1,0 MB", "no `1024 KB`");
  assert.equal(formatBytes(1024 ** 3 - 100), "1,0 GB", "no `1024,0 MB`");
  assert.equal(formatBytes(1.5 * 1024 ** 3), "1,5 GB");
  assert.equal(formatBytes(931.5 * 1024 ** 3), "931,5 GB");
  assert.equal(formatBytes(2210 * 1024 ** 3), "2,16 TB");
  assert.equal(formatBytes(1024 ** 4 - 100), "1,00 TB", "no `1024,0 GB`");
  assert.equal(formatBytes(2 * 1024 ** 4), "2,00 TB");
  assert.equal(formatSize(1023), "1023 B");
});

test("decimals follow the interface language: a comma in Turkish, a point in English", () => {
  const value = 12.44 * 1024 ** 2;
  assert.equal(formatBytes(value), "12,4 MB");
  assert.equal(formatSpeed(value), "12,4 MB/sn");
  assert.equal(formatPercent(0.4239), "%42,3");
  setLocale("en");
  try {
    assert.equal(formatBytes(value), "12.4 MB");
    assert.equal(formatSpeed(value), "12.4 MB/s");
    assert.equal(formatPercent(0.4239), "42.3%");
    assert.equal(formatBytes(2 * 1024 ** 4), "2.00 TB");
    assert.equal(formatEta(3900), "1 h 5 min");
  } finally {
    setLocale("tr");
  }
  assert.equal(formatEta(3900), "1 sa 5 dk");
});

test("a percentage is rounded down: 100 only when it is done", () => {
  assert.equal(formatPercent(0), "%0,0");
  assert.equal(formatPercent(0.29), "%29,0", "no 28,9 from binary fractions");
  assert.equal(formatPercent(0.99999), "%99,9");
  assert.equal(formatPercent(1), "%100");
  for (const [junk, shown] of [[Number.NaN, "%0,0"], [-1, "%0,0"], [7, "%100"]]) assert.equal(formatPercent(junk), shown);
});

const drive = (total, free, isSystem = false) => ({ totalBytes: total, freeBytes: free, isSystem });

test("a drive is crowded from 85 % in use", () => {
  assert.equal(isCrowded(drive(100, 16)), false);
  assert.equal(isCrowded(drive(100, 15)), true);
  assert.equal(usedPercent(drive(100, 11)), 89);
  assert.equal(isCrowded(drive(0, 0)), false, "an empty reading is not a warning");
});

test("only a crowded system drive gets the clean-up hint", () => {
  const c = drive(100, 10, true);
  const d = drive(100, 5);
  assert.equal(crowdedSystemDrive([d, c]), c);
  assert.equal(crowdedSystemDrive([drive(100, 50, true), d]), null);
});

// ── Maintenance center rules ──────────────────────────────────────────────

const {
  cleanableBytes,
  cleanableByCategory,
  defaultSelection,
  gameModeLine,
  powerPlanLine,
  groupCaches,
  hagsLine,
  runtimeReadiness,
  runtimesOpenByDefault,
} = await import("../src/features/maintenance-hub/care.ts");

const SHADERS = new Set(["directXShader", "nvidiaDx", "nvidiaGl", "amdDx"]);
const target = (id, bytes, path = "C:\\x\\y\\z") => ({
  id,
  label: id,
  description: "",
  group: SHADERS.has(id) ? "shader" : "safe",
  path,
  bytes,
  files: bytes > 0 ? 1 : 0,
});
const caches = [
  target("directXShader", 400),
  target("nvidiaDx", 300),
  target("nvidiaGl", 0),
  target("amdDx", 900, null),
  target("userTemp", 200),
  target("restoreBackups", 100),
  target("steamHtml", 50),
];

test("only existing, non-empty targets are cleanable", () => {
  assert.equal(cleanableBytes(caches), 1050, "the empty and the missing one do not count");
  assert.deepEqual(cleanableByCategory(caches), [
    { category: "shader", bytes: 700 },
    { category: "temp", bytes: 200 },
    { category: "backups", bytes: 100 },
    { category: "apps", bytes: 50 },
  ]);
});

test("only what is rebuilt starts ticked: no shader cache, no user temp folder, no old copies of saves", () => {
  assert.deepEqual([...defaultSelection(caches)], ["steamHtml"]);
});

test("caches split into the safe list and the shader list, in Rust's order", () => {
  const { safe, shader } = groupCaches(caches);
  assert.deepEqual(safe.map((c) => c.id), ["userTemp", "restoreBackups", "steamHtml"]);
  assert.deepEqual(shader.map((c) => c.id), ["directXShader", "nvidiaDx", "nvidiaGl", "amdDx"]);
});

test("the runtimes section opens by itself only when something is missing", () => {
  const rt = (...states) => states.map((state, i) => ({ id: `r${i}`, state }));
  assert.equal(runtimesOpenByDefault(rt("installed", "installed")), false);
  assert.equal(runtimesOpenByDefault(rt("installed", "missing")), true);
  assert.equal(runtimesOpenByDefault(rt("partial")), true);
});

test("Game Mode and HAGS read as on, off or unset", () => {
  assert.equal(gameModeLine("on").tone, "good");
  assert.equal(gameModeLine("off").tone, "attention");
  assert.equal(gameModeLine("notSet").value, "Varsayılan");
  assert.equal(hagsLine("on").value, "Açık");
  assert.equal(hagsLine("notSet").tone, "unknown");
});

test("runtimes are counted as ready or missing", () => {
  const rt = ["installed", "installed", "partial", "missing"].map((state, i) => ({ id: `r${i}`, state }));
  assert.deepEqual(runtimeReadiness(rt), { ready: 2, total: 4, missing: 2 });
});

const { breadcrumbs } = await import("../src/features/maintenance-hub/disk.ts");

test("a folder path becomes clickable crumbs from the drive root", () => {
  assert.deepEqual(breadcrumbs("D:\\Games\\Hades"), [
    { label: "D:\\", path: "D:\\" },
    { label: "Games", path: "D:\\Games" },
    { label: "Hades", path: "D:\\Games\\Hades" },
  ]);
  assert.deepEqual(breadcrumbs("c:\\"), [{ label: "c:\\", path: "c:\\" }]);
  assert.deepEqual(breadcrumbs("E:\\a\\"), [
    { label: "E:\\", path: "E:\\" },
    { label: "a", path: "E:\\a" },
  ]);
  assert.deepEqual(breadcrumbs("\\\\server\\share\\x"), [], "UNC paths have no drive crumbs");
});

// ── Storage tab ───────────────────────────────────────────────────────────

const { defaultDrive, driveKey, visibleEntries } = await import("../src/features/maintenance-hub/folders.ts");

test("every 0 B folder (Games, WindowsApps, $RECYCLE.BIN…) hides behind a count; showing them lists everything", () => {
  const entries = [
    { name: "Steam", bytes: 10, hidden: false },
    { name: "Games", bytes: 0, hidden: true },
    { name: "Microsoft Games", bytes: 0, hidden: true },
    { name: "WindowsApps", bytes: 0, hidden: true },
    { name: "$RECYCLE.BIN", bytes: 0, hidden: true },
  ];
  assert.deepEqual(visibleEntries(entries, false), { shown: [entries[0]], hiddenCount: 4 });
  assert.equal(visibleEntries(entries, true).shown.length, 5);
  assert.equal(visibleEntries([entries[0]], false).hiddenCount, 0, "no toggle row without empty folders");
});

test("a drive's cache key ignores case and the folder", () => {
  assert.equal(driveKey("C:\\"), "c:");
  assert.equal(driveKey("c:\\Games\\x"), "c:");
});

test("the storage tab opens on the drive with the most games, else the system drive", () => {
  const drives = [
    { mount: "C:\\", isSystem: true },
    { mount: "D:\\", isSystem: false },
  ];
  assert.equal(defaultDrive(drives, [{ drive: "D:\\" }, { drive: "d:" }, { drive: "C:\\" }]).mount, "D:\\");
  assert.equal(defaultDrive(drives, []).mount, "C:\\");
  assert.equal(defaultDrive(drives, null).mount, "C:\\");
  assert.equal(defaultDrive([], []), null);
});

// ── Downloads page ────────────────────────────────────────────────────────

const { chartPoints, finishedSince, linePath, monotoneAreaPath, monotonePath, niceMax, peaks } = await import("../src/lib/speed-history.ts");

test("the peak of each direction is found on its own", () => {
  assert.deepEqual(peaks([{ down: 5, up: 9 }, { down: 74, up: 1 }, { down: 3, up: 2 }]), { down: 74, up: 9 });
  assert.deepEqual(peaks([]), { down: 0, up: 0 });
});

test("the vertical scale is a round number in the unit it is written in", () => {
  assert.equal(niceMax(0), 128 * 1024, "never below 128 KB/s");
  assert.equal(niceMax(Number.NaN), 128 * 1024);
  const [kb, mb] = [1024, 1024 ** 2];
  assert.equal(niceMax(129 * kb), 200 * kb);
  assert.equal(niceMax(501 * kb), mb);
  assert.equal(niceMax(3_000_000), 5 * mb);
  assert.equal(niceMax(5 * mb), 5 * mb);
  assert.equal(niceMax(5 * mb + 1), 10 * mb);
  assert.equal(niceMax(600 * mb), 1024 * mb);
  assert.equal(formatSpeed(niceMax(13.4 * mb)), "20,0 MB/sn");
});

test("a short series fills the 60 s axis from the left edge", () => {
  const points = chartPoints([0, 100], 590, 100, 100, 60);
  assert.deepEqual(points, [[0, 100], [10, 0]]);
  assert.deepEqual(chartPoints([], 100, 100, 100), []);
  assert.equal(linePath(points), "M0 100 L10 0");
  const full = chartPoints(Array.from({ length: 60 }, () => 50), 590, 100, 100, 60);
  assert.equal(full[0][0], 0);
  assert.equal(full[59][0], 590, "a full window ends on the right edge");
});

test("speeds read B/sn, KB/sn, MB/sn", () => {
  assert.equal(formatSpeed(0), "0 B/sn");
  assert.equal(formatSpeed(512), "512 B/sn");
  assert.equal(formatSpeed(640 * 1024), "640 KB/sn");
  assert.equal(formatSpeed(1.2 * 1024 ** 2), "1,2 MB/sn");
  // Never four digits, so that it keeps its room; a size still counts to 1023.
  assert.equal(formatSpeed(999 * 1024), "999 KB/sn");
  assert.equal(formatSpeed(1013 * 1024), "1,0 MB/sn");
  assert.equal(formatSpeed(999.96 * 1024 ** 2), "1,0 GB/sn");
  assert.equal(formatSpeed(1000), "1 KB/sn");
  assert.equal(formatBytes(1013 * 1024), "1013 KB");
  assert.equal(formatSpeed(Number.NaN), "0 B/sn");
  assert.doesNotMatch(formatSpeed(5 * 1024), /\/s\b/);
});

test("a download is announced once, also when it finished while no window was shown", () => {
  const row = (id, status) => ({ id, status });
  const ids = (before, after) => finishedSince(before, after).map((r) => r.id);
  assert.deepEqual(ids(null, [row(1, "seeding")]), [], "first reading");
  assert.deepEqual(ids([row(1, "downloading")], [row(1, "seeding"), row(2, "seeding")]), [1], "one never seen before says nothing");
  assert.deepEqual(ids([row(1, "seeding")], [row(1, "seeding")]), [], "once");
  assert.deepEqual(ids([row(1, "completed")], [row(1, "seeding")]), [], "a finished one that seeds again");
  assert.deepEqual(ids([row(1, "paused")], [row(1, "completed")]), [1], "a rule resumed it while the window was hidden");
  assert.deepEqual(ids([row(1, "error")], [row(1, "seeding")]), [1], "tried again");
  assert.deepEqual(ids([row(1, "checking")], [row(1, "seeding")]), [], "a finished one coming back at the start");
  assert.deepEqual(ids([row(1, "downloading")], [row(1, "paused")]), []);
});

const { missingBytes } = await import("../src/features/torrent/space-check.ts");

test("a download fits only beside what the others on that drive still have to write", () => {
  const space = (freeBytes, pendingBytes = 0) => ({ freeBytes, pendingBytes });
  assert.equal(missingBytes(space(100), 60), 0);
  assert.equal(missingBytes(space(100), 100), 0, "exactly");
  assert.equal(missingBytes(space(100), 130), 30);
  assert.equal(missingBytes(space(100, 50), 60), 10, "free now, but spoken for");
  assert.equal(missingBytes(space(null), 60), 0, "nobody knows: no false alarm");
  assert.equal(missingBytes(space(10, 50), 0), 0, "nothing is picked yet");
});

const { classifyDrop, fileName, isTorrentFile, mountOf, rejectionMessage } = await import("../src/features/torrent/drop.ts");

test("only .torrent files are offered to the preview; the rest is refused politely", () => {
  assert.equal(isTorrentFile("C:\\x\\Game.TORRENT"), true);
  assert.equal(isTorrentFile("C:\\x\\game.torrent.exe"), false);
  const out = classifyDrop(["C:\\a\\notes.txt", "C:\\a\\one.torrent", "C:\\a\\two.torrent"]);
  assert.equal(out.torrent, "C:\\a\\one.torrent");
  assert.deepEqual(out.rejected, ["C:\\a\\notes.txt"]);
  assert.equal(out.extra, 1);
  assert.equal(classifyDrop(["C:\\a\\notes.txt"]).torrent, null, "never starts anything unconfirmed");
  assert.equal(fileName("C:\\a\\notes.txt"), "notes.txt");
  assert.match(rejectionMessage(["C:\\a\\notes.txt"]), /notes\.txt.*\.torrent/);
  assert.equal(rejectionMessage([]), "");
  assert.equal(mountOf("d:\\Downloads\\Vanta"), "D:\\");
  assert.equal(mountOf("\\\\server\\share"), null);
});

// ── Automation wording ────────────────────────────────────────────────────

const { powerPlanName } = await import("../src/lib/power-plan.ts");
const { actionFits, describeAction, DPI_CHOICES, engineBand, FAN_CHOICES, parseProgramNames, revertsOnExit } = await import("../src/app/automation-copy.ts");

test("actions are offered only with the triggers they work with", () => {
  assert.equal(actionFits("pauseDownloads", "gameLaunched"), true);
  assert.equal(actionFits("pauseDownloads", "gameExited"), false, "lasting actions need a launch");
  assert.equal(actionFits("cloudBackup", "gameExited"), true);
  assert.equal(actionFits("cloudBackup", "gameLaunched"), false);
  assert.equal(actionFits("systemSleep", "allDownloadsCompleted"), true);
  assert.equal(actionFits("notify", "saveSyncFailed"), true);
});

test("a fan rule needs a game, names its profile and is undone", () => {
  assert.equal(actionFits("fanProfile", "gameLaunched"), true);
  assert.equal(actionFits("fanProfile", "allDownloadsCompleted"), false);
  assert.deepEqual(
    FAN_CHOICES.map((profile) => describeAction({ kind: "fanProfile", profile })),
    ["Anakart", "Sessiz", "Dengeli", "Oyun", "Maks"].map((name) => `Fan profili: ${name}`),
  );
  assert.equal(revertsOnExit({ kind: "fanProfile", profile: "gaming" }), true);
});

test("a DPI rule needs a game, says what it does and is undone", () => {
  assert.equal(actionFits("networkDpiProfile", "gameLaunched"), true);
  assert.equal(actionFits("networkDpiProfile", "gameExited"), false);
  assert.deepEqual(
    DPI_CHOICES.map((profile) => describeAction({ kind: "networkDpiProfile", profile })),
    ["DPI motorunu durdur", "DPI profili: Dengeli", "DPI profili: Ters Sıra", "DPI profili: Düşük TTL", "DPI profili: Hafif"],
  );
  assert.equal(revertsOnExit({ kind: "networkDpiProfile", profile: "stop" }), true);
  assert.equal(describeAction({ kind: "networkDpiProfile", profile: "eski" }), "DPI profili: eski", "a rule stored before Step 8.2b");
});

test("program names are split by comma, semicolon or line and trimmed", () => {
  assert.deepEqual(parseProgramNames(" OneDrive.exe, Spotify.exe;\nDiscord.exe ,, "), ["OneDrive.exe", "Spotify.exe", "Discord.exe"]);
  assert.deepEqual(parseProgramNames("  "), []);
});

test("the engine band is one line of live facts", () => {
  assert.equal(
    engineBand({ activeRules: 2, powerPlan: "Dengeli", torrent: "boşta" }),
    "Motor etkin · 2 aktif kural · Güç planı: Dengeli · Torrent: boşta",
  );
  assert.match(engineBand({ activeRules: 0, powerPlan: null, torrent: "boşta" }), /okunamadı/);
});

// ── Live chart curve & brush loader geometry ──────────────────────────────

/** Every y the cubic segments of a `monotonePath` reach (control points included). */
function curveYs(d) {
  return [...d.matchAll(/-?\d+(?:\.\d+)?/g)].map(Number).filter((_, i) => i % 2 === 1);
}

test("the speed curve never overshoots: a zero stays on the axis, a peak stays the peak", () => {
  const height = 100;
  const points = chartPoints([0, 0, 80, 100, 0, 0, 30], 600, height, 100);
  const ys = curveYs(monotonePath(points));
  assert.ok(ys.every((y) => y >= 0 && y <= height), `out of range: ${ys}`);
  assert.equal(Math.min(...ys), 0, "the peak is not exceeded");
  assert.equal(monotonePath([]), "");
  assert.equal(monotonePath([[3, 4]]), "M3 4");
  assert.equal(monotoneAreaPath([[0, 1]], 10), "");
  assert.match(monotoneAreaPath(points, height), / Z$/);
  // A flat run stays flat (no wobble between equal samples).
  const flat = curveYs(monotonePath([[0, 50], [10, 50], [20, 50]]));
  assert.ok(flat.every((y) => y === 50));
});

const { brushGeometry, guideOffset, markShape, GUIDE_HIDDEN } = await import("../src/lib/brush.ts");

/** Clock position (hours, 12 = 0) of a point around the loader's centre. */
function clock(g, [x, y]) {
  return (((Math.atan2(x - g.c, g.c - y) * 180) / Math.PI + 360) % 360) / 30;
}

test("one mark at every size: the dot in the gap, inside the canvas, clear of the ring's head and tail", () => {
  for (const size of [12, 14, 16, 20, 24, 28, 36]) {
    const g = brushGeometry(size);
    const m = markShape(size);
    assert.ok(!/NaN|undefined/.test(g.guide), `${size}px path is clean`);
    assert.ok(m.tip * size >= 1, `${size}px: the tail stays solid`);
    const dot = clock(g, g.dotPoint);
    assert.ok(dot >= 0.7 && dot <= 1.2, `${size}px dot at ${dot.toFixed(2)} h`);
    assert.ok(Math.hypot(g.dotPoint[0] - g.c, g.dotPoint[1] - g.c) + g.dot <= g.c, `${size}px: inside`);
    const gap = (angle, width) => {
      const r = m.outer - width / 2;
      const [x, y] = [g.c + r * size * Math.cos((angle * Math.PI) / 180), g.c + r * size * Math.sin((angle * Math.PI) / 180)];
      return Math.hypot(g.dotPoint[0] - x, g.dotPoint[1] - y) - g.dot - (width * size) / 2;
    };
    assert.ok(gap(m.from, m.head) >= 0.95, `${size}px: a pixel clear of the head`);
    assert.ok(gap(m.to, m.tip) >= 0.95, `${size}px: a pixel clear of the tail`);
    assert.ok(g.lead + g.span < 1 && g.lead > 0);
  }
});

const LOGO = new URL("../src/assets/logo/", import.meta.url);
const pictures = (part) => readdirSync(LOGO).filter((f) => f.startsWith(`${part}-`)).sort();
const mask = (name) => decodeAlpha(fileURLToPath(new URL(name, LOGO)));

/** Angle of a picture's pixel right of 1 o'clock (0 = 3 o'clock, up is negative); 0 anywhere else. */
function tailAngle(i, w, g) {
  const angle = (Math.atan2((Math.floor(i / w) + 0.5) / 4 - g.c, ((i % w) + 0.5) / 4 - g.c) * 180) / Math.PI;
  return angle > -60 && angle < 0 ? angle : 0;
}

test("the loader's guide lays ink over the whole ring, and on none of it before the brush lands", () => {
  const files = pictures("ring");
  assert.deepEqual(files, [14, 16, 20, 24, 28, 36].map((size) => `ring-${size}.png`));
  for (const file of files) {
    const size = Number(/\d+/.exec(file)[0]);
    const g = brushGeometry(size);
    const { w, h, alpha } = mask(file);
    assert.deepEqual([w, h], [size * 4, size * 4], file);
    const at = (angle) => [g.c + g.guideRadius * Math.cos((angle * Math.PI) / 180), g.c + g.guideRadius * Math.sin((angle * Math.PI) / 180)];
    const [start, end] = [at(g.guideFrom), at(g.guideTo)];
    let [ink, missed, early, tail] = [0, 0, 0, 0];
    for (let i = 0; i < alpha.length; i++) {
      if (alpha[i] < 0.02) continue;
      ink += alpha[i];
      // Clear of the head's side of the gap, so this is the tail.
      if (alpha[i] >= 0.25) tail = Math.min(tail, tailAngle(i, w, g));
      const [x, y] = [((i % w) + 0.5) / 4, (Math.floor(i / w) + 0.5) / 4];
      let angle = (Math.atan2(y - g.c, x - g.c) * 180) / Math.PI;
      if (angle < g.guideTo) angle += 360;
      const near = (p) => Math.hypot(x - p[0], y - p[1]) <= g.guideWidth / 2;
      const onArc = angle <= g.guideFrom && Math.abs(Math.hypot(x - g.c, y - g.c) - g.guideRadius) <= g.guideWidth / 2;
      if (!onArc && !near(start) && !near(end)) missed += alpha[i];
      if (near(start)) early += alpha[i];
    }
    assert.ok(ink > 0, file);
    assert.ok(missed / ink < 0.004, `${file}: ${((missed / ink) * 100).toFixed(2)} % never painted`);
    const { to } = markShape(size);
    assert.ok(Math.abs(tail - to) < 9, `${file}: the tail lifts off at ${tail.toFixed(1)}°, the shape says ${to.toFixed(1)}° (run pnpm logo:masks)`);
    assert.ok(early / ink < 0.01, `${file}: ${((early / ink) * 100).toFixed(2)} % painted at once`);
  }
});

test("the logo's dot picture sits where its breath is centred", () => {
  const files = pictures("dot");
  assert.deepEqual(files, [20, 24, 28].map((size) => `dot-${size}.png`));
  for (const file of files) {
    const g = brushGeometry(Number(/\d+/.exec(file)[0]));
    const { w, alpha } = mask(file);
    let [sum, sx, sy] = [0, 0, 0];
    alpha.forEach((a, i) => {
      sum += a;
      sx += a * ((i % w) + 0.5);
      sy += a * (Math.floor(i / w) + 0.5);
    });
    assert.ok(Math.hypot(sx / sum / 4 - g.dotPoint[0], sy / sum / 4 - g.dotPoint[1]) < 0.15, file);
    assert.ok(Math.abs(Math.sqrt(sum / Math.PI) / 4 - g.dot) < 0.2, file);
  }
});

test("a determinate loader paints exactly its share of the stroke", () => {
  const g = brushGeometry(32);
  assert.equal(guideOffset(g, 0), GUIDE_HIDDEN);
  assert.equal(guideOffset(g, Number.NaN), GUIDE_HIDDEN);
  assert.equal(guideOffset(g, 1), 0);
  const half = guideOffset(g, 0.5);
  assert.ok(half > 0 && half < 1 && guideOffset(g, 0.75) < half);
});

// ── Language ──────────────────────────────────────────────────────────────

test("the Windows language applies until the user picks one", () => {
  // Rust has already narrowed Windows' language to the pool (English outside it).
  assert.equal(resolveLocale("system", "tr"), "tr");
  assert.equal(resolveLocale("system", "en"), "en");
  assert.equal(resolveLocale("tr", "en"), "tr");
  assert.equal(resolveLocale("en", "tr"), "en");
});

test("a built-in power plan is named in the interface language, whatever language Windows is in", () => {
  const plan = (guid, name) => ({ guid, name });
  const balanced = plan("381b4222-f694-41f0-9685-ff5bb260df2e", "Dengeli");
  const high = plan("8C5E7FDA-E8BF-4A96-9A85-A6E23A8C635C", "High performance");
  const saver = plan("a1841308-3541-4fab-bc81-f71556f20b4a", "Güç tasarrufu");
  const own = plan("11111111-2222-3333-4444-555555555555", "Sessiz Gece");
  assert.deepEqual([balanced, high, saver, own].map(powerPlanName), ["Dengeli", "Yüksek Performans", "Güç Tasarrufu", "Sessiz Gece"]);
  assert.equal(powerPlanName(null), null);
  assert.equal(powerPlanName(plan("11111111-2222-3333-4444-555555555555", null)), null);
  setLocale("en");
  try {
    assert.deepEqual([balanced, high, saver, own].map(powerPlanName), ["Balanced", "High Performance", "Power Saver", "Sessiz Gece"]);
    assert.match(engineBand({ activeRules: 1, powerPlan: powerPlanName(balanced), torrent: "idle" }), /Power plan: Balanced ·/);
    assert.deepEqual([powerPlanLine(saver).value, powerPlanLine(saver).tone], ["Power Saver", "attention"]);
    assert.equal(powerPlanLine(balanced).tone, "good");
    assert.equal(powerPlanLine(null).tone, "unknown");
  } finally {
    setLocale("tr");
  }
});

test("switching to English changes the wording, not the shape", () => {
  setLocale("en");
  try {
    assert.equal(describeAction({ kind: "powerPlan", plan: "highPerformance" }), "High Performance power plan");
    assert.equal(engineBand({ activeRules: 1, powerPlan: null, torrent: "idle" }), "Engine on · 1 active rule · Power plan: unreadable · Torrent: idle");
    assert.equal(gameModeLine("on").value, "On");
    assert.equal(getT().common.percent(42), "42%");
  } finally {
    setLocale("tr");
  }
  assert.equal(getT().common.percent(42), "%42");
});

// ── Installer snapshots (Step 4.6a) ─────────────────────────────────────

const snap = (runId, seq, phase, extra = {}) => ({
  runId,
  seq,
  dismissed: false,
  completedId: 7,
  name: "Game",
  target: "D:\\Games\\Game",
  phase,
  writtenBytes: 0,
  pid: 4242,
  elevated: true,
  startedAt: 1000,
  exitCode: null,
  redistRunning: false,
  fileCheckOpen: false,
  components: null,
  hasInstalledManifest: false,
  engine: "wizard",
  percent: null,
  stage: null,
  step: null,
  bytesPerSec: null,
  etaSecs: null,
  cancelRequested: false,
  report: null,
  partialCleanable: false,
  interrupted: false,
  planned: false,
  library: null,
  gameId: null,
  setupFate: null,
  setupFreed: null,
  ...extra,
});

test("every phase Rust sends passes the guard (the dropped-cancel regression)", () => {
  for (const phase of ["running", "completed", "cancelled", "failed", "uncertain"]) {
    assert.ok(isInstallProgress(snap(1, 1, phase, { exitCode: phase === "running" ? null : 2 })), phase);
  }
  assert.equal(isInstallProgress(snap(1, 1, "finished")), false, "an unknown phase is refused");
  assert.equal(isInstallProgress({ ...snap(1, 1, "running"), runId: undefined }), false);
  assert.equal(isInstallProgress(null), false);
});

test("engine snapshots (Step 4.6c) pass the guard; malformed engine fields do not", () => {
  const report = {
    filesOk: 2435,
    filesMd5: 2435,
    filesUnverified: 0,
    bytes: 9_870_000_000,
    retries: 1,
    problems: [],
    problemCount: 0,
    unpackFailure: null,
    error: null,
    secs: 369.5,
    messages: [{ level: "warn", text: "early extraction failed; extracting again" }],
  };
  const running = snap(1, 2, "running", {
    engine: "arc",
    percent: 42.5,
    stage: "installing",
    step: { index: 3, total: 11, kind: "extract", file: "fg-02.bin" },
    bytesPerSec: 120_000_000,
    etaSecs: 61,
    cancelRequested: true,
  });
  assert.ok(isInstallProgress(running));
  assert.ok(isInstallProgress(snap(1, 4, "completed", { library: "added", gameId: "g" })));
  assert.ok(isInstallProgress(snap(1, 3, "completed", { engine: "arc", percent: 100, report })));
  assert.ok(isInstallProgress(snap(1, 3, "cancelled", { engine: "arc", partialCleanable: true, interrupted: true })));
  for (const [field, bad] of [
    ["engine", "setup"],
    ["percent", 140],
    ["percent", -1],
    ["stage", "unpacking"],
    ["step", { index: 3, total: 11, kind: "copy", file: null }],
    ["bytesPerSec", Number.NaN],
    ["cancelRequested", undefined],
    ["report", { ...report, messages: [{ level: "info", text: "x" }] }],
    ["report", { ...report, problems: [1] }],
    ["partialCleanable", "yes"],
    ["interrupted", undefined],
    ["planned", undefined],
    ["library", "unknown"],
    ["gameId", 7],
    ["setupFate", "gone"],
    ["setupFate", undefined],
    ["setupFreed", -1],
  ]) {
    assert.equal(isInstallProgress({ ...running, [field]: bad }), false, `${field}: ${JSON.stringify(bad)}`);
  }
});

test("an older snapshot never replaces a newer one", () => {
  const running = snap(1, 2, "running");
  const cancelled = snap(1, 3, "cancelled", { exitCode: 2 });
  assert.equal(mergeInstall(null, running), running);
  assert.equal(mergeInstall(running, cancelled), cancelled);
  // The start command's late reply (seq 1) after the end arrived.
  assert.equal(mergeInstall(cancelled, snap(1, 1, "running")), cancelled);
  assert.equal(mergeInstall(cancelled, snap(1, 9, "running")), cancelled, "an ended run stays ended");
  assert.equal(mergeInstall(cancelled, cancelled), cancelled);
  // A new run replaces the old one; an old run's snapshot never comes back.
  const next = snap(2, 4, "running");
  assert.equal(mergeInstall(cancelled, next), next);
  assert.equal(mergeInstall(next, snap(1, 10, "completed")), next);
});

test("what became of the setup files is told once, when it is settled", () => {
  const at = (seq, setupFate, extra = {}) => snap(1, seq, "completed", { library: "added", setupFate, ...extra });
  assert.ok(isInstallProgress(at(5, "deleted", { setupFreed: 64 })));
  assert.equal(setupNews(at(3, "waiting"), at(4, "checking")), null);
  assert.equal(setupNews(at(4, "checking"), at(5, "deleted")), "deleted");
  assert.equal(setupNews(at(5, "deleted"), at(6, "deleted")), null, "told already");
  assert.equal(setupNews(at(4, "checking"), at(5, "damaged")), "damaged");
  assert.equal(setupNews(null, at(5, "unchecked")), "unchecked", "the window slept");
  assert.equal(setupNews(null, at(5, null)), null, "not asked for");
  assert.equal(setupNews(at(4, "checking"), snap(2, 5, "running", { setupFate: "waiting" })), null, "another run");
});

test("a result speaks for its download until the game is downloaded again", () => {
  const at = (setupFate) => snap(1, 5, "completed", { completedId: 4, library: "added", setupFate });
  const run = (setupFate) => ({ ...at(setupFate), startedAt: 100 });
  const row = (id, completedAt) => ({ id, completedAt });
  assert.ok(runStillHolds(run("deleted"), []) && runStillHolds(run("deleted"), [row(4, 90), row(5, 200)]), "a late list too");
  assert.ok(!runStillHolds(run("deleted"), [row(4, 101)]), "new files are there");
  assert.ok(runStillHolds(run("failed"), [row(4, 101)]));
});

test("the end of a run is announced once", () => {
  const running = snap(1, 2, "running");
  const done = snap(1, 3, "completed");
  assert.equal(justEnded(running, done), true);
  assert.equal(justEnded(done, snap(1, 4, "completed")), false);
  assert.equal(justEnded(null, done), false, "seen first after it ended (app reopened)");
  assert.equal(justEnded(running, snap(2, 5, "completed")), false, "another run");
});

test("a completed run is told once, with the library's answer; a planned one by its chain", () => {
  const running = snap(1, 2, "running");
  const done = snap(1, 3, "completed");
  const answered = snap(1, 4, "completed", { library: "added", gameId: "g" });
  const told = (...seen) => seen.slice(1).filter((next, i) => announcesEnd(seen[i], next)).length;
  assert.equal(announcesEnd(running, done), false, "the library has not answered");
  assert.equal(announcesEnd(done, answered), true);
  assert.equal(told(running, done, answered, { ...answered, seq: 5 }), 1);
  assert.equal(told(running, answered), 1, "the snapshot between them was not seen");
  assert.equal(told(null, done, answered), 1, "the window opened while the library was asked");
  assert.equal(told(null, answered), 0, "the app was opened after it was all over");
  const planned = { planned: true };
  assert.equal(told({ ...running, ...planned }, { ...done, ...planned }), 0);
  for (const phase of ["cancelled", "failed", "uncertain"]) {
    assert.equal(told(running, snap(1, 3, phase), snap(1, 4, phase)), 1, phase);
    assert.equal(told({ ...running, ...planned }, snap(1, 3, phase, planned)), 0, `planned, ${phase}: its chain says it`);
    assert.equal(endedAway(snap(1, 3, phase)), true, phase);
    assert.equal(endedAway(snap(1, 3, phase, planned)), false, `planned, ${phase}, while the window slept`);
  }
  for (const [p, tells] of [[running, false], [done, false], [answered, true], [{ ...answered, ...planned }, false], [{ ...answered, dismissed: true }, false]]) {
    assert.equal(endedAway(p), tells);
  }

  const next = snap(2, 5, "running");
  assert.equal(announcesEnd(done, next), false);
  assert.equal(endedUnanswered(done, next), true, "another install took the screen before the answer came");
  assert.equal(endedUnanswered(answered, next), false);
  assert.equal(endedUnanswered(done, answered), false);
  assert.equal(endedUnanswered({ ...done, ...planned }, next), false);
  assert.equal(endedUnanswered(null, next), false);
});

test("a damaged install is not told as a good one that only needs its program chosen", () => {
  const report = (filesOk, problemCount) => ({ filesOk, filesMd5: 5, problemCount });
  assert.equal(installedAs({ library: "pick", report: report(5, 0) }), "pick");
  assert.equal(installedAs({ library: "pick", report: null }), "pick", "a wizard brings no report");
  assert.equal(installedAs({ library: "pick", report: report(5, 3) }), "damaged");
  assert.equal(installedAs({ library: "pick", report: report(4, 0) }), "damaged");
  assert.equal(installedAs({ library: null, report: report(4, 0) }), "damaged", "another run came before the answer");
  assert.equal(installedAs({ library: "added", report: report(5, 0) }), "added");
});

test("a wizard that closed well over an empty folder installed somewhere else", () => {
  const closed = (extra) => landedElsewhere(snap(1, 3, "cancelled", { exitCode: 0, ...extra }));
  assert.equal(closed({}), true);
  assert.equal(closed({ exitCode: null }), true);
  assert.equal(closed({ exitCode: 2 }), false, "cancelled in the wizard");
  assert.equal(closed({ writtenBytes: 10 }), false);
  assert.equal(closed({ engine: "arc" }), false);
  assert.equal(closed({ phase: "completed" }), false);
});
