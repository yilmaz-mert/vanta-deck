// Run with `pnpm test`: what a film's card, the list of videos and the player's settings say.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";
import { cardFoot, firstOptions, LANGUAGES, languageOptions, picksLanguage, placeOf, secondOptions, setupShare, setupState, withFirst, withSecond } from "../src/features/player/player-view.ts";
import { en } from "../src/i18n/en/index.ts";
import { tr } from "../src/i18n/tr/index.ts";
import { formatClock } from "../src/lib/format.ts";

const video = (title, more = {}) => ({ id: title, title, file: `${title}.mkv`, bytes: 1, state: "ready", extra: false, position: null, duration: null, watched: false, playing: false, ...more });
const foot = (episodes, upNext = episodes[0]?.id ?? null, m = tr) => cardFoot({ infoHash: "ab", episodes, upNext }, m);

test("a place in a film", () => {
  assert.deepEqual([0, 9.9, 72, 2472, 3730].map(formatClock), ["0:00", "0:09", "1:12", "41:12", "1:02:10"]);
  assert.equal(formatClock(-3), "0:00");
  assert.equal(placeOf(video("a", { position: 2472, duration: 3423 })), "41:12 / 57:03");
  assert.equal(placeOf(video("a", { position: 72 })), "1:12");
  assert.equal(placeOf(video("a", { duration: 3423 })), null);
});

test("the card of one film", () => {
  const film = (more) => foot([video("Film (2019)", more)]);
  assert.deepEqual(film(), { text: "İzlenmeye hazır", warning: false, goesOn: false, asList: false, series: false });
  assert.deepEqual([film({ position: 2472 }).text, film({ position: 2472 }).goesOn], ["Kaldığın yer: 41:12", true]);
  assert.equal(film({ watched: true }).text, "İzlendi");
  // Seen before, and begun again.
  assert.equal(film({ watched: true, position: 60 }).text, "Kaldığın yer: 1:00");
  assert.equal(film({ playing: true, position: 60 }).text, "Oynatıcıda açık");
  const gone = foot([video("Film (2019)", { state: "missing" })], null);
  assert.deepEqual([gone.text, gone.warning], ["Video dosyası yerinde değil", true]);
});

test("the card of a series", () => {
  const [one, two, three] = ["Show S01E01", "Show S01E02", "Show S01E03"];
  assert.deepEqual([foot([video(one), video(two)]).text, foot([video(one), video(two)]).series], ["2 bölüm, izlenmeye hazır", true]);
  assert.equal(foot([video(one, { watched: true }), video(two), video(three)], two).text, "Sırada: S01E02");
  assert.equal(foot([video(one, { watched: true }), video(two, { position: 72 })], two).text, "Kaldığın yer: S01E02, 1:12");
  assert.equal(foot([video(one, { watched: true }), video(two, { watched: true })], one).text, "2 tanesinin hepsi izlendi");
  assert.equal(foot([video("Film (2019) 1080p"), video("Film (2019) 2160p")], undefined, en).text, "2 videos, ready to watch");
  // Files that are gone are not there to watch.
  assert.equal(foot([video(one), video(two, { state: "missing" }), video(three)]).text, "2 bölüm, izlenmeye hazır");
  assert.equal(foot([video(one, { watched: true }), video(two, { watched: true }), video(three, { state: "missing" })], one).text, "2 tanesinin hepsi izlendi");
  assert.equal(foot([video(one, { state: "missing" }), video("Trailer", { extra: true })], "Trailer").text, "İzlenmeye hazır");
  // Its trailer makes it a list, not a series.
  const extras = foot([video("Film (2019)"), video("Trailer", { extra: true })]);
  assert.deepEqual([extras.asList, extras.series, extras.text], [true, false, "İzlenmeye hazır"]);
});

test("how far the one-time download is", () => {
  assert.equal(setupShare({ phase: "engine", done: 5, total: 10 }), 0.5);
  for (const step of [null, { phase: "program" }, { phase: "starting" }, { phase: "engine", done: 0, total: 0 }]) assert.equal(setupShare(step), null);
  const state = { available: true, ready: false, version: null, step: null, problem: null, playing: null, settings: {} };
  assert.equal(setupState(state), "missing");
  assert.equal(setupState({ ...state, problem: { message: "x", code: null } }), "failed");
  assert.equal(setupState({ ...state, available: false }), "unavailable");
  assert.equal(setupState({ ...state, step: { phase: "program" } }), "setup");
  assert.equal(setupState({ ...state, ready: true, problem: { message: "x", code: null } }), "ready", "it works, whatever once failed");
});

test("the languages are the ones Rust takes", () => {
  const rust = readFileSync(new URL("../src-tauri/src/modules/media/player/model.rs", import.meta.url), "utf8");
  const list = /pub const LANGUAGES: &\[&str\] = &\[([^\]]+)\]/.exec(rust)?.[1] ?? "";
  assert.deepEqual([...LANGUAGES], [...list.matchAll(/"(\w+)"/g)].map((m) => m[1]));
});

test("languages are named and sorted in the interface's language", () => {
  const turkish = languageOptions("tr-TR");
  assert.equal(turkish.length, LANGUAGES.length);
  assert.ok(turkish.every(({ value, label }) => label !== value && label.charAt(0) === label.charAt(0).toLocaleUpperCase("tr-TR")), "each has a name, with a capital");
  const names = turkish.map((l) => l.label);
  assert.ok(names.indexOf("Çekçe") < names.indexOf("Danca") && names.indexOf("Çekçe") > names.indexOf("Azerbaycan dili") && names.includes("İngilizce"));
  assert.ok(languageOptions("en-US").some((l) => l.label === "Turkish"));
});

test("two choices, never the same one twice", () => {
  const languages = languageOptions("tr-TR");
  assert.deepEqual(firstOptions(languages, "Türkçe", true, tr).slice(0, 3), [{ value: "", label: "Dosyanın seçtiği" }, { value: "none", label: "Kapalı" }, { value: "app", label: "Uygulama dili (Türkçe)" }]);
  assert.ok(!firstOptions(languages, "Türkçe", false, tr).some((o) => o.value === "none"));
  assert.ok(!secondOptions(languages, "Türkçe", ["en"], tr).some((o) => o.value === "en"));
  assert.deepEqual(["ja", "en", "", "none"].map((first) => withFirst(["tr", "en"], first)), [["ja", "en"], ["en"], [], ["none"]]);
  assert.deepEqual([withSecond(["tr"], "en"), withSecond(["tr", "en"], ""), withSecond([], "en")], [["tr", "en"], ["tr"], []]);
  assert.deepEqual([["tr"], [], ["none"]].map(picksLanguage), [true, false, false]);
});
