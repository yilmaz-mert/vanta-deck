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
