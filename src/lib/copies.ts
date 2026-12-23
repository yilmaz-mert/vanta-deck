/**
 * One game in several copies: what the UI works out from `Game.copies`. Rust
 * adds the time up (`library::copies`); nothing here does it again. No Tauri
 * or React import, so `pnpm test` runs it under Node.
 */
import type { Game, GameCopies, Origin, OtherCopy, PlaytimePart, Source } from "./tauri.ts";

/**
 * One of each group of joined copies, in the given order. They all show the
 * same time, so whatever adds games up goes through here first.
 */
export function oncePerGame<G extends Pick<Game, "copies">>(games: readonly G[]): G[] {
  const seen = new Set<string>();
  return games.filter(({ copies }) => {
    if (copies === null) return true;
    if (seen.has(copies.group)) return false;
    seen.add(copies.group);
    return true;
  });
}

/**
 * The time to show beside a copy's own "last played": the shown sum, but only
 * when this copy was played itself. "Never played · 102 h" says two things.
 */
export const playtimeOfPlayed = (game: Pick<Game, "lastPlayedAt" | "totalPlaytimeSecs"> | undefined): number =>
  game && game.lastPlayedAt !== null ? game.totalPlaytimeSecs : 0;

/**
 * The word under a card: a store's game always says its store; any other one
 * only where a second copy stands in the library too.
 */
export const cardSource = (game: Pick<Game, "store" | "origin" | "copies">): Source | null =>
  game.store ?? (game.copies?.twin ? (game.origin ?? "other") : null);

/** Who packed the game, for its own page: under the same rule, and only when it is known. */
export const shownOrigin = (game: Pick<Game, "store" | "origin" | "copies">): Origin | null =>
  game.store === null && game.copies?.twin ? game.origin : null;

/** Less than this a removed copy has no time worth naming. */
const A_MINUTE = 60;

/**
 * The one row about the other copies on a game's page. `others`: the copies
 * its buttons are about, as they are sent back to Rust.
 */
export type CopiesRow =
  | { kind: "offer"; copies: OtherCopy[]; /** The time in the one copy that was removed. */ removedSecs: number | null; others: string[] }
  | { kind: "joined"; parts: PlaytimePart[]; others: string[] }
  | { kind: "apart"; others: string[] };

/** An open question first, then what is added up, then what is kept apart. `null`: nothing to say. */
export function copiesRow(copies: GameCopies | null): CopiesRow | null {
  if (copies === null) return null;
  const { offered, joined, parts, apart } = copies;
  const [first, second] = offered;
  if (first) {
    const removedSecs = !second && first.removed && first.secs >= A_MINUTE ? first.secs : null;
    return { kind: "offer", copies: offered, removedSecs, others: offered.map((copy) => copy.node) };
  }
  if (joined.length > 0) return { kind: "joined", parts, others: joined };
  return apart.length > 0 ? { kind: "apart", others: apart } : null;
}
