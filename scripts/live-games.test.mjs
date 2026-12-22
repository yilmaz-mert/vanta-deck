// Run with `pnpm test`: which games count as running, and which are only waited for.
import assert from "node:assert/strict";
import { test } from "node:test";
import { withStatus } from "../src/lib/live-games.ts";

const none = { running: {}, awaiting: {} };
const status = (gameId, running, startedAt, awaiting = false) => ({ gameId, running, startedAt, awaiting });

test("a game Steam was asked for is waited for, then runs from its own start, then is gone", () => {
  const waiting = withStatus(none, status("a", true, 100, true), 0);
  assert.deepEqual(waiting, { running: { a: 100 }, awaiting: { a: true } });
  const playing = withStatus(waiting, status("a", true, 130), 0);
  assert.deepEqual(playing, { running: { a: 130 }, awaiting: {} });
  assert.deepEqual(withStatus(playing, status("a", false, null), 0), none);
});

test("a game that never came leaves nothing behind; the others stay", () => {
  const both = withStatus(withStatus(none, status("a", true, 100, true), 0), status("b", true, null), 90);
  assert.deepEqual(withStatus(both, status("a", false, null), 0), { running: { b: 90 }, awaiting: {} });
  assert.deepEqual(both.awaiting, { a: true }, "the one before is not touched");
});
