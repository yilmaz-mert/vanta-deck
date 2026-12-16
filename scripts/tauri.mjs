#!/usr/bin/env node
/**
 * `pnpm tauri …` wrapper.
 *
 * On Windows, if no MSVC developer environment is active (no VCINSTALLDIR),
 * it locates a Visual Studio install that actually has the x64 C++ toolset
 * (`vswhere -requires …VC.Tools.x86.x64`), loads its `vcvars64.bat`
 * environment and runs the Tauri CLI inside it. This stops rustc from picking
 * a newer-but-incomplete VS install (LNK1104: msvcrt.lib).
 *
 * On other platforms, or when the environment is already set up, it just
 * forwards to the Tauri CLI. Arguments and exit code pass through unchanged.
 *
 * Before `dev` and `build` it makes sure the pinned `arc-unpack-vanta`
 * sidecar is in `src-tauri/binaries/` (`fetch-sidecars.mjs`: fetched when
 * missing or when its SHA-256 differs from the lock file), and builds
 * `vanta-dpi-service` into the same folder (`build-dpi-service.mjs`), so that
 * `build.rs` can pin it. An installer gets both as `externalBin`; plain
 * `cargo` would refuse to compile without every file listed there, which is
 * why the service is added to that list here and not in `tauri.conf.json`.
 */
import { execFileSync, spawn } from "node:child_process";
import { existsSync } from "node:fs";
import { createRequire } from "node:module";
import { join } from "node:path";
import { buildDpiService } from "./build-dpi-service.mjs";
import { ensureSidecars } from "./fetch-sidecars.mjs";

const require = createRequire(import.meta.url);
const tauriCli = require.resolve("@tauri-apps/cli/tauri.js");
const args = process.argv.slice(2);
const BUNDLED = ["binaries/arc-unpack-vanta", "binaries/vanta-dpi-service"];

function loadMsvcEnv() {
  const installerDir = join(process.env["ProgramFiles(x86)"] ?? "C:\\Program Files (x86)", "Microsoft Visual Studio", "Installer");
  const vswhere = join(installerDir, "vswhere.exe");
  if (!existsSync(vswhere)) {
    console.warn("[tauri wrapper] vswhere.exe not found; running without MSVC environment.");
    return process.env;
  }

  const installPath = execFileSync(
    vswhere,
    ["-latest", "-products", "*", "-requires", "Microsoft.VisualStudio.Component.VC.Tools.x86.x64", "-property", "installationPath"],
    { encoding: "utf8" },
  ).trim();
  const vcvars = installPath && join(installPath, "VC", "Auxiliary", "Build", "vcvars64.bat");
  if (!vcvars || !existsSync(vcvars)) {
    console.warn("[tauri wrapper] No VS install with the x64 C++ toolset found; running without MSVC environment.");
    return process.env;
  }

  // vcvars64.bat calls vswhere from PATH; make it resolvable to avoid noise.
  const PATH = `${installerDir};${process.env.PATH ?? ""}`;
  const dump = execFileSync("cmd.exe", ["/d", "/s", "/c", `"call "${vcvars}" >nul 2>&1 && set"`], {
    encoding: "utf8",
    env: { ...process.env, PATH },
    windowsVerbatimArguments: true,
    maxBuffer: 16 * 1024 * 1024,
  });

  const env = {};
  for (const line of dump.split(/\r?\n/)) {
    const eq = line.indexOf("=", 1); // skip cmd's hidden "=C:=…" vars
    if (eq > 0) env[line.slice(0, eq)] = line.slice(eq + 1);
  }
  if (!env.VCINSTALLDIR) {
    console.warn("[tauri wrapper] vcvars64.bat did not set VCINSTALLDIR; running without MSVC environment.");
    return process.env;
  }
  console.log(`[tauri wrapper] MSVC environment: ${installPath}`);
  return env;
}

if (args[0] === "dev" || args[0] === "build") {
  try {
    await ensureSidecars();
  } catch (err) {
    console.error(`[tauri wrapper] sidecar: ${err instanceof Error ? err.message : String(err)}`);
    process.exit(1);
  }
}

const env = process.platform === "win32" && !process.env.VCINSTALLDIR ? loadMsvcEnv() : process.env;

if (process.platform === "win32" && (args[0] === "dev" || args[0] === "build")) {
  const release = args[0] === "build" ? !args.includes("--debug") : args.includes("--release");
  try {
    buildDpiService({ release, env });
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
