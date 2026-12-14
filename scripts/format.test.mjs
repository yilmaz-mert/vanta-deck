// Run with `pnpm test` (Node's built-in runner; TypeScript sources load through type stripping).
import assert from "node:assert/strict";
import { test } from "node:test";
import { crowdedSystemDrive, isCrowded, usedPercent } from "../src/features/maintenance-hub/disk.ts";
import { formatBytes } from "../src/lib/format.ts";

test("zero bytes is 0 B, never 1 KB (regression)", () => {
  assert.equal(formatBytes(0), "0 B");
  assert.notEqual(formatBytes(0), "1 KB");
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
  assert.equal(formatBytes(1024 ** 2), "1.0 MB");
  assert.equal(formatBytes(1024 ** 2 - 100), "1.0 MB", "no `1024 KB`");
  assert.equal(formatBytes(1024 ** 3 - 100), "1.0 GB", "no `1024.0 MB`");
  assert.equal(formatBytes(1.5 * 1024 ** 3), "1.5 GB");
  assert.equal(formatBytes(2 * 1024 ** 4), "2048.0 GB", "terabytes stay in GB");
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

const { cleanableBytes, cleanableByCategory, defaultSelection, runtimeReadiness } = await import("../src/features/maintenance-hub/care.ts");

const target = (id, bytes, path = "C:\\x\\y\\z") => ({ id, label: id, description: "", path, bytes, files: bytes > 0 ? 1 : 0 });
const caches = [
  target("directXShader", 400),
  target("nvidiaDx", 300),
  target("nvidiaGl", 0),
  target("amdDx", 900, null),
  target("userTemp", 200),
  target("restoreBackups", 100),
];

test("only existing, non-empty targets are cleanable", () => {
  assert.equal(cleanableBytes(caches), 1000, "the empty and the missing one do not count");
  assert.deepEqual(cleanableByCategory(caches), [
    { category: "shader", bytes: 700 },
    { category: "temp", bytes: 200 },
    { category: "backups", bytes: 100 },
  ]);
});

test("shader caches start unticked; old restore backups start ticked", () => {
  assert.deepEqual([...defaultSelection(caches)], ["restoreBackups"]);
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
