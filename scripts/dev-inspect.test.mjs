import assert from "node:assert/strict";
import { test } from "node:test";
import { inspectArgs, PORT, WRY_DEFAULT_ARGS } from "./dev-inspect.mjs";

test("the inspected run keeps wry's own WebView2 arguments and adds only the port", () => {
  const args = inspectArgs();
  assert.ok(args.startsWith(WRY_DEFAULT_ARGS));
  assert.equal(args, `${WRY_DEFAULT_ARGS} --remote-debugging-port=${PORT}`);
});

test("the port is never bound to another address", () => {
  // Chromium's default is 127.0.0.1; an address flag would widen it.
  assert.doesNotMatch(inspectArgs(), /remote-debugging-address/);
});

test("a bad port is refused", () => {
  for (const port of [0, 80, 70000, 9222.5]) assert.throws(() => inspectArgs(port));
});
