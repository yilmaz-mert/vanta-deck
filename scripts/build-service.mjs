/**
 * Builds our own Windows services (`src-tauri/crates/<name>`) and puts each
 * where `src-tauri/build.rs` pins it and the Tauri bundler looks for it:
 * `src-tauri/binaries/<name>-<target>.exe` (git-ignored).
 *
 * Only builds and copies: nothing is installed or started.
 *
 * Always the release build, for `pnpm tauri dev` too: there is one file
 * per service, and what gets installed while developing is what ships. Each carries
 * its C runtime (`crt-static`): a service must also start on a computer
 * without the Visual C++ runtime. Each gets a target folder of its own, so the
 * cargo runs never wait for or rebuild each other's work.
 */
import { execFileSync } from "node:child_process";
import { existsSync, mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";

const TARGET = "x86_64-pc-windows-msvc";
const SRC_TAURI = join(dirname(fileURLToPath(import.meta.url)), "..", "src-tauri");

/** The packages, and what their target folders are called. */
export const SERVICES = { "vanta-dpi-service": "dpi-service", "vanta-hw-service": "hw-service" };

/**
 * Puts `built` at `wanted`. Cargo runs `build.rs` (which pins the file's hash
 * and size) again only for a file newer than its last run. A copy keeps the
 * time stamp of its source on Windows, so the file is written instead: a
 * changed one is always newer. An unchanged one is left alone, so the app is
 * not rebuilt for it.
 */
export function placeBinary(built, wanted) {
  const bytes = readFileSync(built);
  if (existsSync(wanted) && readFileSync(wanted).equals(bytes)) return;
  mkdirSync(dirname(wanted), { recursive: true });
  writeFileSync(wanted, bytes);
}

/** Throws when cargo fails. `env` needs the MSVC environment. */
export function buildService(name, { env = process.env } = {}) {
  const targetDir = join(SRC_TAURI, "target", SERVICES[name]);
  const args = ["build", "-p", name, "--bin", name, "--target", TARGET, "--target-dir", targetDir, "--release"];
  execFileSync("cargo", args, {
    cwd: SRC_TAURI,
    stdio: "inherit",
    env: { ...env, CARGO_TARGET_X86_64_PC_WINDOWS_MSVC_RUSTFLAGS: "-C target-feature=+crt-static" },
  });

  const built = join(targetDir, TARGET, "release", `${name}.exe`);
  const wanted = join(SRC_TAURI, "binaries", `${name}-${TARGET}.exe`);
  placeBinary(built, wanted);
  return wanted;
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) {
  for (const name of Object.keys(SERVICES)) console.log(buildService(name));
}
