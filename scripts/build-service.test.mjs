import assert from "node:assert/strict";
import { mkdtempSync, readFileSync, rmSync, statSync, utimesSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { test } from "node:test";
import { placeBinary, serviceRustflags } from "./build-service.mjs";

test("a changed service file is newer than the last build, an unchanged one is not touched", () => {
  const dir = mkdtempSync(join(tmpdir(), "vanta-service-place-"));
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

test("service builds carry no time stamp and no build-machine path", () => {
  const flags = serviceRustflags({ srcTauri: "e:\\Work\\My Repo\\src-tauri", cargoHome: "C:\\Users\\someone\\.cargo", rustupHome: "C:\\Users\\someone\\.rustup" }).split("\x1f");
  assert.deepEqual(flags.slice(0, 2), ["-Ctarget-feature=+crt-static", "-Clink-arg=/Brepro"]);
  assert.ok(flags.includes("--remap-path-prefix=C:\\Users\\someone\\.cargo=cargo"));
  assert.ok(flags.includes("--remap-path-prefix=c:\\Users\\someone\\.cargo=cargo"));
  // A space stays inside its field.
  assert.ok(flags.includes("--remap-path-prefix=e:\\Work\\My Repo\\src-tauri=src-tauri"));
  assert.ok(flags.includes("--remap-path-prefix=E:\\Work\\My Repo\\src-tauri=src-tauri"));
  assert.ok(flags.includes("--remap-path-prefix=C:\\Users\\someone\\.rustup=rustup"));
  assert.equal(flags.length, 8);
});
