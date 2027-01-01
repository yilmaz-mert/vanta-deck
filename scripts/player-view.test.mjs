// Run with `pnpm test`: what a film's card, the list of videos and the player's settings say.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";
import { callable, canOpen, cardFoot, comingSaid, firstOptions, LANGUAGES, languageOptions, picksLanguage, placeOf, runningFoot, secondOptions, setupShare, setupState, withFirst, withSecond } from "../src/features/player/player-view.ts";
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

const coming = (flow, more = {}) => ({ parts: [[0, 0.3]], flow, fetch: "arriving", called: false, ...more });
const arriving = (title, flow, more = {}, rest = {}) => video(title, { state: "arriving", coming: coming(flow, more), ...rest });

test("a video that arrives says how it can be watched, or what stops it", () => {
  const said = (flow, more, preparing = false, m = tr) => comingSaid(coming(flow, more), preparing, m);
  assert.deepEqual(said({ kind: "now" }), { short: "İzlenebilir", text: "Kesintisiz izlenebilir" });
  assert.deepEqual(said({ kind: "in", seconds: 250 }), { short: "~4 dk sonra", text: "Kesintisiz izlemek için yaklaşık 4 dk beklemek gerek" });
  assert.equal(said({ kind: "tooSlow" }).text, "Bu hızla kesintisiz izlenemez");
  assert.equal(said({ kind: "unknown" }, { fetch: "gameMode" }).text, "Oyun modu ya da bir kural indirmeyi duraklattı");
  // All that is ahead is there: it does not matter that nothing more comes.
  assert.equal(said({ kind: "now" }, { fetch: "nobody" }).short, "İzlenebilir");
  assert.equal(said({ kind: "in", seconds: 250 }, {}, true).short, "Hazırlanıyor");
  for (const fetch of ["nobody", "offline", "paused", "gameMode", "makesWay", "checking", "failed"]) for (const m of [tr, en]) assert.ok(said({ kind: "unknown" }, { fetch }, false, m).text.length > 5);
});

test("what one can wait for, and what can be opened", () => {
  const of = (flow, more) => arriving("a", flow, more);
  assert.deepEqual([of({ kind: "in", seconds: 9 }), of({ kind: "now" }), of({ kind: "now" }, { called: true }), of({ kind: "unknown" }, { fetch: "failed" }), video("a", { coming: null })].map(callable), [true, false, true, false, false]);
  assert.deepEqual([of({ kind: "tooSlow" }), of({ kind: "unknown" }, { fetch: "failed" }), video("a", { coming: null }), video("a", { state: "missing", coming: null })].map(canOpen), [true, false, true, false]);
});

test("the card of a download that still runs", () => {
  const foot = (episodes, upNext = null, preparing = null) => {
    const shown = runningFoot({ infoHash: "ab", episodes, upNext }, preparing, tr);
    return shown && [shown.episode.id, shown.text];
  };
  const wait = { kind: "in", seconds: 250 };
  assert.equal(foot([]), null);
  assert.deepEqual(foot([arriving("Film (2019)", wait)]), ["Film (2019)", "Kesintisiz izlemek için yaklaşık 4 dk beklemek gerek"]);
  // Nothing of any is there: the first one; then the one that is next.
  const two = [arriving("Show S01E01", wait), arriving("Show S01E02", { kind: "now" })];
  assert.deepEqual(foot(two)[0], "Show S01E01");
  assert.deepEqual(foot(two, "Show S01E02"), ["Show S01E02", "S01E02: Kesintisiz izlenebilir"]);
  assert.deepEqual(foot(two, "Show S01E02", "Show S01E01"), ["Show S01E01", "S01E01: Hazırlanıyor: ilk kısım inince film başlar"]);
  assert.deepEqual(foot([video("Show S01E01", { coming: null, position: 72 }), two[1]], "Show S01E01")[1], "S01E01: Kaldığın yer: 1:12");
  assert.equal(foot([arriving("Film (2019)", wait, {}, { playing: true })])[1], "Oynatıcıda açık");
  // The one before it was watched, and this one cannot begin yet: it is told, not the old one.
  assert.equal(foot([video("Show S01E01", { coming: null, watched: true }), two[1]], "Show S01E01")[0], "Show S01E02");
  assert.equal(foot([video("Show S01E01", { coming: null, watched: true }), video("Show S01E02", { coming: null, watched: true })], "Show S01E01")[0], "Show S01E01");
  assert.deepEqual(foot([arriving("Film (2019)", wait), video("Trailer", { extra: true, coming: null })], "Trailer")[0], "Film (2019)");
  const stopped = { state: "checking", coming: coming({ kind: "unknown" }, { fetch: "failed" }) };
  assert.equal(foot([video("Film (2019)", stopped)])[1], "İndirme bir hata yüzünden durdu");
});
