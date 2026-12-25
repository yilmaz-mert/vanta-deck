// Run with `pnpm test`: which driver releases are news.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";
import { isNewer, issue, numbers, pins } from "./driver-watch.mjs";

const read = (path) => readFileSync(new URL(`../src-tauri/${path}`, import.meta.url), "utf8");

test("the pins are read from the app's own lock files", () => {
  const found = pins(read("crates/vanta-hw-service/pawnio.lock.json"), read("src/modules/network/dpi/lock.rs"));
  assert.deepEqual(found.map((pin) => pin.repo), ["namazso/PawnIO.Setup", "namazso/PawnIO.Modules", "basil00/WinDivert"]);
  assert.ok(found.every((pin) => numbers(pin.version) !== null));
  assert.throws(() => pins(read("crates/vanta-hw-service/pawnio.lock.json"), "moved elsewhere"));
});

test("versions are compared as numbers", () => {
  for (const [tag, than] of [["2.2.10", "2.2.9"], ["v2.3", "v2.2.2"], ["3.0.0", "v2.9.9"]]) assert.ok(isNewer(tag, than), `${tag} > ${than}`);
  for (const [tag, than] of [["v2.2.2", "v2.2.2"], ["2.2", "2.2.0"], ["2.1.9", "2.2.0"]]) assert.ok(!isNewer(tag, than), `${tag} <= ${than}`);
  for (const tag of ["nightly", "2.2.0-rc1", "2.2.0\n@somebody", undefined, ""]) assert.throws(() => isNewer(tag, "2.2.0"), `${tag}`);
});

test("one version has one title", () => {
  const pin = { repo: "basil00/WinDivert", version: "v2.2.2", file: "lock.rs" };
  assert.equal(issue(pin, "v2.3.0").title, "WinDivert v2.3.0 is out");
  assert.equal(issue({ ...pin, version: "v2.2.9" }, "v2.3.0").title, issue(pin, "v2.3.0").title);
  assert.match(issue(pin, "v2.3.0").body, /releases\/tag\/v2\.3\.0/);
});
