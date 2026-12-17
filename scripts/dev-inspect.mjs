#!/usr/bin/env node
/**
 * `pnpm dev:inspect`: `pnpm tauri dev` with the WebView2 debugging port open,
 * so the running app can be inspected (screenshots, layout shifts, console)
 * with the developer's real data.
 *
 * - Development only: this script only ever starts `tauri dev`. Nothing in
 *   the app opens the port; a release build never sees this variable.
 * - Chromium binds the port to 127.0.0.1 unless told otherwise, and we never
 *   pass `--remote-debugging-address`. Still, while it is open any program on
 *   this PC can drive the app: close it when the inspection is done.
 * - The variable replaces the arguments wry would have given WebView2, so its
 *   defaults are repeated here.
 */
import { spawn } from "node:child_process";
import { connect } from "node:net";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";

export const PORT = 9222;
/** wry 0.58 `webview2/mod.rs`: what WebView2 gets when the app sets nothing. */
export const WRY_DEFAULT_ARGS = "--disable-features=msWebOOUI,msPdfOOUI,msSmartScreenProtection";

/** The value of `WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS` for an inspected run. */
export function inspectArgs(port = PORT) {
  if (!Number.isInteger(port) || port < 1024 || port > 65535) throw new Error(`bad port ${port}`);
  return `${WRY_DEFAULT_ARGS} --remote-debugging-port=${port}`;
}

/** True when something already answers on 127.0.0.1:`port` (another browser, an earlier run). */
function portTaken(port) {
  return new Promise((done) => {
    const socket = connect({ host: "127.0.0.1", port });
    socket.once("connect", () => {
      socket.destroy();
      done(true);
    });
    socket.once("error", () => done(false));
  });
}

async function main() {
  if (await portTaken(PORT)) {
    console.error(`[dev:inspect] 127.0.0.1:${PORT} is already in use; close that program first.`);
    process.exit(1);
  }
  console.log(`[dev:inspect] WebView2 debugging on 127.0.0.1:${PORT} (development only).`);
  console.log("[dev:inspect] While it runs, any program on this PC can drive the app. Close it when done.");
  const wrapper = join(dirname(fileURLToPath(import.meta.url)), "tauri.mjs");
  const env = { ...process.env, WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS: inspectArgs() };
  const child = spawn(process.execPath, [wrapper, "dev", ...process.argv.slice(2)], { stdio: "inherit", env });
  child.on("exit", (code, signal) => process.exit(signal ? 1 : (code ?? 1)));
  for (const sig of ["SIGINT", "SIGTERM"]) process.on(sig, () => child.kill(sig));
}

const runDirectly = process.argv[1] && resolve(process.argv[1]).toLowerCase() === fileURLToPath(import.meta.url).toLowerCase();
if (runDirectly) await main();
