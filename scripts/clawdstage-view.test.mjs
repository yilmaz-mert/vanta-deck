// Run with `pnpm test`: what the ClawdStage section shows.
import assert from "node:assert/strict";
import { test } from "node:test";
import { buttonUrl, changesByItself, connectionOf, elapsed, idleChoices, namedButton, ownButtonChange, projectPageOf, projectRows, reportChoices, statusOf, updateOf, validApplicationId, validButtonLabel, whyNoCard } from "../src/features/clawdstage/clawdstage-view.ts";

const OFF = { installed: true, version: "0.0.5", update: null, updating: null, phase: "off", problem: null, enabled: false, agreed: false, pauseInGames: true, pausedByUser: false, pausedByGame: false, hooksMayRemain: false, live: null };
const LIVE = { paused: false, card: null, hooksAgreed: false, hooksInstalled: false };

test("the state says whether it runs, rests or needs the user", () => {
  assert.deepEqual(statusOf(OFF), { status: "off", tone: "idle" });
  assert.deepEqual(statusOf({ ...OFF, phase: "running" }), { status: "running", tone: "ok" });
  assert.deepEqual(statusOf({ ...OFF, phase: "running", live: { ...LIVE, paused: true } }), { status: "paused", tone: "idle" });
  assert.deepEqual(statusOf({ ...OFF, phase: "running", pausedByGame: true, live: LIVE }), { status: "running", tone: "ok" }, "not paused before ClawdStage says so");
  // A game that runs while it is off does not pause anything.
  assert.deepEqual(statusOf({ ...OFF, pausedByGame: true }), { status: "off", tone: "idle" });
  assert.deepEqual(statusOf({ ...OFF, phase: "failed" }), { status: "failed", tone: "error" });
});

test("a newer version keeps its number until it is in place", () => {
  assert.equal(updateOf(OFF, false), null);
  const offered = { ...OFF, enabled: true, update: { version: "0.0.6", needsApp: false } };
  assert.deepEqual(updateOf(offered, false), { version: "0.0.6", doing: "offered" });
  assert.deepEqual(updateOf(offered, true), { version: "0.0.6", doing: "running" });
  // Its files are there, it is being started.
  assert.deepEqual(updateOf({ ...OFF, enabled: true, version: "0.0.6", updating: "0.0.6" }, true), { version: "0.0.6", doing: "running" });
  assert.deepEqual(updateOf({ ...offered, updating: "0.0.6" }, false), { version: "0.0.6", doing: "running" }, "begun before this window was opened");
  assert.equal(updateOf({ ...OFF, updating: "0.0.6" }, true), null, "switched off meanwhile");
  assert.deepEqual(updateOf({ ...OFF, enabled: true, update: { version: "0.1.0", needsApp: true } }, false), { version: "0.1.0", doing: "needsApp" });
});

test("without a card the preview says why", () => {
  const running = { ...OFF, phase: "running", live: LIVE };
  assert.equal(whyNoCard(OFF), "off");
  assert.equal(whyNoCard({ ...running, live: null }), "noAnswer");
  assert.equal(whyNoCard(running), "notConnected", "without the yes none will come");
  assert.equal(whyNoCard({ ...running, live: { ...LIVE, hooksAgreed: true } }), "noCard");
  assert.equal(whyNoCard({ ...running, live: { ...LIVE, card: {} } }), null);
  const paused = { ...running, live: { ...LIVE, card: {}, paused: true } };
  assert.equal(whyNoCard({ ...paused, pausedByUser: true }), "pausedByUser");
  assert.equal(whyNoCard({ ...paused, pausedByUser: true, pausedByGame: true }), "pausedByGame");
});

test("the connection is what ClawdStage says while it answers", () => {
  const running = { ...OFF, agreed: true, phase: "running", live: { ...LIVE, hooksAgreed: true, hooksInstalled: true } };
  assert.deepEqual(connectionOf(running), { said: "connected", connected: true });
  assert.deepEqual(connectionOf({ ...running, live: { ...LIVE, hooksAgreed: true } }), { said: "notThere", connected: true });
  assert.deepEqual(connectionOf({ ...running, live: LIVE }), { said: "notAgreed", connected: false }, "it lost the yes: connecting asks again");
  assert.deepEqual(connectionOf({ ...running, live: { ...LIVE, hooksInstalled: true } }), { said: "hooksLeft", connected: true }, "taken back, but they are still there");
  assert.deepEqual(connectionOf({ ...running, live: null }), { said: "noAnswer", connected: true });
  assert.deepEqual(connectionOf({ ...OFF, agreed: true }), { said: "whileOff", connected: true });
  assert.deepEqual(connectionOf(OFF), { said: "notAgreed", connected: false });
});

test("switched off, nothing is asked again and again", () => {
  assert.equal(changesByItself(OFF), false);
  assert.equal(changesByItself({ ...OFF, phase: "failed" }), false);
  assert.equal(changesByItself({ ...OFF, phase: "stopping" }), true);
  assert.equal(changesByItself({ ...OFF, enabled: true }), true, "it may be started again by itself");
});

test("the line about the project's page is there as long as its button is wanted", () => {
  const card = { projectButton: true, showProject: true };
  assert.equal(projectPageOf({ ...card, projectButton: false }, { projectPage: "public" }), null);
  assert.equal(projectPageOf({ ...card, showProject: false }, { projectPage: null }), "needsName");
  assert.equal(projectPageOf(card, { projectPage: null }), "notAsked", "no card, or not one with the project's name");
  assert.equal(projectPageOf(card, null), "notAsked", "switched off, the last answer counts for nothing");
  for (const page of ["asking", "public", "none", "unknown", "other"]) assert.equal(projectPageOf(card, { projectPage: page }), page);
});

test("an address is sent as a browser would send it", () => {
  assert.equal(buttonUrl(" https://github.com/me "), "https://github.com/me");
  assert.equal(buttonUrl("https://örnek.com/çay?ş=ğ#ı"), "https://xn--rnek-4qa.com/%C3%A7ay?%C5%9F=%C4%9F#%C4%B1");
  assert.equal(buttonUrl("https://a.example/x|y^z?q=[1]{2}`"), "https://a.example/x%7Cy%5Ez?q=%5B1%5D%7B2%7D%60");
  assert.equal(buttonUrl("https://a.example/%C3%A7"), "https://a.example/%C3%A7", "not encoded twice");
  for (const wrong of ["", "github.com/me", "http://github.com/me", "javascript:alert(1)", "https://", "https://me@github.com", "https://me:secret@github.com/", "https://a.example/100%", "https://a.example/#a#b", "https://a.example./", "https://a..b/", "https://[::1]/", "https://a.example:0/"]) assert.equal(buttonUrl(wrong), null, wrong);
  const start = "https://a.example/", long = (path) => ownButtonChange({ label: "Me", url: start + path }, "").wait;
  assert.equal(long("a".repeat(512 - start.length)), undefined);
  assert.equal(long("a".repeat(513 - start.length)), "longUrl");
  assert.equal(long("ç".repeat(90)), "longUrl", "counted as it is sent: six for one");
});

test("the text of a button has 2 to 32 UTF-16 units", () => {
  for (const good of ["ab", " ab ", "a".repeat(32), "🙂", "🙂".repeat(16), "Çayım"]) assert.ok(validButtonLabel(good), good);
  for (const wrong of ["", "a", " a ", "a".repeat(33), "🙂".repeat(17), "a\nb"]) assert.ok(!validButtonLabel(wrong), wrong);
});

test("a button without a text gets one, and only that one changes with the address", () => {
  const github = "https://github.com/me", other = "https://me.example/";
  const named = (label, url, before = "") => namedButton({ label, url }, before).label;
  assert.equal(named("", github), "My GitHub");
  assert.equal(named(" ", "https://www.github.com/me"), "My GitHub");
  assert.equal(named("", other), "My website");
  assert.equal(named("", "https://gist.github.com/me"), "My website");
  assert.equal(named("", "https://github.com.evil.example/"), "My website");
  assert.equal(named("My GitHub", other, github), "My website");
  assert.equal(named("My website", github, other), "My GitHub");
  assert.equal(named("Hello", other, github), "Hello");
  assert.equal(named("My website", github, github), "My website", "not the one that came with GitHub, so the user's");
  assert.equal(named("My GitHub", "", github), "", "its address gone, it goes too");
  assert.equal(named("", "github.com/me"), "", "none for what is no address");
});

test("the user's own button is sent whole, or not at all", () => {
  const url = "https://github.com/me";
  assert.deepEqual(ownButtonChange({ label: " Me ", url: " https://github.com/ş " }, ""), { send: { customButton: true, customButtonLabel: "Me", customButtonUrl: "https://github.com/%C5%9F" } });
  assert.deepEqual(ownButtonChange({ label: " ", url: "" }, url), { send: { customButton: false, customButtonLabel: "", customButtonUrl: "" } }, "both empty: taken back");
  assert.deepEqual(ownButtonChange({ label: "Me", url: "" }, ""), { wait: "needsUrl" });
  assert.deepEqual(ownButtonChange({ label: "Me", url: "" }, url), { wait: "stillThere" }, "the card still has the old one");
  assert.deepEqual(ownButtonChange({ label: "Me", url: "http://github.com" }, ""), { wait: "badUrl" });
  assert.deepEqual(ownButtonChange({ label: "M", url }, ""), { wait: "badLabel" });
});

test("the time on the card", () => {
  assert.equal(elapsed(1000, 188_000), "3:07");
  assert.equal(elapsed(0, 3_729_000), "1:02:09");
  assert.equal(elapsed(5000, 1000), "0:00", "a clock that is a little off");
});

test("a time set elsewhere is one of the choices", () => {
  assert.deepEqual(reportChoices(20), [10, 20, 60, 120]);
  assert.deepEqual(reportChoices(45), [10, 20, 45, 60, 120]);
  assert.deepEqual(idleChoices(0), [0, 5, 30]);
  assert.deepEqual(idleChoices(30), [0, 5, 30], "the way back to 0 stays");
  assert.deepEqual(idleChoices(12), [0, 5, 12, 30]);
});

test("a hidden project is there once, as the entry that shows it again", () => {
  const live = {
    projects: [
      { path: "C:\\a", name: "a", hidden: false },
      { path: "C:\\work\\client", name: "client", hidden: true },
    ],
    hidden: ["C:\\work", "old"],
  };
  assert.deepEqual(projectRows(live).map((row) => (row.kind === "seen" ? `hide ${row.project.path}` : `show ${row.entry}`)), ["hide C:\\a", "show C:\\work", "show old"]);
});

test("a Discord application id", () => {
  for (const good of ["", " ", "12345678901234567", " 12345678901234567890 "]) assert.ok(validApplicationId(good), good);
  for (const bad of ["1", "1234567890123456", "123456789012345678901", "abc"]) assert.ok(!validApplicationId(bad), bad);
});
