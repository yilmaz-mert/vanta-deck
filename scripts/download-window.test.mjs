// Run with `pnpm test`: what the question before a download tells from the file list and the drives,
// and how a finished download's card stands.
import assert from "node:assert/strict";
import { readFile } from "node:fs/promises";
import { test } from "node:test";
import { asksFirst, cardState, leadCard, setupNote } from "../src/features/torrent/completed-card.ts";
import { discUnits, fileRole, installerOf, languageOf, leftOut, mediaGroups, mediaRole, subtitleLanguage, videosAre } from "../src/features/torrent/file-roles.ts";
import { driveOf, mayNotInstall } from "../src/features/torrent/space-check.ts";

const GB = 1e9;
const files = (...paths) => paths.map((path) => ({ path }));

const REPACK = files("setup.exe", "fg-01.bin", "fg-02.bin", "fg-optional-bonus-ost.bin", "fg-selective-english.bin", "fg-selective-turkish.bin", "MD5/fitgirl-bins.md5", "readme.txt");

test("a file's name says whether the game needs it", () => {
  assert.deepEqual(REPACK.map((f) => fileRole(f.path)), ["game", "game", "game", "optional", "selective", "selective", "note", "note"]);
  assert.equal(fileRole("data/selectivebreeding.pak"), "game", "a word that only begins like it");
});

test("the language of a selective file", () => {
  assert.equal(languageOf("fg-selective-turkish.bin"), "tr");
  assert.equal(languageOf("Game/fg-selective-brazilian-portuguese.bin"), "pt-BR");
  assert.equal(languageOf("fg-selective-hd-textures.bin"), null);
  assert.equal(languageOf("english.bin"), null, "not one that may be left out");
});

test("who installs it: Vanta a plain setup.exe, the game's own window anything named after it", () => {
  assert.equal(installerOf(REPACK), "repack");
  assert.equal(installerOf(files("Game/Setup.exe", "Game/data.bin")), "repack");
  assert.equal(installerOf(files("setup_hades_1.38.exe", "setup_hades_1.38-1.bin")), "own");
  assert.equal(installerOf(files("Hades.exe", "data/content.pak")), null);
  assert.equal(installerOf(files("Hades.exe", "_Redist/setup.exe")), null, "helpers that come with a game");
  assert.equal(installerOf(files("Hades.exe", "a/b/setup.exe")), null, "deeper than Rust looks");
});

test("leaving out what the game needs is said, leaving out extras is not", () => {
  const without = (...names) => leftOut(REPACK, new Set(names.map((name) => REPACK.findIndex((f) => f.path === name))));
  assert.equal(without(), null);
  assert.equal(without("fg-optional-bonus-ost.bin", "fg-selective-english.bin", "readme.txt"), null);
  assert.deepEqual(without("fg-01.bin", "fg-optional-bonus-ost.bin"), { kind: "game", paths: ["fg-01.bin"] });
  assert.deepEqual(without("fg-selective-english.bin", "fg-selective-turkish.bin"), { kind: "languages" }, "one has to stay");
  assert.deepEqual(leftOut(REPACK, new Set(REPACK.keys())), { kind: "everything" });
});

const MB = 1024 * 1024;

test("a film's files by what they are: the last part of the path decides", () => {
  assert.equal(mediaRole("Show.S01E02.1080p.mkv/Show.S01E02.1080p.mkv", 900 * MB), "episode");
  assert.equal(mediaRole("Show.S01E02.1080p.mkv/read.nfo", 1), "other", "a folder called like a film");
  assert.equal(mediaRole("Subs/2_Turkish.srt", 1), "subtitle");
  assert.equal(mediaRole("Film/Sample/film-sample.mkv", 30 * MB), "other");
  assert.equal(mediaRole("Film/film.sample.mkv", 30 * MB), "other");
  assert.equal(mediaRole("Extras/Making of.mkv", 300 * MB), "other");
  assert.equal(mediaRole("Samplers.S01E01.mkv", 300 * MB), "episode", "a word that only begins like it");
  assert.equal(mediaRole("src/index.ts", 2048), "other", "a script's source");
  assert.equal(mediaRole("record.ts", 900 * MB), "episode");
});

test("the groups keep each file's place in the torrent, in reading order", () => {
  const list = files("Show/E10.mkv", "Show/setup.exe", "Show/E2.mkv", "Show/E2.tr.srt").map((f) => ({ ...f, bytes: 500 * MB }));
  const places = mediaGroups(list).map(({ role, rows }) => [role, rows.map((row) => row.index)]);
  assert.deepEqual(places, [["episode", [2, 0]], ["subtitle", [3]], ["other", [1]]]);
  assert.deepEqual(mediaGroups([{ path: "Sample.mkv", bytes: 9 }]).map((g) => g.role), ["episode"], "nothing else to be a sample of");
});

test("a subtitle's language stands last in its name", () => {
  const of = { "Film.2017.tr.srt": "tr", "Subs/2_Turkish.srt": "tr", "Film.eng.forced.srt": "en", "Film.en.sdh.ass": "en", "Film.pt-BR.srt": "pt-BR", "Subs/tr.srt": "tr" };
  for (const [path, language] of Object.entries(of)) assert.equal(subtitleLanguage(path), language, path);
  for (const path of ["The.English.Patient.srt", "Film.srt", "Film.2160p.srt", "It.2017.srt", "constructor.srt"]) assert.equal(subtitleLanguage(path), null, path);
});

test("the title in a subtitle's name is no language", () => {
  assert.equal(subtitleLanguage("It.srt", ["It.2017.mkv"]), null);
  assert.equal(subtitleLanguage("Just.Go.With.It.srt", ["Just.Go.With.It.2011.1080p.mkv"]), null);
  assert.equal(subtitleLanguage("Subs/It.it.srt", ["It.mkv"]), "it");
  assert.equal(subtitleLanguage("Subs/2_Turkish.srt", ["It.mkv"]), "tr");
});

test("videos are episodes only when every name has a number", () => {
  for (const name of ["Show.S01E02.1080p.mkv", "Show 1x02.avi", "Show - Ep 02.mkv", "a/E2.mkv", "Dizi 3. Bölüm.mp4", "Dizi Bölüm 12.mp4", "[Grup] Dizi - 05 (1080p) [AB12].mkv", "Dizi - 05v2.mkv", "Dizi.E05v2.mkv"]) assert.equal(videosAre([name]), "episode", name);
  for (const name of ["Film.2024.1920x1080.x264.mkv", "S01E01/Film.mkv", "WALL-E.2008.mkv", "WALL-E 4K.mkv", "Film - 1080p.mkv", "Film - 2049 (2017).mkv", "Film - 2 (2000).mkv"]) assert.equal(videosAre([name]), "film", name);
  assert.equal(videosAre(["Show.S01E01.mkv", "Making of.mkv"]), "videos");
});

test("a set of discs is picked from disc by disc", () => {
  const list = files("Set/Disc 10/VIDEO_TS/a.vob", "Set/Disc 2/BDMV/STREAM/1.m2ts", "Set/Disc 2/CERTIFICATE/id.bdmv", "Set/cover.jpg", "Set/Disc 2/BDMV/index.bdmv").map((f) => ({ ...f, bytes: 5 }));
  assert.deepEqual(discUnits(list), [
    { name: "Set/cover.jpg", bytes: 5, indices: [3] },
    { name: "Set/Disc 2", bytes: 15, indices: [1, 2, 4] },
    { name: "Set/Disc 10", bytes: 5, indices: [0] },
  ]);
  assert.equal(discUnits(list.filter((f) => f.path.includes("Disc 2"))).length, 1, "one disc: nothing to leave out");
  assert.equal(discUnits([{ path: "BDMV/index.bdmv", bytes: 1 }, { path: "read.txt", bytes: 1 }]).length, 1, "the disc is the whole folder");
  const top = files("cover.jpg", "VIDEO_TS/v.vob", "Bonus/VIDEO_TS/b.vob").map((f) => ({ ...f, bytes: 5 }));
  assert.deepEqual(discUnits(top).map((unit) => unit.name), ["Bonus", "VIDEO_TS"], "never named after a picture in it");
});

test("the window sorts files with the list Rust tells a film by", async () => {
  const rust = await readFile(new URL("../src-tauri/src/modules/torrent/payload.rs", import.meta.url), "utf8");
  const list = /const VIDEO: &\[&str\] = &\[([^\]]+)\]/.exec(rust)?.[1] ?? "";
  const extensions = [...list.matchAll(/"([^"]+)"/g)].map((m) => m[1]);
  assert.ok(extensions.length > 10);
  for (const ext of extensions) assert.equal(mediaRole(`a.${ext}`, 900 * MB), "episode", ext);
  const discs = /const DISC_FOLDERS: &\[&str\] = &\[([^\]]+)\]/.exec(rust)?.[1] ?? "";
  for (const [, folder] of discs.matchAll(/"([^"]+)"/g)) assert.equal(discUnits([{ path: `A/${folder}/1`, bytes: 1 }, { path: "A/2", bytes: 1 }]).length, 1, folder);
  for (const ext of ["bik", "bk2", "usm", "iso", "exe"]) assert.equal(mediaRole(`a.${ext}`, 900 * MB), "other", ext);
});

test("a drive is known by its letter", () => {
  assert.equal(driveOf("d:\\İndirilenler"), "D:");
  assert.equal(driveOf("\\\\nas\\games"), null);
});

test("an install that may not fit is told early: two times the download, and the download beside it", () => {
  assert.equal(mayNotInstall(25 * GB, 10 * GB, null), false);
  assert.equal(mayNotInstall(19 * GB, 10 * GB, null), true);
  const beside = { freeBytes: 25 * GB, pendingBytes: 0 };
  assert.equal(mayNotInstall(25 * GB, 10 * GB, beside), true, "the same drive holds the download too");
  assert.equal(mayNotInstall(35 * GB, 10 * GB, beside), false);
  assert.equal(mayNotInstall(35 * GB, 10 * GB, { ...beside, pendingBytes: 6 * GB }), true, "other downloads still write there");
  assert.equal(mayNotInstall(null, 10 * GB, null), false, "nobody knows how much is free");
  assert.equal(mayNotInstall(0, 0, null), false, "nothing is selected yet");
});

const item = (patch) => ({ present: true, kind: "repack", setups: [{}], installed: null, inPlace: false, holdsGame: false, autoInstall: null, ...patch });
const run = (patch) => ({ phase: "completed", interrupted: false, setupFate: null, library: "added", report: null, ...patch });
const chain = (patch) => ({ stage: "queued", stop: null, library: null, wipeSetup: true, wiped: false, unchecked: false, ...patch });
const INSTALLED = { at: 1, folder: "D:\\Oyunlar\\Balatro" };

test("a card at rest: what is on the disk and what is installed", () => {
  const states = [
    [item(), "install"],
    [item({ kind: "ready", setups: [] }), "place"],
    [item({ kind: "archive", setups: [] }), "archive"],
    [item({ kind: "unknown", setups: [] }), "unknown"],
    [item({ installed: INSTALLED }), "installed"],
    [item({ installed: INSTALLED, present: false }), "cleaned"],
    [item({ present: false }), "gone"],
    [item({ inPlace: true, kind: "ready", setups: [] }), "inPlace"],
    [item({ holdsGame: true }), "inPlace"],
    [item({ kind: "video" }), "video"],
    [item({ kind: "disc", setups: [] }), "disc"],
    [item({ kind: "video", present: false }), "gone"],
    [item({ kind: "video", holdsGame: true }), "inPlace"],
  ];
  for (const [row, state] of states) assert.equal(cardState(row, null, false, false), state);
  assert.equal(cardState(item({ kind: "ready", setups: [] }), null, false, true), "inPlace", "the library plays it from there");
  assert.equal(cardState(item(), null, true, false), "moving");
});

test("an install under way or just ended speaks first", () => {
  assert.equal(cardState(item(), run({ phase: "running" }), false, false), "running");
  assert.equal(cardState(item(), run({ phase: "failed" }), false, false), "ended");
  assert.equal(cardState(item({ installed: INSTALLED }), run({ phase: "cancelled" }), false, false), "installed", "the game that was there stays");
  assert.equal(cardState(item({ installed: INSTALLED }), run({ setupFate: "checking" }), false, false), "settling");
  assert.equal(cardState(item({ installed: INSTALLED }), run({ setupFate: "damaged" }), false, false), "damaged");
  assert.equal(cardState(item({ installed: INSTALLED }), run(), false, false), "installed");
});

test("a chain keeps the card until it is through, then the game has it", () => {
  assert.equal(cardState(item({ autoInstall: chain() }), run({ phase: "running" }), false, false), "chain");
  assert.equal(cardState(item({ autoInstall: chain({ stage: "done" }), installed: INSTALLED }), null, false, false), "installed");
});

test("a card waits for the user when nothing goes on without them", () => {
  const asks = (row) => asksFirst(row, cardState(row, null, false, false));
  assert.equal(asks(item()), true);
  assert.equal(asks(item({ installed: INSTALLED })), false);
  assert.equal(asks(item({ kind: "video" })), false, "an installer beside a film is not offered");
  assert.equal(asks(item({ autoInstall: chain({ stage: "installing" }) })), false, "it goes on by itself");
  assert.equal(asks(item({ autoInstall: chain({ stage: "stopped", stop: "permissionDenied" }) })), true);
  assert.equal(asks(item({ autoInstall: chain({ stage: "stopped", stop: "noSpace" }), present: false })), false, "its files are gone");
});

test("only a card that waits alone gets the filled button", () => {
  const lead = (...rows) => leadCard(rows, (row) => cardState(row, null, false, false));
  const waits = item();
  const stopped = item({ autoInstall: chain({ stage: "stopped", stop: "permissionDenied" }) });
  const installed = item({ installed: INSTALLED });
  assert.equal(lead(), null);
  assert.equal(lead(installed), null);
  assert.equal(lead(installed, waits), waits, "wherever it stands in the list");
  assert.equal(lead(waits, installed, item()), null, "equal cards look alike");
  assert.equal(lead(waits, stopped), null);
});

test("an installed card says what is still open", () => {
  assert.equal(setupNote(chain({ library: "pick" }), null, null), "pick");
  assert.equal(setupNote(chain({ library: "pick", wiped: true }), null, "g1"), null, "the user has added it since");
  assert.equal(setupNote(chain({ unchecked: true }), null, "g1"), "unchecked");
  assert.equal(setupNote(chain(), null, "g1"), "left");
  assert.equal(setupNote(chain({ wipeSetup: false }), null, "g1"), null, "they were to stay");
  assert.equal(setupNote(null, run({ setupFate: "failed" }), "g1"), "left");
  assert.equal(setupNote(null, null, null), null);
});
