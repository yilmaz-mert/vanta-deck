/**
 * The thinking behind the SteamGridDB suggestion and its window. Pure: the window
 * words it, `app/cover-key.ts` keeps its state (`scripts/cover-key.test.mjs`).
 */
import type { ArtworkBatchReport, Game } from "./tauri.ts";

export const KEY_LENGTH = 32;

/** What the user pasted where a key belongs. */
export type Paste =
  | { is: "key"; key: string }
  | { is: "link" }
  /** Steam Guard (five letters and digits) or a product key in groups of five. */
  | { is: "steamCode" }
  /** A key cut short, or two keys run together. */
  | { is: "length"; length: number }
  | { is: "other" }
  | { is: "empty" };

/**
 * The key is taken out of what comes along with it (spaces, a line break, a label,
 * quotes), so only a paste without a key has to be explained.
 */
export function readPaste(text: string): Paste {
  const said = text.trim();
  if (said === "") return { is: "empty" };
  if (/^(https?:\/\/|www\.)/i.test(said) || /steamgriddb\.com/i.test(said)) return { is: "link" };
  // Any 32 letters and digits: whether it is a key is for SteamGridDB to say.
  const keys = new Set(said.match(/(?<![0-9a-z])[0-9a-z]{32}(?![0-9a-z])/gi) ?? []);
  const [key] = keys;
  if (keys.size === 1 && key !== undefined) return { is: "key", key };
  if (/^[0-9A-Z]{5}$/.test(said) || /^[0-9A-Z]{5}(-[0-9A-Z]{5}){2,4}$/i.test(said)) return { is: "steamCode" };
  return /^[0-9a-z]*[0-9][0-9a-z]*$/i.test(said) && said.length >= 6 ? { is: "length", length: said.length } : { is: "other" };
}

/** Why a key was not taken. Only `refused` says something about the key; with the others it is kept and asked again. */
export type NotTaken = "refused" | "offline" | "busy" | "notStored";

/** From the error's code (`library::artwork`). An unknown failure never blames the key. */
export function notTaken(code: string | null): NotTaken {
  switch (code) {
    case "sgdb.keyRefused":
      return "refused";
    case "sgdb.unreachable":
      return "offline";
    case "sgdb.keyNotStored":
      return "notStored";
    default:
      return "busy";
  }
}

/** So few that opening the game and choosing a picture is quicker than getting a key. */
const WORTH_ASKING = 2;

/**
 * How many games the library's suggestion is about; 0 = it is not made. Only games that were
 * looked for already: right after an import the covers are still on their way.
 */
export function suggestedCovers(
  games: readonly Pick<Game, "coverPath" | "artLooked">[],
  { keyStored, looking, closed }: { keyStored: boolean | null; looking: boolean; closed: boolean },
): number {
  if (closed || keyStored !== false || looking) return 0;
  const missing = games.filter((g) => g.coverPath === null && g.artLooked).length;
  return missing >= WORTH_ASKING ? missing : 0;
}

/** How many of the `missing` covers were not looked for to the end; `report` null: the run broke off. */
export function notLookedFor(report: Pick<ArtworkBatchReport, "failed"> | null, missing: number): number {
  return report ? Math.min(report.failed, missing) : missing;
}

/**
 * Which games stand in the window when there are more than `places`. `picking`: the user may
 * choose the missing covers, so a game without one among the rest takes the place of one that got it.
 */
export function inPlaces<G extends Pick<Game, "coverPath">>(games: readonly G[], places: number, picking: boolean): G[] {
  const shown = games.slice(0, places);
  if (!picking) return shown;
  const missing = games.slice(places).filter((g) => g.coverPath === null);
  return shown.map((g) => (g.coverPath === null ? g : (missing.shift() ?? g)));
}
