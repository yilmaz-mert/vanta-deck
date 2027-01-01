/**
 * What a torrent's files are, told from their names alone, before anything is
 * downloaded. Pure: also run by `pnpm test`.
 * - `fileRole`: repackers name what may be left out (`fg-optional-…`,
 *   `fg-selective-…`). Anything else that is no note or check list counts as
 *   the game's own.
 * - `languageOf`: the language a selective file is for.
 * - `installerOf`: what an install would start with. Rust looks at the files
 *   themselves once they are here (`payload::detect`).
 * - `leftOut`: what the game would miss.
 * - `mediaGroups`: the files of a film or series as the question lists them.
 *   Whether a torrent is one is Rust's to say (`payload::content_of`).
 * - `videosAre`: what its videos are called together.
 * - `discUnits`: what of a copied disc set can be left out.
 * - `subtitleLanguage`: the language of a subtitle file.
 */
export type FileRole = "optional" | "selective" | "game" | "note";

type Named = { path: string };

const nameOf = (path: string) => path.slice(path.lastIndexOf("/") + 1);

export function fileRole(path: string): FileRole {
  if (/(^|[-_. /])optional[-_. /]/i.test(path)) return "optional";
  if (/(^|[-_. /])selective[-_. /]/i.test(path)) return "selective";
  return /(^|\/)md5\//i.test(path) || /\.(txt|nfo|url|md5|sfv|html?|jpe?g|png)$/i.test(path) ? "note" : "game";
}

const LANGUAGES: Record<string, string> = {
  english: "en",
  turkish: "tr",
  russian: "ru",
  german: "de",
  french: "fr",
  italian: "it",
  brazilian: "pt-BR",
  portuguese: "pt",
  spanish: "es",
  polish: "pl",
  japanese: "ja",
  korean: "ko",
  chinese: "zh",
  czech: "cs",
  ukrainian: "uk",
  hungarian: "hu",
  arabic: "ar",
  thai: "th",
};

/** `fg-selective-turkish.bin` is `tr`; `null` when the name says none. */
export function languageOf(path: string): string | null {
  if (fileRole(path) !== "selective") return null;
  const words = nameOf(path).toLowerCase().split(/[-_. ]+/);
  return LANGUAGES[words.find((word) => word in LANGUAGES) ?? ""] ?? null;
}

/** `setup_hades_1.38.exe`, `hades-setup.exe`: `installer::is_installer_name` in Rust. */
const INSTALLER = /^(?!.*redist)(setup|install|(setup|install)[-_].*|setup .*|.*[-_ ]setup|.*installer)\.exe$/i;
const SUPPORT = /redist|^(__installer|directx|dotnet|dotnetfx)$/i;

/**
 * `repack`: a plain `setup.exe`, which Vanta may install by itself. `own`:
 * installers named after the game (GOG), which only their own window installs.
 * Looked for where Rust looks: in the download's folder and one below it.
 */
export function installerOf(files: readonly Named[]): "repack" | "own" | null {
  const names = files.flatMap(({ path }) => {
    const dirs = path.split("/").slice(0, -1);
    return dirs.length <= 1 && !dirs.some((dir) => SUPPORT.test(dir)) ? [nameOf(path)] : [];
  });
  if (names.some((name) => name.toLowerCase() === "setup.exe")) return "repack";
  return names.some((name) => INSTALLER.test(name)) ? "own" : null;
}

export type LeftOut = { kind: "everything" } | { kind: "game"; paths: string[] } | { kind: "languages" };

/** What the game would miss with the files at `left` not downloaded; `null` = nothing it needs. */
export function leftOut(files: readonly Named[], left: ReadonlySet<number>): LeftOut | null {
  if (left.size === 0) return null;
  if (left.size >= files.length) return { kind: "everything" };
  const paths = files.flatMap((file, i) => (left.has(i) && fileRole(file.path) === "game" ? [file.path] : []));
  if (paths.length > 0) return { kind: "game", paths };
  // A repack needs one of its languages, and does not say which.
  const languages = files.flatMap((file, i) => (languageOf(file.path) !== null ? [left.has(i)] : []));
  return languages.length > 0 && languages.every(Boolean) ? { kind: "languages" } : null;
}

export type MediaRole = "episode" | "subtitle" | "other";

/** The list of `core/film_files.rs` (`VIDEO`, `TS_MIN`). */
const VIDEO = /\.(mkv|mp4|m4v|avi|mov|wmv|webm|mpg|mpeg|m2ts|mts|ts|vob|evo|ogm|ogv|flv|divx|rmvb|3gp)$/i;
const TS_MIN = 10 * 1024 * 1024;
const SUBTITLE = /\.(srt|ass|ssa|sub|idx|sup|vtt|smi)$/i;
/** A taste of the film, or what was made about it: no episode. */
const ASIDE = /^(samples?|extras?|featurettes?|bonus|trailers?|behind the scenes)$/i;

/** Only the last part of a path is the file: many a folder is called `….mkv`. */
export function mediaRole(path: string, bytes: number): MediaRole {
  const name = nameOf(path);
  if (SUBTITLE.test(name)) return "subtitle";
  if (!VIDEO.test(name) || (/\.ts$/i.test(name) && bytes < TS_MIN)) return "other";
  const aside = path.split("/").slice(0, -1).some((dir) => ASIDE.test(dir)) || /(^|[^a-z0-9])sample([^a-z0-9]|$)/i.test(name);
  return aside ? "other" : "episode";
}

/** The groups that have files, each in reading order (`E2` before `E10`); `index` is the file's place in the torrent. */
export function mediaGroups<T extends Named & { bytes: number }>(files: readonly T[]): { role: MediaRole; rows: { file: T; index: number }[] }[] {
  const rows = files.map((file, index) => ({ file, index, role: mediaRole(file.path, file.bytes) }));
  // A small clip called "sample" is one only beside the film itself.
  if (!rows.some((row) => row.role === "episode")) for (const row of rows) if (VIDEO.test(nameOf(row.file.path))) row.role = "episode";
  const order = new Intl.Collator(undefined, { numeric: true, sensitivity: "base" });
  return (["episode", "subtitle", "other"] as const).flatMap((role) => {
    const own = rows.filter((row) => row.role === role).map(({ file, index }) => ({ file, index }));
    return own.length > 0 ? [{ role, rows: own.sort((a, b) => order.compare(a.file.path, b.file.path)) }] : [];
  });
}

/** `S01E02`, `1x02`, `E02`, `E02v2`, `Show - 02 [1080p]`, `Episode 2`, `Bölüm 2`, `2. Bölüm`. */
const EPISODE = /(^|[^\p{L}\p{N}])(s\d{1,2}[ ._-]?e\d{1,3}|\d{1,2}x\d{2,3}|(e|ep|episode|b[öo]l[üu]m)[ ._-]?\d{1,3}(v\d)?(?![\p{L}\p{N}])|- \d{2,3}(v\d)?(?= *([[(.]|$))|\d{1,3}[ ._-]{1,2}b[öo]l[üu]m)/iu;

/** Whether the names say these are episodes; one without a number is a film, several may be anything. */
export function videosAre(paths: readonly string[]): "episode" | "film" | "videos" {
  if (paths.every((path) => EPISODE.test(nameOf(path)))) return "episode";
  return paths.length === 1 ? "film" : "videos";
}

/** The list of `core/film_files.rs` (`DISC_FOLDERS`). */
const DISC = /^(bdmv|video_ts|hvdvd_ts)$/i;

export interface Unit {
  name: string;
  bytes: number;
  /** The places of its files in the torrent. */
  indices: number[];
}

/**
 * A disc plays only whole: every disc of a set is one unit, named after the
 * folder it is in, and so is each file outside them.
 */
export function discUnits(files: readonly (Named & { bytes: number })[]): Unit[] {
  const discOf = (path: string) => {
    const dirs = path.split("/").slice(0, -1);
    const at = dirs.findIndex((dir) => DISC.test(dir));
    return at < 0 ? null : dirs.slice(0, at).join("/");
  };
  // The deepest folder first: a disc inside another one's folder is its own.
  const discs = [...new Set(files.flatMap(({ path }) => discOf(path) ?? []))].sort((a, b) => b.length - a.length);
  // What lies at the top belongs to the disc there, whatever comes first in the list.
  const top = files.map(({ path }) => path.split("/")[0] ?? "").find((dir) => DISC.test(dir));
  const units = new Map<string, Unit>();
  files.forEach(({ path, bytes }, index) => {
    const disc = discs.find((root) => root === "" || path.startsWith(`${root}/`));
    const key = disc === undefined ? `file:${path}` : `disc:${disc}`;
    const unit = units.get(key) ?? { name: disc === undefined ? path : disc || (top ?? path), bytes: 0, indices: [] };
    unit.bytes += bytes;
    unit.indices.push(index);
    units.set(key, unit);
  });
  const order = new Intl.Collator(undefined, { numeric: true, sensitivity: "base" });
  return [...units.values()].sort((a, b) => order.compare(a.name, b.name));
}

/** ISO 639 codes subtitles are marked with, beside the names in `LANGUAGES`. */
const CODES: Record<string, string> = {
  en: "en", eng: "en", tr: "tr", tur: "tr", ru: "ru", rus: "ru", de: "de", ger: "de", deu: "de", fr: "fr", fre: "fr", fra: "fr", it: "it", ita: "it",
  br: "pt-BR", pt: "pt", por: "pt", es: "es", spa: "es", pl: "pl", pol: "pl", ja: "ja", jpn: "ja", ko: "ko", kor: "ko", zh: "zh", chi: "zh", zho: "zh",
  cs: "cs", cze: "cs", ces: "cs", uk: "uk", ukr: "uk", hu: "hu", hun: "hu", ar: "ar", ara: "ar", th: "th", tha: "th",
};
/** What may stand after the language. */
const MARKS = /^(forced|sdh|cc|hi|full|default|\d{1,3})$/;

/** The words of a file's name, without its extension. */
const wordsOf = (path: string) => nameOf(path).toLowerCase().split(/[^\p{L}\p{N}]+/u).filter(Boolean).slice(0, -1);

/**
 * `Film.tr.srt`, `2_Turkish.srt`, `Film.eng.forced.srt`: the language stands
 * last. `null` when the name says none. What the name shares with one of the
 * `videos` is the title: `It.srt` beside `It.mkv` is no Italian.
 */
export function subtitleLanguage(path: string, videos: readonly string[] = []): string | null {
  const all = wordsOf(path);
  const shared = Math.max(0, ...videos.map((video) => {
    const title = wordsOf(video);
    const end = all.findIndex((word, i) => word !== title[i]);
    return end < 0 ? all.length : end;
  }));
  const words = all.slice(shared);
  while (words.length > 1 && MARKS.test(words.at(-1) ?? "")) words.pop();
  const last = words.at(-1) ?? "";
  const known = (list: Record<string, string>) => (Object.hasOwn(list, last) ? (list[last] ?? null) : null);
  return known(LANGUAGES) ?? known(CODES);
}
