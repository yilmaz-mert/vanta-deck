import assert from "node:assert/strict";
import { test } from "node:test";
import { mark, pageMarks } from "../src/lib/page-marks.ts";

test("a page sends the first time of each moment, and leaves out what did not come", (t) => {
  let now = 80;
  t.mock.method(performance, "now", () => now);

  mark("script");
  now = 120;
  mark("commit");
  now = 130;
  mark("commit");
  now = 1650;
  assert.deepEqual(pageMarks(), { script: 80, commit: 120, sent: 1650 }, "the data did not come in time");

  mark("data");
  now = 1700;
  assert.deepEqual(pageMarks(), { script: 80, commit: 120, data: 1650, sent: 1700 });
});
