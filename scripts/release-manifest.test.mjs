import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";
import {
  assetName,
  cargoVersion,
  checkTag,
  downloadUrl,
  manifest,
  parsePublicKey,
  pickInstaller,
  releaseVersion,
  verifySignature,
} from "./release-manifest.mjs";

// Made once with `tauri signer sign --app-version 1.2.3` and a throwaway key
// whose private half was deleted: only the public key and the signature are here.
const FILE = "Vanta-Deck_1.2.3_x64-setup.exe";
const BYTES = Buffer.from("vanta test installer\n");
const PUBKEY =
  "dW50cnVzdGVkIGNvbW1lbnQ6IG1pbmlzaWduIHB1YmxpYyBrZXk6IDdDRUUzQjk3RTgwNDdEMkYKUldRdmZRVG9senZ1ZkF1WWdPV0dFYXNTUmVJZDI3RzUvQTV3amdjaUs5cTFpUm0xY21NcmVaMFUK";
const OTHER_PUBKEY =
  "dW50cnVzdGVkIGNvbW1lbnQ6IG1pbmlzaWduIHB1YmxpYyBrZXk6IEQzODY0OTI5MzIzQUQwRTUKUldUbDBEb3lLVW1HMDZJSUZXLytxQkh2WHBtV3o1c0tNeDB2SDk2ZUpjUGw4cXJDdWV5Qm0xVE8K";
const SIG =
  "dW50cnVzdGVkIGNvbW1lbnQ6IHNpZ25hdHVyZSBmcm9tIHRhdXJpIHNlY3JldCBrZXkKUlVRdmZRVG9senZ1ZkcxVXYyUS9jTExIbytvSkU3WThuWDBQaXRnVy9VSmtGR1JncVd5d1VhZVZoVTMwSHpRckdHeUhTejU0WjFNeStFb3JMaUkxbFA0Zy95RVdacXN0eGcwPQp0cnVzdGVkIGNvbW1lbnQ6IHRpbWVzdGFtcDoxNzk3NTUzNDExCWZpbGU6VmFudGEtRGVja18xLjIuM194NjQtc2V0dXAuZXhlCXZlcnNpb246MS4yLjMKK0pCUGtaUUxYeEdEQ251bys1d0g0SSsrRGRFL2xIRlU2NHlkRzg1cm4zSnFqOFBwNDI5bmt0WnFPam1GYWUvMVhIc0d1cWhvYXd6VW1FRHJzWldTRFE9PQo=";

const good = { bytes: BYTES, sigFile: SIG, pubkey: PUBKEY, file: FILE, version: "1.2.3" };

test("a signature made by the trusted key for this file and version passes", () => {
  verifySignature(good);
});

test("a changed file, another key, another name or version is refused", () => {
  assert.throws(() => verifySignature({ ...good, bytes: Buffer.from("vanta test installer!\n") }), /does not match the file/);
  assert.throws(() => verifySignature({ ...good, pubkey: OTHER_PUBKEY }), /key the app does not trust/);
  assert.throws(() => verifySignature({ ...good, file: "other.exe" }), /not other\.exe/);
  assert.throws(() => verifySignature({ ...good, version: "1.2.4" }), /not 1\.2\.4/);
  assert.throws(() => verifySignature({ ...good, sigFile: "bm90IGEgc2lnbmF0dXJl" }), /not a minisign signature/);
});

test("an edited trusted comment breaks the signature", () => {
  const text = Buffer.from(SIG, "base64").toString("utf8").replace("version:1.2.3", "version:9.9.9");
  const forged = Buffer.from(text).toString("base64");
  assert.throws(() => verifySignature({ ...good, sigFile: forged, version: "9.9.9" }), /trusted comment was changed/);
});

test("the version comes from Cargo.toml and nowhere disagrees", () => {
  const cargoToml = '[workspace]\nmembers = ["x"]\n\n[package]\nname = "vanta-deck"\nversion = "0.2.0"\n\n[dependencies]\nversion = "9"\n';
  assert.equal(cargoVersion(cargoToml), "0.2.0");
  const project = { cargoToml, packageJson: { version: "0.2.0" }, tauriConf: {} };
  assert.equal(releaseVersion(project), "0.2.0");
  assert.throws(() => releaseVersion({ ...project, packageJson: { version: "0.1.0" } }), /package\.json says 0\.1\.0/);
  assert.throws(() => releaseVersion({ ...project, tauriConf: { version: "0.2.0" } }), /must not carry a version/);
  assert.throws(() => releaseVersion({ ...project, cargoToml: cargoToml.replace("0.2.0", "0.2.0-beta.1") }), /not x\.y\.z/);
});

test("this repository's versions agree", () => {
  const read = (path) => readFileSync(new URL(`../${path}`, import.meta.url), "utf8");
  const version = releaseVersion({
    cargoToml: read("src-tauri/Cargo.toml"),
    packageJson: JSON.parse(read("package.json")),
    tauriConf: JSON.parse(read("src-tauri/tauri.conf.json")),
  });
  // The signing step pins the Tauri CLI: the same one that built the installer.
  const workflow = read(".github/workflows/release.yml");
  const lock = read("pnpm-lock.yaml");
  const pinned = workflow.match(/@tauri-apps\/cli@(\d+\.\d+\.\d+)/)?.[1];
  assert.ok(pinned, "release.yml pins the Tauri CLI");
  assert.match(lock, new RegExp(`'@tauri-apps/cli@${pinned.replaceAll(".", "\\.")}'`));
  // And the same pnpm as `packageManager`, and one Rust for the release and the check, not older than `rust-version`.
  const pnpm = JSON.parse(read("package.json")).packageManager.replace("pnpm@", "");
  assert.equal(workflow.match(/pnpm@(\d+\.\d+\.\d+)/g)?.length, 2);
  assert.ok(workflow.match(/pnpm@(\d+\.\d+\.\d+)/g)?.every((pin) => pin === `pnpm@${pnpm}`));
  const rust = read("src-tauri/Cargo.toml").match(/^rust-version\s*=\s*"([^"]+)"/m)?.[1];
  const compiler = workflow.match(/rustup toolchain install (1\.\d+\.\d+) /)?.[1];
  assert.ok(compiler && Number(compiler.split(".")[1]) >= Number(rust?.split(".")[1]), "release.yml pins a Rust that can build it");
  for (const text of [workflow, read(".github/workflows/ci.yml")]) {
    const pins = text.match(/(?:toolchain install|rustup default|rust-version:) (1\.\d+\.\d+)/g) ?? [];
    assert.ok(pins.length >= 2 && pins.every((pin) => pin.endsWith(` ${compiler}`)));
  }
  // The app trusts one key, asks one address and wants the version signed in.
  const updater = JSON.parse(read("src-tauri/tauri.conf.json")).plugins.updater;
  assert.equal(parsePublicKey(updater.pubkey).keyId.length, 8);
  assert.deepEqual(updater.endpoints, ["https://github.com/yilmaz-mert/vanta-deck/releases/latest/download/latest.json"]);
  assert.equal(updater.requireSignedVersion, true);
  assert.ok(version);
});

test("tags, names and the manifest", () => {
  checkTag("v1.2.3", "1.2.3");
  assert.throws(() => checkTag("1.2.3", "1.2.3"), /expected v1\.2\.3/);
  assert.throws(() => checkTag("v1.2.4", "1.2.3"), /does not match/);
  assert.equal(assetName("1.2.3"), FILE);
  assert.equal(downloadUrl("1.2.3"), `https://github.com/yilmaz-mert/vanta-deck/releases/download/v1.2.3/${FILE}`);
  assert.equal(pickInstaller(["Vanta Deck_1.2.3_x64-setup.exe", "Vanta Deck_1.2.2_x64-setup.exe", "x.nsi"], "1.2.3"), "Vanta Deck_1.2.3_x64-setup.exe");
  assert.throws(() => pickInstaller(["Vanta Deck_1.2.2_x64-setup.exe"], "1.2.3"), /found 0/);
  assert.deepEqual(manifest({ version: "1.2.3", signature: `${SIG}\n`, pubDate: "2026-12-18T00:00:00.000Z" }), {
    version: "1.2.3",
    pub_date: "2026-12-18T00:00:00.000Z",
    platforms: { "windows-x86_64": { signature: SIG, url: downloadUrl("1.2.3") } },
  });
});
