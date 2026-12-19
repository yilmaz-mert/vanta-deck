/**
 * "Yer açma önerisi" (Step 16.18): which installed games the storage tab
 * offers to move or uninstall. Pure rules; type-only imports, so Node's test
 * runner (`pnpm test`) runs this file too.
 *
 * Nothing here deletes anything: the card only shows the games and the
 * library's own move and uninstall buttons.
 */
import type { GameStorage } from "@/lib/tauri";

/** A game is offered once it has not been opened for this many days. */
export const IDLE_DAYS = 90;
/** Smaller games free too little to be worth the question. */
export const MIN_BYTES = 5 * 1024 ** 3;
/** The card stays short. */
export const MAX_PICKS = 3;

const DAY_SECS = 86_400;

type Game = Pick<GameStorage, "gameId" | "sizeBytes" | "lastPlayedAt">;

export interface SpacePick<G extends Game> {
  game: G;
  /** Whole days since it was last played or, never played, since it was added. */
  idleDays: number;
  /** Never played through Vanta: `idleDays` counts from when it was added. */
  never: boolean;
}

export interface SpaceInput {
  /** Unix seconds. */
  now: number;
  /** Library `addedAt` (Unix seconds) by game id. */
  addedAt: ReadonlyMap<string, number>;
  /** Never offered and not counted: favourites, games marked "Oynuyorum", running games. */
  keep: ReadonlySet<string>;
  /** "Bunu önerme": left out of the list, counted in `hidden`. */
  hidden: ReadonlySet<string>;
}

export interface SpaceSuggestion<G extends Game> {
  /** Biggest and longest forgotten first, at most {@link MAX_PICKS}. */
  picks: SpacePick<G>[];
  /** How many games would be offered but the user asked not to see them. */
  hidden: number;
}

/** Size weighted by idleness: 30 more idle days count as one more copy of the game. */
const weight = (p: SpacePick<Game>): number => (p.game.sizeBytes ?? 0) * (1 + p.idleDays / 30);

/**
 * Candidates: folder present and at least {@link MIN_BYTES}, idle at least
 * {@link IDLE_DAYS}, not a favourite, not running. A game with no date at all
 * is left out: its idleness is unknown.
 */
export function freeSpaceSuggestion<G extends Game>(games: readonly G[], input: SpaceInput): SpaceSuggestion<G> {
  const picks: SpacePick<G>[] = [];
  let hidden = 0;
  for (const game of games) {
    if (game.sizeBytes === null || game.sizeBytes < MIN_BYTES || input.keep.has(game.gameId)) continue;
    const since = game.lastPlayedAt ?? input.addedAt.get(game.gameId) ?? null;
    if (since === null) continue;
    const idleDays = Math.floor((input.now - since) / DAY_SECS);
    if (idleDays < IDLE_DAYS) continue;
    if (input.hidden.has(game.gameId)) {
      hidden += 1;
      continue;
    }
    picks.push({ game, idleDays, never: game.lastPlayedAt === null });
  }
  picks.sort((a, b) => weight(b) - weight(a) || a.game.gameId.localeCompare(b.game.gameId));
  return { picks: picks.slice(0, MAX_PICKS), hidden };
}

/** What the listed games would free together. */
export const freedBytes = (picks: readonly SpacePick<Game>[]): number => picks.reduce((sum, p) => sum + (p.game.sizeBytes ?? 0), 0);
