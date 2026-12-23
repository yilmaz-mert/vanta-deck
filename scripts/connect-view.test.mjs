// Run with `pnpm test`: which screen Cloud Save shows before and right after Drive is connected.
import assert from "node:assert/strict";
import { test } from "node:test";
import { afterConnect, connectView, lostText, showsArchives } from "../src/features/cloud-save/connect-view.ts";
import { en } from "../src/i18n/en/index.ts";
import { tr } from "../src/i18n/tr/index.ts";

const idle = { busy: false, failed: false };
const release = { connectionLost: false, connecting: null, builtInClient: true, clientConfigured: false };

test("a first visit has one button; the own client is folded at the bottom", () => {
  assert.deepEqual(connectView(release, idle), { panel: "first", button: "connect", waiting: null, guide: "advanced" });
  assert.equal(connectView({ ...release, clientConfigured: true }, idle).guide, "advanced");
});

test("a failed try turns the button into 'try again', whoever is asked", () => {
  assert.equal(connectView(release, { busy: false, failed: true }).button, "retry");
  assert.equal(connectView({ ...release, connectionLost: true }, { busy: false, failed: true }).button, "retry");
});

test("waiting: for this window's own try, and for one that was started before the page was loaded", () => {
  assert.equal(connectView(release, { busy: true, failed: false }).waiting, "opening");
  assert.equal(connectView({ ...release, connecting: "waiting" }, idle).waiting, "waiting");
});

test("once Google answered, the page no longer says that it waits there", () => {
  assert.equal(connectView({ ...release, connecting: "finishing" }, { busy: true, failed: false }).waiting, "finishing");
});

test("a build without a client shows the guide itself, also with an own client stored", () => {
  const dev = { ...release, builtInClient: false };
  assert.deepEqual(connectView(dev, idle), { panel: null, button: null, waiting: null, guide: "open" });
  assert.deepEqual(connectView({ ...dev, clientConfigured: true }, idle), { panel: null, button: null, waiting: null, guide: "open" });
});

test("a lost connection is not a first visit; a stored own client is enough to renew it", () => {
  const lost = { ...release, connectionLost: true };
  assert.deepEqual(connectView(lost, idle), { panel: "lost", button: "reconnect", waiting: null, guide: "advanced" });
  assert.deepEqual(connectView({ ...lost, builtInClient: false, clientConfigured: true }, idle), { panel: "lost", button: "reconnect", waiting: null, guide: "advanced" });
  // Nothing to connect with: it still says what happened, above the guide.
  assert.deepEqual(connectView({ ...lost, builtInClient: false }, idle), { panel: "lost", button: null, waiting: null, guide: "open" });
});

test("closed games are said to be noted only while backups are automatic", () => {
  assert.equal(lostText({ autoBackup: true }), "lostNoted");
  assert.equal(lostText({ autoBackup: false }), "lostKept");
});

test("the disk scan comes after connecting, but is not taken from someone who uses it", () => {
  const never = { connected: false, connectionLost: false };
  assert.equal(showsArchives(never, 0), false);
  assert.equal(showsArchives(never, 2), true);
  assert.equal(showsArchives({ ...never, connectionLost: true }, 0), true);
  assert.equal(showsArchives({ ...never, connected: true }, 0), true);
});

test("'ready' says what is true, once, and only right after connecting", () => {
  const now = { justConnected: true, autoBackup: true, library: "games" };
  assert.equal(afterConnect(now).line, "ready");
  assert.equal(afterConnect({ ...now, autoBackup: false }).line, "readyManual");
  assert.equal(afterConnect({ ...now, justConnected: false }).line, null);
  assert.equal(afterConnect({ ...now, library: "unread" }).line, null);
  // The empty library says it instead of the line.
  assert.deepEqual(afterConnect({ ...now, library: "empty" }), { line: null, empty: "auto" });
  assert.deepEqual(afterConnect({ ...now, library: "empty", autoBackup: false }), { line: null, empty: "manual" });
  assert.deepEqual(afterConnect({ ...now, library: "empty", justConnected: false }), { line: null, empty: "plain" });
});

test("a newcomer reads no jargon and no em dash", () => {
  for (const m of [tr, en]) {
    const { steps, ownClient, ownClientBody, ownFormTitle, advanced, stored, inBrowser, withStored, ...plain } = m.cloud.connect;
    const { timeout, clientRejected, ...failures } = m.errors.driveConnect;
    const said = [...Object.values(plain).flat(), ...Object.values(failures), timeout(5)];
    for (const text of said) {
      assert.equal(typeof text, "string");
      assert.doesNotMatch(text, /drive\.file|OAuth|istemci|client|sürümlü|versioned|token|—/i);
    }
    assert.equal(plain.quickSteps.length, 3);
  }
});
