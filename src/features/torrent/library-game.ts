/**
 * Which game of the library a download's folder holds. Only for what a page
 * shows: Rust looks again, at the folders as they really are, before it adds
 * or deletes anything. Pure: also run by `pnpm test`.
 * - `gameIn`: the game installed in a folder.
 * - `holdsLibraryGame`: whether any game lives there.
 * - `sharesFolder`: whether another download of the list has the same folder.
 * - `setupsOf`: the finished downloads whose files only a game's reinstall needs.
 * - `libraryLine`: what an install's result window says of the library.
 */
import { isDamaged } from "../../lib/install-progress.ts";
import type { CompletedDownload, InstallProgress } from "../../lib/tauri.ts";

type Place = { installDir: string; exePath: string };

const pathKey = (path: string) => `${path.replaceAll("/", "\\").replace(/\\+$/, "").toLowerCase()}\\`;

/** Whether a game of the library lives in `folder` (its own folder or its program). */
export function holdsLibraryGame(games: readonly Place[], folder: string): boolean {
  return games.some(within(folder));
}

/**
 * Whether two downloads of the list (`rows` run, `completed` are finished)
 * have their files in `folder`: an older version gave a folder out again after
 * it was deleted by hand. One whose files were deleted after its install has
 * none there any more.
 */
export function sharesFolder(folder: string, rows: readonly { folder: string }[], completed: readonly { folder: string; setupWiped: boolean }[]): boolean {
  const key = pathKey(folder);
  return [...rows, ...completed.filter((item) => !item.setupWiped)].filter((item) => pathKey(item.folder) === key).length > 1;
}

function within(folder: string): (game: Place) => boolean {
  const own = pathKey(folder);
  return (g) => pathKey(g.installDir).startsWith(own) || pathKey(g.exePath).startsWith(own);
}

/** Letters with no accent to take off, as Rust's `core::title` writes them. */
const PLAIN: Record<string, string> = { æ: "ae", ð: "d", ı: "i", ł: "l", ø: "o", œ: "oe", ß: "ss" };
const NUMERALS: Record<string, string> = { ii: "2", iii: "3", iv: "4", v: "5", vi: "6", vii: "7", viii: "8", ix: "9", x: "10" };

/** The words of a name between spaces: the same rule as `core::title::match_key`. */
function words(name: string): string {
  const plain = name
    .replace(/['’™®©]/g, "")
    .toLowerCase()
    .normalize("NFD")
    .replace(/\p{M}/gu, "")
    .replace(/[æðıłøœß]/g, (letter) => PLAIN[letter] ?? letter)
    .replaceAll("&", " and ");
  return ` ${plain.split(/[^\p{L}\p{N}]+/u).filter(Boolean).map((word) => NUMERALS[word] ?? word).join(" ")} `;
}

/** One name holds all the words of the other. */
function alike(a: string, b: string): boolean {
  const [x, y] = [words(a), words(b)];
  return x.trim() !== "" && y.trim() !== "" && (x.includes(y) || y.includes(x));
}

/**
 * The game installed in `folder` from a download called `name`: the one whose
 * folder it is, else one further down. That one counts only when a name says
 * so: the folder may be one that other games live in.
 */
export function gameIn<T extends Place & { title: string }>(games: readonly T[], folder: string, name: string): T | null {
  const own = pathKey(folder);
  const here = games.find((g) => pathKey(g.installDir) === own);
  if (here) return here;
  const last = folder.replace(/[\\/]+$/, "").split(/[\\/]/).pop() ?? "";
  const ownFolder = alike(last, name);
  return games.filter(within(folder)).find((g) => ownFolder || alike(g.title, name)) ?? null;
}

/**
 * Whether a download called `name`, installed into `folder`, is surely this
 * game's: its files may be deleted for it. `gameIn` only says what a page
 * shows: in a folder other games live in too it may answer with a sequel.
 */
function surelyIts(game: Place & { title: string }, folder: string, name: string): boolean {
  const last = folder.replace(/[\\/]+$/, "").split(/[\\/]/).pop() ?? "";
  return pathKey(game.installDir) === pathKey(folder) || words(game.title) === words(name) || words(last) === words(name) || words(last) === words(game.title);
}

/**
 * The finished downloads `game` was installed from, while their files are
 * there and are nobody else's: not the game itself, not another game's, not
 * another download's.
 */
export function setupsOf<C extends Pick<CompletedDownload, "folder" | "present" | "inPlace" | "setupWiped" | "holdsGame" | "installed" | "suggestedName">>(
  game: { id: string },
  completed: readonly C[],
  rows: readonly { folder: string }[],
  games: readonly (Place & { id: string; title: string })[],
): C[] {
  const own = games.find((g) => g.id === game.id);
  if (own === undefined) return [];
  return completed.filter(
    (item) =>
      item.present &&
      !item.inPlace &&
      !item.setupWiped &&
      !item.holdsGame &&
      item.installed !== null &&
      !holdsLibraryGame(games, item.folder) &&
      !sharesFolder(item.folder, rows, completed) &&
      gameIn(games, item.installed.folder, item.suggestedName)?.id === game.id &&
      surelyIts(own, item.installed.folder, item.suggestedName),
  );
}

export type LibraryLine = "asking" | "added" | "already" | "pick" | "damaged";

/**
 * What the result window of a completed install says of the library. `game` =
 * the library's game there (`undefined` = not read yet), `asking` = its answer
 * is still to come, `checkFailed` = the check after the install found problems.
 */
export function libraryLine(
  install: Pick<InstallProgress, "phase" | "library" | "report">,
  game: string | null | undefined,
  asking: boolean,
  checkFailed = false,
): LibraryLine | null {
  if (install.phase !== "completed" || game === undefined) return null;
  if (game !== null) return install.library === "already" ? "already" : "added";
  if (asking) return "asking";
  // It was in the library, and was taken out since.
  if (install.library === "added" || install.library === "already") return null;
  return checkFailed || isDamaged(install.report) ? "damaged" : "pick";
}
