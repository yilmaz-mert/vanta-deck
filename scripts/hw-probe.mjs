#!/usr/bin/env node
/**
 * `pnpm hw:probe`: shows what `vanta-hw-service` sees on this computer, as
 * JSON. Read only: it installs nothing, starts no service and never writes a
 * fan register.
 *
 * It builds the service, puts PawnIO's official modules into
 * `src-tauri/target/hw-modules/` (size and SHA-256 from `pawnio.lock.json`;
 * the service checks them again) and runs `--probe`. The motherboard and the
 * processor's temperature need the PawnIO driver, installed before by the
 * user, and a terminal run as administrator; without them the rest is shown.
 *
 * `--fetch-only`: only the modules.
 */
import { execFileSync, spawnSync } from "node:child_process";
import { createHash } from "node:crypto";
import { existsSync, mkdirSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import { msvcEnv } from "./msvc-env.mjs";

const SRC_TAURI = join(dirname(fileURLToPath(import.meta.url)), "..", "src-tauri");
const MODULES = join(SRC_TAURI, "target", "hw-modules");

const matches = (bytes, pin) => bytes.length === pin.size && createHash("sha256").update(bytes).digest("hex") === pin.sha256;
const isCurrent = (file) => existsSync(join(MODULES, file.name)) && matches(readFileSync(join(MODULES, file.name)), file);

async function fetchModules() {
  const { modules } = JSON.parse(readFileSync(join(SRC_TAURI, "crates", "vanta-hw-service", "pawnio.lock.json"), "utf8"));
  if (modules.files.every(isCurrent)) return;
  console.error(`[hw:probe] PawnIO.Modules ${modules.version}…`);
  const response = await fetch(modules.url, { redirect: "follow" });
  if (!response.ok) throw new Error(`download failed: HTTP ${response.status}`);
  const bytes = Buffer.from(await response.arrayBuffer());
  if (!matches(bytes, modules)) throw new Error("the archive is not the pinned one; nothing written");
  mkdirSync(MODULES, { recursive: true });
  const archive = join(MODULES, "modules.zip");
  writeFileSync(archive, bytes);
  // Windows' own tar reads zip files.
  const tar = join(process.env.SystemRoot ?? "C:\\Windows", "System32", "tar.exe");
  execFileSync(tar, ["-xf", archive, "-C", MODULES, ...modules.files.map((file) => file.name)], { stdio: "inherit" });
  rmSync(archive);
  const wrong = modules.files.filter((file) => !isCurrent(file));
  if (wrong.length > 0) throw new Error(`not the pinned file: ${wrong.map((file) => file.name).join(", ")}`);
}

try {
  await fetchModules();
  if (!process.argv.includes("--fetch-only")) {
    const args = ["build", "--quiet", "-p", "vanta-hw-service", "--bin", "vanta-hw-service"];
    execFileSync("cargo", args, { cwd: SRC_TAURI, stdio: ["ignore", "inherit", "inherit"], env: msvcEnv() });
    const probe = spawnSync(join(SRC_TAURI, "target", "debug", "vanta-hw-service.exe"), ["--probe", "--modules", MODULES], { stdio: "inherit" });
    process.exit(probe.status ?? 1);
  }
} catch (err) {
  console.error(`[hw:probe] ${err instanceof Error ? err.message : String(err)}`);
  process.exit(1);
}
