#!/usr/bin/env node
/**
 * `pnpm tauri …` wrapper.
 *
 * Runs the Tauri CLI inside an MSVC environment (`msvc-env.mjs`). Arguments
 * and exit code pass through unchanged.
 *
 * Before `dev` and `build` it makes sure the pinned `arc-unpack-vanta`
 * sidecar is in `src-tauri/binaries/` (`fetch-sidecars.mjs`: fetched when
 * missing or when its SHA-256 differs from the lock file), and builds
 * `vanta-dpi-service` into the same folder (`build-dpi-service.mjs`), so that
 * `build.rs` can pin it. An installer gets both as `externalBin`; plain
 * `cargo` would refuse to compile without every file listed there, which is
 * why the service is added to that list here and not in `tauri.conf.json`.
 */
import { spawn } from "node:child_process";
import { createRequire } from "node:module";
import { buildDpiService } from "./build-dpi-service.mjs";
import { ensureSidecars } from "./fetch-sidecars.mjs";
import { msvcEnv } from "./msvc-env.mjs";

const require = createRequire(import.meta.url);
const tauriCli = require.resolve("@tauri-apps/cli/tauri.js");
const args = process.argv.slice(2);
const BUNDLED = ["binaries/arc-unpack-vanta", "binaries/vanta-dpi-service"];

if (args[0] === "dev" || args[0] === "build") {
  try {
    await ensureSidecars();
  } catch (err) {
    console.error(`[tauri wrapper] sidecar: ${err instanceof Error ? err.message : String(err)}`);
    process.exit(1);
  }
}

const env = msvcEnv();

if (process.platform === "win32" && (args[0] === "dev" || args[0] === "build")) {
  try {
    buildDpiService({ env });
  } catch (err) {
    console.error(`[tauri wrapper] vanta-dpi-service: ${err instanceof Error ? err.message : String(err)}`);
    process.exit(1);
  }
  // Right after the command: what follows `--` belongs to cargo.
  if (args[0] === "build") args.splice(1, 0, "--config", JSON.stringify({ bundle: { externalBin: BUNDLED } }));
}

const child = spawn(process.execPath, [tauriCli, ...args], { stdio: "inherit", env });
child.on("exit", (code, signal) => process.exit(signal ? 1 : (code ?? 1)));
for (const sig of ["SIGINT", "SIGTERM"]) process.on(sig, () => child.kill(sig));
