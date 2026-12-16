import assert from "node:assert/strict";
import { mkdtempSync, readFileSync, rmSync, statSync, utimesSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { test } from "node:test";
import { placeBinary } from "./build-dpi-service.mjs";

test("a changed service file is newer than the last build, an unchanged one is not touched", () => {
  const dir = mkdtempSync(join(tmpdir(), "vanta-dpi-place-"));
  try {
    const [built, wanted] = [join(dir, "built.exe"), join(dir, "binaries", "service.exe")];
    const old = new Date(Date.now() - 3_600_000);
    writeFileSync(built, "one");
    utimesSync(built, old, old);
    const before = Date.now() - 2_000; // file systems round time stamps

    // Cargo compares time stamps: an hour-old one would keep the previous pin.
    placeBinary(built, wanted);
    assert.equal(readFileSync(wanted, "utf8"), "one");
    assert.ok(statSync(wanted).mtimeMs > before);

    utimesSync(wanted, old, old);
    placeBinary(built, wanted);
    assert.equal(statSync(wanted).mtimeMs, old.getTime(), "same bytes: no rebuild");

    writeFileSync(built, "two");
    utimesSync(built, old, old);
    placeBinary(built, wanted);
    assert.equal(readFileSync(wanted, "utf8"), "two");
    assert.ok(statSync(wanted).mtimeMs > before);
  } finally {
    rmSync(dir, { recursive: true });
  }
});
