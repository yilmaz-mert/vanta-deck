import assert from "node:assert/strict";
import { test } from "node:test";
import { pageFailure } from "../src/lib/page-failure.ts";

function thrown(name, message, stack) {
  const error = new Error(message);
  error.name = name;
  error.stack = `${name}: ${message}\n${stack}`;
  return error;
}

test("the log learns the error, and where in which script it was thrown", () => {
  const error = thrown(
    "TypeError",
    "Cannot read properties of undefined (reading 'title')",
    "    at Xe (http://tauri.localhost/assets/LibraryPage-Bx1_q.js:1:2345)\n    at Ut (http://tauri.localhost/assets/index-Cc.js:8:42)",
  );
  assert.deepEqual(pageFailure("library", error), {
    page: "library",
    kind: "TypeError",
    message: "Cannot read properties of undefined (reading 'title')",
    at: "LibraryPage-Bx1_q.js:1:2345",
  });
});

test("a script that could not be loaded is named, not its address", () => {
  const message = "Failed to fetch dynamically imported module: http://localhost:1420/src/features/network/NetworkPage.tsx?t=17";
  const failure = pageFailure("network", thrown("TypeError", message, ""));
  assert.equal(failure.message, "Failed to fetch dynamically imported module: NetworkPage.tsx");
  assert.equal(failure.at, null);
});

test("the message is not taken for the place, a long one is cut, and anything may be thrown", () => {
  const failure = pageFailure(null, thrown("Error", `no a.js:1:2 ${"x".repeat(900)}`, "    at http://tauri.localhost/assets/b.js:3:4"));
  assert.equal(failure.at, "b.js:3:4");
  assert.equal(failure.message.length, 500);
  for (const other of ["Hades II", undefined, null, { title: "Hades II" }]) {
    assert.deepEqual(pageFailure(null, other), { page: null, kind: "", message: "", at: null });
  }
});
