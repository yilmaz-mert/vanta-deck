// Step 16 F5: the diagnostics text the user copies from Settings → "Tanı".
import assert from "node:assert/strict";
import { test } from "node:test";
import { DIAGNOSTICS_LINES, diagnosticsText, maskParts } from "../src/features/settings/diagnostics.ts";

const report = {
  version: "0.1.1",
  windows: "Windows 11 Pro 25H2 (26300.7462)",
  logTail: ["12-18 13:02:11  INFO core::db: migrations up to date version=41", "12-18 13:05:40  INFO torrent::service: download added id=7 title=<name> files=41"],
  logFiles: 5,
  logBytes: 3.4 * 1024 ** 2,
  keepDays: 7,
};

const hardware = { status: { state: "running" }, activeProfile: "quiet", heldProfile: null, profiles: [], fans: [], startOnBoot: true, filesMissing: false, serviceVersion: "0.1.0", updateAvailable: false, pawnioVersion: "2.0.1" };

test("the text holds the version, Windows, both services, the log facts and the masked lines, in that order", () => {
  assert.equal(
    diagnosticsText(report, hardware, { state: "running" }),
    [
      "Vanta Deck 0.1.1",
      "Windows: Windows 11 Pro 25H2 (26300.7462)",
      "Services:",
      "  VantaDeckHw: running, version 0.1.0, starts with Windows: yes",
      "  VantaDeckDpi: running",
      "Log: 5 files, 3.4 MB, kept 7 days. Last 2 lines; names, paths, addresses, e-mails and SIDs masked:",
      ...report.logTail,
    ].join("\n"),
  );
});

test("an error shows its code, never its message", () => {
  const text = diagnosticsText(report, null, { state: "error", code: "dpi.serviceFileMissing", message: "C:\\Users\\Mert\\secret path" });
  assert.match(text, /VantaDeckDpi: error \(dpi\.serviceFileMissing\)/);
  assert.doesNotMatch(text, /secret path/);
});

test("a service that did not answer is unknown; one not installed has no version", () => {
  const text = diagnosticsText(report, { ...hardware, status: { state: "notInstalled" } }, null);
  assert.match(text, /VantaDeckHw: not installed\n/);
  assert.match(text, /VantaDeckDpi: unknown/);
  assert.match(diagnosticsText(report, null, null), /VantaDeckHw: unknown\n/);
});

test("an empty log and an unknown Windows say so", () => {
  const text = diagnosticsText({ ...report, windows: null, logTail: [], logFiles: 1, logBytes: 0 }, null, null);
  assert.match(text, /Windows: unknown/);
  assert.match(text, /Log: 1 file, 0\.0 MB, kept 7 days\. No lines yet\.$/);
});

test("the text is the same in every language: no locale in the numbers", () => {
  assert.match(diagnosticsText({ ...report, logBytes: 1234567 }, null, null), /1\.2 MB/);
});

test("masks are cut out of a line for the preview", () => {
  assert.deepEqual(maskParts("path=<path> title=<name> x<y"), [
    { text: "path=", mask: false },
    { text: "<path>", mask: true },
    { text: " title=", mask: false },
    { text: "<name>", mask: true },
    { text: " x<y", mask: false },
  ]);
  assert.deepEqual(maskParts(""), []);
});

test("the preview asks for no more lines than Rust gives", () => {
  assert.ok(DIAGNOSTICS_LINES > 0 && DIAGNOSTICS_LINES <= 500);
});
