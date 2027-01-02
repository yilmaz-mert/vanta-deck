/** What the films' page shows, in which order, and what its buttons say. Run: `pnpm test`. */
import assert from "node:assert/strict";
import { test } from "node:test";
import * as view from "../src/features/media/media-view.ts";
import { addAction, startChosen, withAll } from "../src/features/media/scan-view.ts";
import { getT, setLocale } from "../src/i18n/index.ts";
import { fold } from "../src/lib/fold.ts";

const up = (season = null, episode = null, absolute = null, fileId = "f") => ({ pack: "p", fileId, season, episode, absolute });
const card = (o = {}) => ({ id: o.name ?? "x", kind: "film", anime: false, name: "Film", names: [], year: null, coverPath: null, addedAt: 0, seenAt: null, videos: 1, state: "ready", watched: false, seconds: 6000, left: 6000, goesOn: false, upNext: up(), ask: null, ...o });
const version = (fileId, o = {}) => ({ fileId, pack: "p", fileName: fileId, bytes: 1, state: "ready", resolution: null, hdr: null, audio: [], subtitles: [], position: null, duration: 3000, watched: false, ...o });
const episode = (number, versions, o = {}) => ({ season: 1, number, numberTo: null, absolute: null, name: null, summary: null, airDay: null, airAt: null, runtime: null, versions, ...o });
const seen = (n, o = {}) => episode(n, [version(`e${n}`, { watched: true })], o);
const here = (n, o = {}) => episode(n, [version(`e${n}`)], o);
const season = (episodes, number = 1) => ({ number, episodes });
const page = (seasons, next, o = {}) => ({ card: card({ kind: "series", upNext: next === null ? null : up(1, 1, null, next), ...o }), seasons, versions: [], unplaced: [], extras: [], why: null });
const filter = (o) => ({ query: "", asks: false, time: 0, sort: "name", unseen: false, ...o });
const names = (titles) => titles.map((t) => t.name);
const tr = () => (setLocale("tr"), getT());
const en = () => (setLocale("en"), getT());

test("the search finds a name however it is typed, in both languages", () => {
  const titles = [card({ name: "Iron Sky" }), card({ name: "Kıyı" }), card({ name: "Işık" }), card({ name: "Amélie" }), card({ name: "Çöl", names: ["dune col gezegeni"] })];
  for (const language of ["tr", "en"]) {
    setLocale(language);
    for (const [query, name] of [["iron", "Iron Sky"], ["IRON", "Iron Sky"], ["kiyi", "Kıyı"], ["KIYI", "Kıyı"], ["IŞIK", "Işık"], ["isik", "Işık"], ["Amelie", "Amélie"], ["dune", "Çöl"], [" İRON ", "Iron Sky"]]) {
      assert.deepEqual(names(view.pick(titles, filter({ query }))), [name], `${language} ${query}`);
    }
  }
  assert.equal(fold("GÖRÜNÜM"), "gorunum");
});

test("with a time picked: what fits, then what was seen, then what nobody measured", () => {
  const titles = [card({ name: "A", left: null, seconds: null }), card({ name: "B", watched: true }), card({ name: "C" }), card({ name: "D", left: 9000 }), card({ name: "E", watched: true, goesOn: true, left: 900 }), card({ name: "F", upNext: null, state: "away", left: null })];
  tr();
  assert.deepEqual(names(view.pick(titles, filter({ time: 120 }))), ["C", "E", "B", "A"]);
  assert.deepEqual(names(view.pick(titles, filter({ sort: "length" }))), ["E", "B", "C", "D", "A", "F"]);
});

test("without what was seen: one begun again stays", () => {
  const titles = [card({ name: "A" }), card({ name: "B", watched: true }), card({ name: "C", watched: true, goesOn: true })];
  assert.deepEqual(names(view.pick(titles, filter({ unseen: true }))), ["A", "C"]);
  assert.deepEqual(names(view.pick(titles, filter({ unseen: false }))), ["A", "B", "C"]);
});

test("anime has its own tab, its films too, and only Hepsi has everything", () => {
  const titles = [card({ name: "film" }), card({ name: "series", kind: "series" }), card({ name: "anime", kind: "series", anime: true }), card({ name: "anime film", anime: true })];
  const held = Object.fromEntries(view.TABS.map((tab) => [tab, names(view.ofTab(titles, tab))]));
  assert.deepEqual(held, { all: ["film", "series", "anime", "anime film"], film: ["film"], series: ["series"], anime: ["anime", "anime film"] });
});

test("a question is shown though its title was seen", () => {
  const titles = [card({ name: "A" }), card({ name: "B", watched: true, ask: "episode" }), card({ name: "C", ask: "sameFilm", anime: true })];
  assert.deepEqual(names(view.pick(titles, filter({ asks: true, unseen: true }))), ["B", "C"]);
});

test("only a title that can open nothing waits for its drive", () => {
  const away = { state: "away", upNext: null };
  assert.equal(view.waitsForDrive([card(away), card({ ...away, state: "gone" }), card({ state: "away" }), card()]), 1);
});

test("a folder: what is called like a film is ticked, what was left out before is not", () => {
  const group = (id, o = {}) => ({ id, name: `${id}`, kind: "film", year: null, sure: true, unwanted: false, videos: 1, bytes: 1, folder: "", ...o });
  const groups = [group(0), group(1, { unwanted: true }), group(2, { sure: false })];
  const first = startChosen(groups);
  assert.deepEqual([...first], [0]);
  const sure = groups.filter((g) => g.sure);
  const some = withAll(new Set([0, 2]), sure, true);
  assert.deepEqual([...some].sort(), [0, 1, 2]);
  assert.deepEqual([...withAll(some, sure, false)], [2], "what is not among them stays");
  assert.deepEqual([...first], [0], "nothing is changed in place");
  assert.equal(addAction({ reads: false, groups }, 0, false), "folder");
  assert.equal(addAction({ reads: false, groups }, 0, true), "folder");
  assert.equal(addAction({ reads: true, groups }, 0, true), "leave", "or the next read brings it in");
  assert.equal(addAction({ reads: true, groups: groups.slice(1) }, 0, false), "none");
  assert.equal(addAction({ reads: true, groups: groups.slice(1) }, 0, true), "said", "what the folder is can be said at any time");
  assert.equal(addAction({ reads: true, groups }, 1, true), "titles");
});

test("a series stays in the row on top between two episodes", () => {
  const series = (o) => card({ kind: "series", ...o });
  const titles = [
    card({ name: "begun", goesOn: true, seenAt: 1 }),
    series({ name: "next", seenAt: 5 }),
    series({ name: "all seen", seenAt: 6, watched: true }),
    series({ name: "never", seenAt: null }),
    series({ name: "on its way", seenAt: 7, state: "arriving" }),
    card({ name: "left at its start", seenAt: 8 }),
    series({ name: "no file", seenAt: 9, upNext: null, state: "away" }),
  ];
  assert.deepEqual(names(view.goingOn(titles)), ["next", "begun"]);
});

test("a card says how it stands", () => {
  const m = tr();
  const line = (o) => view.cardLine(card(o), null, m);
  for (const [state, text] of [["checking", "Denetleniyor"], ["waiting", "İndirmesi bekleniyor"], ["away", "Diski bağlı değil"]]) {
    assert.equal(line({ upNext: null, state }), text);
    assert.equal(view.watchLabel(card({ upNext: null, state }), m), text, "and the button says the same");
  }
  assert.equal(line({ state: "arriving" }), "İniyor");
  assert.equal(line({ kind: "series", upNext: up(1, 1) }), "Sırada S1 B1", "the ninth may be on its way");
  assert.equal(line({ kind: "series", state: "arriving", upNext: up(null, null, 28) }), "İniyor · B28");
  assert.equal(line({ goesOn: true, left: 3000 }), "50 dk kaldı");
  assert.equal(line({ watched: true, year: 2019 }), "İzlendi · 2019");
  assert.equal(line({ ask: "sameFilm", upNext: null, state: "away" }), "Aynı film mi?");
});

test("the button of a series that was seen does not start it again as if nothing was", () => {
  const m = tr();
  const label = (o) => view.watchLabel(card({ kind: "series", upNext: up(1, 1), ...o }), m);
  assert.equal(label({}), "S1 B1'i izle");
  assert.equal(label({ goesOn: true }), "Devam et: S1 B1");
  assert.equal(label({ watched: true }), "Yeniden izle: S1 B1");
  assert.equal(view.watchLabel(card({ kind: "series", watched: true, upNext: up(1, 1) }), en()), "Watch S1 E1 again");
  assert.equal(view.watchLabel(card({ watched: true }), tr()), "Yeniden izle");
  assert.equal(view.standLine(page([season([seen(1)])], "e1", { watched: true }), m), "Buradakilerin hepsi izlendi");
  assert.match(view.standLine(page([], null, { state: "away" }), m) ?? "", /Diski takınca/);
  assert.equal(view.standLine(page([], null, { state: "checking" }), m), null);
});

test("an episode that is skipped is told of", () => {
  const m = tr();
  const line = (episodes, next, number = 1) => view.standLine(page([season(episodes, number)], next), m);
  assert.equal(line([seen(1), here(2)], "e2"), null);
  assert.equal(line([seen(3), here(5)], "e5"), "Arada B4 var, şu an izlenemiyor.");
  assert.equal(line([seen(3), here(7)], "e7"), "Arada B4–6 var, şu an izlenemiyor.");
  assert.equal(line([here(5)], "e5"), null, "nothing was seen of it");
  assert.equal(line([seen(3, { numberTo: 4 }), here(5)], "e5"), null, "the file holds two");
  assert.equal(line([seen(3), episode(4, [version("e4", { watched: true, state: "gone" })]), here(5)], "e5"), null, "seen and deleted");
  assert.equal(line([seen(1), here(3)], "e3", 0), null, "specials have no order");
  assert.equal(line([seen(1), here(2), here(3), here(4), here(5)], "e5"), null, "they can be opened");
  assert.equal(line([seen(1), here(2, { numberTo: 3 }), episode(5, [version("e5", { state: "away" })]), here(6), here(8)], "e8"), "Arada B4–5 var, şu an izlenemiyor.");
  assert.equal(view.standLine(page([season([seen(3), here(5)])], "e5"), en()), "E4 comes before it and cannot be watched now.");
});

test("the row of an episode opens what the page's button opens", () => {
  const begun = [version("a", { position: 60 }), version("b", { position: 900 }), version("c")];
  assert.equal(view.mainVersion(episode(1, begun), "b")?.fileId, "b");
  assert.equal(view.mainVersion(episode(1, begun))?.fileId, "a");
  assert.equal(view.mainVersion(episode(1, [version("ready"), version("coming", { state: "arriving", position: 60 })]))?.fileId, "coming", "also while it arrives");
  assert.equal(view.mainVersion(episode(1, [version("gone", { state: "gone" }), version("coming", { state: "arriving" })]))?.fileId, "coming");
  assert.equal(view.mainVersion(episode(1, [])), null);
  assert.equal(view.isWatched(episode(1, [version("a", { watched: true }), version("b", { position: 60 })])), false, "one of them goes on");
  assert.equal(view.isWatched(episode(1, [version("a", { watched: true }), version("b")])), true);
});

test("seen up to here: all seasons before it, without the specials", () => {
  const counted = season([here(28, { season: null, number: null, absolute: 28 }), here(29, { season: null })], null);
  const title = page([season([here(1), here(2)], 1), season([here(11), here(12), here(13)], 2), counted, season([here(99)], 0)], "e1");
  assert.deepEqual(view.filesUpTo(title, title.seasons[1], 1), ["e1", "e2", "e11", "e12"]);
  assert.deepEqual(view.filesUpTo(title, counted, 1), ["e28", "e29"]);
  assert.deepEqual(view.filesOf(title), ["e1", "e2", "e11", "e12", "e13", "e28", "e29"]);
  assert.deepEqual(view.filesOf(page([season([here(98), here(99)], 0)], "e98")), ["e98", "e99"], "there is nothing else");
  assert.equal(view.anySeen(page([season([here(1)]), season([seen(99)], 0)], "e1")), false, "what the menu takes back");
});

test("a long season folds what was seen and keeps the last one", () => {
  const long = (watched, all) => season(Array.from({ length: all }, (_, i) => (i < watched ? seen(i + 1) : here(i + 1))));
  assert.equal(view.foldedOf(long(5, 8), "e6"), 0);
  assert.equal(view.foldedOf(long(27, 60), "e28"), 26);
  assert.equal(view.foldedOf(long(27, 60), null), 0);
  const holes = long(27, 60);
  holes.episodes[3] = here(4);
  assert.equal(view.foldedOf(holes, "e28"), 0, "one of them was not seen");
  assert.deepEqual([view.stillFolded(long(27, 60), 26), view.stillFolded(holes, 26)], [26, 0]);
});

test("the stroke of a long season has as many gaps as it needs", () => {
  const strip = (watched, all) => view.joined(view.strip(season(Array.from({ length: all }, (_, i) => (i < watched ? seen(i + 1) : here(i + 1)))), 0));
  assert.deepEqual([strip(3, 8).stretches.length, strip(3, 8).many], [8, false]);
  for (const all of [60, 300]) {
    const { stretches, many } = strip(27, all);
    assert.deepEqual([many, stretches.map((s) => [s.ink, s.length])], [true, [["watched", 27 * 3000], ["here", (all - 27) * 3000]]]);
  }
  const begun = season(Array.from({ length: 40 }, (_, i) => (i === 9 ? episode(10, [version("e10", { position: 1500 })]) : here(i + 1))));
  assert.deepEqual(view.joined(view.strip(begun, 0)).stretches.map((s) => s.begun), [0, 0.5, 0]);
});
