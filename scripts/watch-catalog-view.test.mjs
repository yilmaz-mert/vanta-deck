/** What the watch catalog shows, in which order, and what can be chosen. Run: `pnpm test`. */
import assert from "node:assert/strict";
import { test } from "node:test";
import * as view from "../src/features/watch-catalog/watch-catalog-view.ts";
import { getT, setLocale } from "../src/i18n/index.ts";
import { ofTab } from "../src/lib/media-tabs.ts";

const entry = (name, o = {}) => ({ id: name, kind: "film", anime: false, name, originalName: null, year: null, genres: [], seconds: null, coverPath: null, coverWaits: false, addedAt: 0, offer: "none", ...o });
const season = (number, episodes) => ({ number, episodes: Array.from({ length: episodes }, (_, i) => ({ number: i + 1, name: null, seconds: null, hasDownload: false })), hasDownload: false });
const names = (entries) => entries.map((e) => e.name);
const tr = () => (setLocale("tr"), getT());
const en = () => (setLocale("en"), getT());

test("an anime film is on the Anime tab and on Hepsi, not among the films", () => {
  const entries = [entry("Film"), entry("Dizi", { kind: "series" }), entry("Anime filmi", { anime: true }), entry("Anime", { kind: "series", anime: true })];
  assert.deepEqual(names(ofTab(entries, "film")), ["Film"]);
  assert.deepEqual(names(ofTab(entries, "series")), ["Dizi"]);
  assert.deepEqual(names(ofTab(entries, "anime")), ["Anime filmi", "Anime"]);
  assert.equal(ofTab(entries, "all").length, 4);
});

test("a kind without anything gets no shelf, the others are in the chosen order", () => {
  tr();
  const entries = [entry("B", { addedAt: 1 }), entry("A", { addedAt: 2 }), entry("N", { kind: "series", anime: true })];
  assert.deepEqual(view.shelvesOf(entries, "added").map((s) => [s.tab, names(s.entries)]), [["film", ["A", "B"]], ["anime", ["N"]]]);
  assert.deepEqual(names(view.shelvesOf([...entries, entry("C", { addedAt: 9 })], "name")[0].entries), ["A", "B", "C"]);
  assert.deepEqual(view.shelvesOf([], "added"), []);
});

test("what has no year or genre is only missing where one was chosen, and comes last by year", () => {
  tr();
  const entries = [entry("Yılsız"), entry("Eski", { year: 1999, genres: ["Dram"] }), entry("Yeni", { year: 2024, genres: ["Dram", "Gerilim"] })];
  assert.deepEqual(names(view.pick(entries, "", view.ANY, "year")), ["Yeni", "Eski", "Yılsız"]);
  assert.deepEqual(names(view.pick(entries, "", { genre: "Gerilim", decade: null }, "name")), ["Yeni"]);
  assert.deepEqual(names(view.pick(entries, "", { genre: "Dram", decade: 1990 }, "name")), ["Eski"]);
});

test("the search finds the original name too, however it is typed", () => {
  const entries = [entry("Rüzgâr Okulu", { originalName: "Kaze no Gakkō" }), entry("Kıyı Feneri")];
  for (const language of ["tr", "en"]) {
    setLocale(language);
    for (const [query, name] of [["ruzgar", "Rüzgâr Okulu"], [" GAKKO ", "Rüzgâr Okulu"], ["KIYI", "Kıyı Feneri"]]) assert.deepEqual(names(view.pick(entries, query, view.ANY, "name")), [name], `${language} ${query}`);
  }
});

test("genres and decades are read from what is listed; a choice nothing answers is none", () => {
  tr();
  const entries = [entry("A", { year: 2024, genres: ["Şiir", "Dram"] }), entry("B", { year: 2020, genres: ["Çizgi", "Dram"] }), entry("C", { year: 1987 }), entry("D")];
  const [genres, decades] = [view.genresOf(entries), view.decadesOf(entries)];
  assert.deepEqual(genres, ["Çizgi", "Dram", "Şiir"]);
  assert.deepEqual(decades, [2020, 1980]);
  assert.deepEqual(view.stillThere({ genre: "Dram", decade: 1990 }, genres, decades), { genre: "Dram", decade: null });
  assert.equal(view.narrowed("  ", view.ANY), false);
  assert.equal(view.narrowed("", { genre: null, decade: 2020 }), true);
});

test("the lines on a card and on a page, in both languages", () => {
  const film = entry("F", { year: 2026, genres: ["Dram", "Gerilim"], seconds: 6720 });
  const series = entry("S", { kind: "series", year: 2024 });
  const seasons = [season(0, 2), season(1, 8), season(2, 6)];
  const anime = entry("N", { kind: "series", anime: true });
  const t = tr();
  assert.equal(view.cardLine(film, t), "2026 · Dram");
  assert.equal(view.cardLine(anime, t), "Anime");
  assert.match(view.aboutLine(film, [], t), /^2026 · Film · 1 sa 52 dk$/);
  assert.equal(view.aboutLine(series, seasons, t), "2024 · Dizi · 2 sezon");
  assert.equal(view.aboutLine(anime, [season(1, 12)], t), "Anime · 12 bölüm");
  assert.equal(view.firstSeason(seasons), 1);
  assert.equal(view.firstSeason([season(0, 1)]), 0);
  assert.deepEqual([2020, 2010, 2000, 1990, 1980, 1970, 1960, 1950, 1940, 1930].map(t.watchCatalog.decade), ["2020'ler", "2010'lar", "2000'ler", "1990'lar", "1980'ler", "1970'ler", "1960'lar", "1950'ler", "1940'lar", "1930'lar"]);
  assert.equal(view.aboutLine(series, seasons, en()), "2024 · Series · 2 seasons");
});

test("how far a reading is, when somebody knows", () => {
  const at = (phase, read, total) => view.readShare({ phase, read, total });
  assert.deepEqual([view.readShare(null), at("downloading", 0, null), at("reading", 5, null), at("reading", 5, 0)], [null, null, null, null]);
  assert.deepEqual([at("reading", 5, 20), at("reading", 30, 20), at("storing", 0, null)], [0.25, 1, 1]);
});
