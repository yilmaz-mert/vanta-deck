/**
 * One game in several copies: what the UI works out from `Game.copies`. Rust
 * adds the time up (`library::copies`); nothing here does it again. No Tauri
 * or React import, so `pnpm test` runs it under Node.
 */
import type { Game } from "./tauri.ts";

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
