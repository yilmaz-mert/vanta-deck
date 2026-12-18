#!/usr/bin/env node
/**
 * Release helper for `.github/workflows/release.yml` (Step 16.1).
 *
 *   node scripts/release-manifest.mjs check <tag>
 *     The tag is `v<version>` and the version is the same everywhere.
 *   node scripts/release-manifest.mjs prepare <tag> <nsis-dir> <out-dir>
 *     Copies the built installer to `<out-dir>` under a name without spaces.
 *   node scripts/release-manifest.mjs manifest <tag> <out-dir>
 *     After `tauri signer sign`: checks the signature against the public key
 *     the app trusts (`plugins.updater.pubkey`) and writes `latest.json`.
 *
 * Never signs and never sees the private key: signing is its own step in the
 * workflow, with the pinned Tauri CLI only.
 */
import { createHash, createPublicKey, verify } from "node:crypto";
import { copyFileSync, mkdirSync, readdirSync, readFileSync, writeFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";

const ROOT = join(dirname(fileURLToPath(import.meta.url)), "..");
export const REPO = "yilmaz-mert/vanta-deck";
/** The key the updater looks up for this app (`{os}-{arch}`). */
export const PLATFORM = "windows-x86_64";

/** Only plain `x.y.z`: no pre-releases, the updater compares by semver. */
const VERSION = /^(0|[1-9]\d*)\.(0|[1-9]\d*)\.(0|[1-9]\d*)$/;

export function cargoVersion(toml) {
  const pkg = toml.split(/^\[/m).find((part) => part.startsWith("package]"));
  const found = pkg?.match(/^version\s*=\s*"([^"]+)"/m);
  if (!found) throw new Error("Cargo.toml: no [package] version");
  return found[1];
}

/** The one version: Cargo.toml's. package.json must say the same, tauri.conf.json nothing. */
export function releaseVersion({ cargoToml, packageJson, tauriConf }) {
  const version = cargoVersion(cargoToml);
  if (!VERSION.test(version)) throw new Error(`version ${version} is not x.y.z`);
  if (packageJson.version !== version) {
    throw new Error(`package.json says ${packageJson.version}, Cargo.toml says ${version}`);
  }
  if ("version" in tauriConf) throw new Error("tauri.conf.json must not carry a version: Cargo.toml is the source");
  return version;
}

export function checkTag(tag, version) {
  if (tag !== `v${version}`) throw new Error(`tag ${tag} does not match version ${version} (expected v${version})`);
}

export function assetName(version) {
  return `Vanta-Deck_${version}_x64-setup.exe`;
}

export function downloadUrl(version) {
  return `https://github.com/${REPO}/releases/download/v${version}/${assetName(version)}`;
}

/** The installer Tauri built for this version, among the files of the NSIS folder. */
export function pickInstaller(files, version) {
  const found = files.filter((name) => name.endsWith(`_${version}_x64-setup.exe`));
  if (found.length !== 1) throw new Error(`expected one installer for ${version}, found ${found.length}`);
  return found[0];
}

/**
 * Reads a `.sig` file (base64 of a minisign signature) and the public key
 * (base64 of a minisign public key), as Tauri writes them.
 */
export function parseSignature(sigFile) {
  const lines = Buffer.from(sigFile.trim(), "base64").toString("utf8").split("\n");
  if (lines.length < 4 || !lines[2].startsWith("trusted comment: ")) throw new Error("not a minisign signature");
  const sig = Buffer.from(lines[1], "base64");
  // "ED": the file's BLAKE2b-512 is signed, not the file itself.
  if (sig.length !== 74 || sig.subarray(0, 2).toString("latin1") !== "ED") throw new Error("unexpected signature algorithm");
  const comment = lines[2].slice("trusted comment: ".length);
  const fields = Object.fromEntries(comment.split("\t").map((part) => {
    const at = part.indexOf(":");
    return [part.slice(0, at), part.slice(at + 1)];
  }));
  return { keyId: sig.subarray(2, 10), signature: sig.subarray(10), comment, global: Buffer.from(lines[3], "base64"), fields };
}

export function parsePublicKey(pubkey) {
  const lines = Buffer.from(pubkey.trim(), "base64").toString("utf8").split("\n");
  const key = Buffer.from(lines[1] ?? "", "base64");
  if (key.length !== 42 || key.subarray(0, 2).toString("latin1") !== "Ed") throw new Error("not a minisign public key");
  return { keyId: key.subarray(2, 10), key: key.subarray(10) };
}

function ed25519(raw) {
  return createPublicKey({ key: { kty: "OKP", crv: "Ed25519", x: raw.toString("base64url") }, format: "jwk" });
}

/**
 * Throws unless `sigFile` is a signature of `bytes` by `pubkey`, made for this
 * file name and version: what the updater will check, done before publishing.
 */
export function verifySignature({ bytes, sigFile, pubkey, file, version }) {
  const sig = parseSignature(sigFile);
  const pub = parsePublicKey(pubkey);
  if (!sig.keyId.equals(pub.keyId)) throw new Error("signed with a key the app does not trust");
  const key = ed25519(pub.key);
  const digest = createHash("blake2b512").update(bytes).digest();
  if (!verify(null, digest, key, sig.signature)) throw new Error("signature does not match the file");
  const global = Buffer.concat([sig.signature, Buffer.from(sig.comment, "utf8")]);
  if (!verify(null, global, key, sig.global)) throw new Error("trusted comment was changed");
  if (sig.fields.file !== file) throw new Error(`signature is for ${sig.fields.file}, not ${file}`);
  if (sig.fields.version !== version) throw new Error(`signature is for version ${sig.fields.version}, not ${version}`);
}

export function manifest({ version, signature, pubDate }) {
  return {
    version,
    pub_date: pubDate,
    platforms: { [PLATFORM]: { signature: signature.trim(), url: downloadUrl(version) } },
  };
}

function readProject(root) {
  return {
    cargoToml: readFileSync(join(root, "src-tauri", "Cargo.toml"), "utf8"),
    packageJson: JSON.parse(readFileSync(join(root, "package.json"), "utf8")),
    tauriConf: JSON.parse(readFileSync(join(root, "src-tauri", "tauri.conf.json"), "utf8")),
  };
}

function main([command, tag, ...rest]) {
  const project = readProject(ROOT);
  const version = releaseVersion(project);
  checkTag(tag, version);
  if (command === "check") {
    console.log(`release ${version}`);
  } else if (command === "prepare") {
    const [nsisDir, outDir] = rest;
    const built = pickInstaller(readdirSync(nsisDir), version);
    mkdirSync(outDir, { recursive: true });
    copyFileSync(join(nsisDir, built), join(outDir, assetName(version)));
    console.log(`${built} -> ${assetName(version)}`);
  } else if (command === "manifest") {
    const [outDir] = rest;
    const pubkey = project.tauriConf.plugins?.updater?.pubkey;
    if (typeof pubkey !== "string" || !pubkey) throw new Error("tauri.conf.json has no plugins.updater.pubkey");
    const file = assetName(version);
    const sigFile = readFileSync(join(outDir, `${file}.sig`), "utf8");
    verifySignature({ bytes: readFileSync(join(outDir, file)), sigFile, pubkey, file, version });
    const json = manifest({ version, signature: sigFile, pubDate: new Date().toISOString() });
    writeFileSync(join(outDir, "latest.json"), `${JSON.stringify(json, null, 2)}\n`);
    console.log(`latest.json for ${version}: signature checked`);
  } else {
    throw new Error("usage: release-manifest.mjs check|prepare|manifest <tag> …");
  }
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) {
  try {
    main(process.argv.slice(2));
  } catch (err) {
    console.error(`[release] ${err instanceof Error ? err.message : String(err)}`);
    process.exit(1);
  }
}
