/**
 * Which games run right now, as `vanta://game-status` and `running_games` tell
 * it. Pure (no Tauri or React import): `scripts/live-games.test.mjs` loads it.
 */
import type { GameStatus } from "./tauri.ts";

export interface LiveGames {
  /** gameId → session start (unix seconds), the awaited ones included. */
  running: Record<string, number>;
  /** Of those, the ones somebody else was asked to start and nobody has seen yet. */
  awaiting: Record<string, true>;
}

export function withStatus(live: LiveGames, status: GameStatus, nowSecs: number): LiveGames {
  const running = { ...live.running };
  const awaiting = { ...live.awaiting };
  delete running[status.gameId];
  delete awaiting[status.gameId];
  if (status.running) running[status.gameId] = status.startedAt ?? nowSecs;
  if (status.running && status.awaiting) awaiting[status.gameId] = true;
  return { running, awaiting };
}
