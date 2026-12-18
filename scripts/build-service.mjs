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
 *
 * Reproducible (Step 16.1): no link time stamp (`/Brepro`) and no build-machine
 * paths (`--remap-path-prefix`), so an unchanged service has the same hash in
 * every release and the app does not ask for a needless repair. It also keeps
 * the user name in a home path out of the shipped file.
 */
import { execFileSync } from "node:child_process";
import { existsSync, mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { homedir } from "node:os";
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

/**
 * The compiler flags of a service build, as `CARGO_ENCODED_RUSTFLAGS` (one
 * flag per field, so paths with spaces survive). With `--target` they reach
 * only the service, not build scripts.
 */
export function serviceRustflags({
  srcTauri = SRC_TAURI,
  cargoHome = process.env.CARGO_HOME ?? join(homedir(), ".cargo"),
  rustupHome = process.env.RUSTUP_HOME ?? join(homedir(), ".rustup"),
} = {}) {
  const remap = (from, to) => {
    // Cargo may spell the drive letter either way.
    const spellings = new Set([from, from.charAt(0).toUpperCase() + from.slice(1), from.charAt(0).toLowerCase() + from.slice(1)]);
    return [...spellings].map((path) => `--remap-path-prefix=${path}=${to}`);
  };
  return [
    "-Ctarget-feature=+crt-static",
    "-Clink-arg=/Brepro",
    ...remap(cargoHome, "cargo"),
    // The standard library's sources, when `rust-src` is installed.
    ...remap(rustupHome, "rustup"),
    ...remap(srcTauri, "src-tauri"),
  ].join("\x1f");
}

/** Throws when cargo fails. `env` needs the MSVC environment. */
export function buildService(name, { env = process.env } = {}) {
  const targetDir = join(SRC_TAURI, "target", SERVICES[name]);
  const args = ["build", "-p", name, "--bin", name, "--target", TARGET, "--target-dir", targetDir, "--release"];
  execFileSync("cargo", args, {
    cwd: SRC_TAURI,
    stdio: "inherit",
    env: { ...env, CARGO_ENCODED_RUSTFLAGS: serviceRustflags() },
  });

  const built = join(targetDir, TARGET, "release", `${name}.exe`);
  const wanted = join(SRC_TAURI, "binaries", `${name}-${TARGET}.exe`);
  placeBinary(built, wanted);
  return wanted;
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) {
  for (const name of Object.keys(SERVICES)) console.log(buildService(name));
}
