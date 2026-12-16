/**
 * Builds our own Windows service (`src-tauri/crates/vanta-dpi-service`) and
 * puts it where `src-tauri/build.rs` pins it and the Tauri bundler looks for
 * it: `src-tauri/binaries/vanta-dpi-service-<target>.exe` (git-ignored).
 *
 * Only builds and copies: nothing is installed or started.
 *
 * It gets a target folder of its own, so the two cargo runs of `pnpm tauri
 * dev` never wait for or rebuild each other's work. The release build carries
 * its C runtime (`crt-static`): a service must also start on a computer
 * without the Visual C++ runtime.
 */
import { execFileSync } from "node:child_process";
import { copyFileSync, existsSync, mkdirSync, readFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";

const TARGET = "x86_64-pc-windows-msvc";
const SRC_TAURI = join(dirname(fileURLToPath(import.meta.url)), "..", "src-tauri");

/** Throws when cargo fails. `env` needs the MSVC environment. */
export function buildDpiService({ release, env = process.env }) {
  const targetDir = join(SRC_TAURI, "target", "dpi-service");
  const args = ["build", "-p", "vanta-dpi-service", "--bin", "vanta-dpi-service", "--target", TARGET, "--target-dir", targetDir];
  if (release) args.push("--release");
  execFileSync("cargo", args, {
    cwd: SRC_TAURI,
    stdio: "inherit",
    env: release ? { ...env, CARGO_TARGET_X86_64_PC_WINDOWS_MSVC_RUSTFLAGS: "-C target-feature=+crt-static" } : env,
  });

  const built = join(targetDir, TARGET, release ? "release" : "debug", "vanta-dpi-service.exe");
  const wanted = join(SRC_TAURI, "binaries", `vanta-dpi-service-${TARGET}.exe`);
  // An unchanged file keeps its time stamp, so the app is not rebuilt for it.
  if (existsSync(wanted) && readFileSync(wanted).equals(readFileSync(built))) return wanted;
  mkdirSync(dirname(wanted), { recursive: true });
  copyFileSync(built, wanted);
  return wanted;
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) {
  console.log(buildDpiService({ release: process.argv.includes("--release") }));
}
