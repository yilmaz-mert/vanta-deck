/**
 * What the tray panel's "now" card holds and which games the quiet list
 * under it names. Pure (no Tauri or React import): `scripts/tray-view.test.mjs`
 * loads it.
 */
import { oncePerGame } from "../../lib/copies.ts";
import type { Game } from "@/lib/tauri";

/** What runs, as far as the card needs it. */
export interface Work {
  installing: boolean;
  /** A download stands (running, stopped by an error or paused). */
  downloads: boolean;
}

/** The card's top part. */
export type Top = "playing" | "install" | "downloads" | "idle" | "empty";
/** Under the separator, if anything. */
export type Below = "install" | "downloads" | "gameMode" | "summary" | null;

/**
 * One card for what is happening: a running game first, then an install,
 * then the downloads, else the last game. Under it, one more thing: while a
 * game runs, an install (it needs watching) before what game mode changed,
 * before the downloads; downloads under an install; the week under the last
 * game.
 */
export function nowCard({ playing, hasGames, work, gameModeOn }: { playing: boolean; hasGames: boolean; work: Work; gameModeOn: boolean }): { top: Top; below: Below } {
  if (playing) {
    const below = work.installing ? "install" : gameModeOn ? "gameMode" : work.downloads ? "downloads" : null;
    return { top: "playing", below };
  }
  if (work.installing) return { top: "install", below: work.downloads ? "downloads" : null };
  if (work.downloads) return { top: "downloads", below: null };
  return hasGames ? { top: "idle", below: "summary" } : { top: "empty", below: null };
}

/** The game that has run longest: its session is the one the card counts. */
export function playingGame(games: readonly Game[], running: Readonly<Record<string, number>>): { game: Game; startedAt: number } | null {
  let found: { game: Game; startedAt: number } | null = null;
  for (const game of games) {
    const startedAt = running[game.id];
    if (startedAt !== undefined && (found === null || startedAt < found.startedAt)) found = { game, startedAt };
  }
  return found;
}

/** Last played first, then the newest; never played games after every played one. */
function byRecent(a: Game, b: Game): number {
  return (b.lastPlayedAt ?? -1) - (a.lastPlayedAt ?? -1) || b.addedAt - a.addedAt;
}

/**
 * The list under the card: other running games, then the last played (or
 * newest) ones. The card's own game is not named twice.
 */
export function listGames(games: readonly Game[], running: Readonly<Record<string, number>>, cardGameId: string | null, limit: number): Game[] {
  if (limit <= 0) return [];
  const others = games.filter((g) => g.id !== cardGameId);
  const live = others.filter((g) => g.id in running);
  const rest = others.filter((g) => !(g.id in running)).sort(byRecent);
  return [...live, ...rest].slice(0, limit);
}

/** The last game, for the idle card: the most recently played, else the newest. */
export function lastGame(games: readonly Game[]): Game | null {
  return [...games].sort(byRecent)[0] ?? null;
}

/** The whole library's playtime, and how many games were played in the last 7 days. Joined copies are one game. */
export function librarySummary(games: readonly Game[], nowSecs: number): { totalSecs: number; playedLastWeek: number } {
  const since = nowSecs - 7 * 86_400;
  return {
    totalSecs: oncePerGame(games).reduce((sum, g) => sum + g.totalPlaytimeSecs, 0),
    playedLastWeek: oncePerGame(games.filter((g) => g.lastPlayedAt !== null && g.lastPlayedAt >= since)).length,
  };
}

/** How many whole rows of `rowHeight` fit in `height` (the list never shows half a row). */
export function fitRows(height: number, rowHeight: number): number {
  if (!(height > 0) || !(rowHeight > 0)) return 0;
  return Math.floor((height + 0.5) / rowHeight);
}
