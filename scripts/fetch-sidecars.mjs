#!/usr/bin/env node
/**
 * Fetches the pinned `arc-unpack-vanta` sidecar (Step 4.6c).
 *
 * `src-tauri/sidecars/arc-unpack.lock.json` pins the fork's CI release asset
 * by URL, SHA-256 and size. This script downloads it (https only, at most
 * `size` bytes), checks both, and only then writes it to
 * `src-tauri/binaries/arc-unpack-vanta-x86_64-pc-windows-msvc.exe`
 * (git-ignored; Tauri's `externalBin` name). On any mismatch nothing is
 * written and the exit code is 1. The binary is never committed.
 *
 * - `pnpm sidecar:fetch`: fetch unless the file is already there and matches.
 * - `ensureSidecars()`: the same, for `scripts/tauri.mjs` before dev/build.
 */
import { createHash } from "node:crypto";
import { existsSync, mkdirSync, readFileSync, renameSync, rmSync, writeFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const root = join(dirname(fileURLToPath(import.meta.url)), "..");
const LOCK = join(root, "src-tauri", "sidecars", "arc-unpack.lock.json");
const TARGET = "x86_64-pc-windows-msvc";
const DEST = join(root, "src-tauri", "binaries", `arc-unpack-vanta-${TARGET}.exe`);

function readLock() {
  const lock = JSON.parse(readFileSync(LOCK, "utf8"));
  if (typeof lock.url !== "string" || !lock.url.startsWith("https://")) throw new Error("lock: url must be https");
  if (typeof lock.sha256 !== "string" || !/^[0-9a-f]{64}$/.test(lock.sha256)) throw new Error("lock: sha256 must be 64 lowercase hex");
  if (!Number.isSafeInteger(lock.size) || lock.size <= 0) throw new Error("lock: size must be a positive integer");
  return lock;
}

const sha256 = (bytes) => createHash("sha256").update(bytes).digest("hex");

/** Whether the binary on disk is the pinned one. */
function isCurrent(lock) {
  if (!existsSync(DEST)) return false;
  const bytes = readFileSync(DEST);
  return bytes.length === lock.size && sha256(bytes) === lock.sha256;
}

async function download(lock) {
  const response = await fetch(lock.url, { redirect: "follow" });
  if (!response.ok || !response.body) throw new Error(`download failed: HTTP ${response.status}`);
  if (!response.url.startsWith("https://")) throw new Error("download was redirected off https");
  const chunks = [];
  let received = 0;
  for await (const chunk of response.body) {
    received += chunk.length;
    if (received > lock.size) throw new Error(`download is larger than the pinned ${lock.size} bytes`);
    chunks.push(chunk);
  }
  return Buffer.concat(chunks);
}

/** Makes sure the pinned sidecar is in place; downloads it when missing or different. */
export async function ensureSidecars({ log = console.log } = {}) {
  const lock = readLock();
  if (isCurrent(lock)) {
    log(`[sidecar] arc-unpack-vanta ${lock.version} present (sha256 ${lock.sha256.slice(0, 12)}…)`);
    return;
  }
  log(`[sidecar] fetching arc-unpack-vanta ${lock.version} (fork ${lock.forkCommit})…`);
  const bytes = await download(lock);
  const actual = sha256(bytes);
  if (bytes.length !== lock.size) throw new Error(`size mismatch: got ${bytes.length}, pinned ${lock.size}; nothing written`);
  if (actual !== lock.sha256) throw new Error(`SHA-256 mismatch: got ${actual}, pinned ${lock.sha256}; nothing written`);
  mkdirSync(dirname(DEST), { recursive: true });
  const partial = `${DEST}.partial`;
  rmSync(partial, { force: true });
  writeFileSync(partial, bytes, { flag: "wx" });
  renameSync(partial, DEST);
  log(`[sidecar] verified ${bytes.length} bytes, sha256 ${actual}`);
  log(`[sidecar] wrote ${DEST}`);
}

const runDirectly = process.argv[1] && resolve(process.argv[1]).toLowerCase() === fileURLToPath(import.meta.url).toLowerCase();
if (runDirectly) {
  ensureSidecars().catch((err) => {
    console.error(`[sidecar] ${err instanceof Error ? err.message : String(err)}`);
    process.exit(1);
  });
}
