/**
 * Pure rules of moving a game to another drive (no Tauri/React import, so
 * `pnpm test` runs them under Node). Rust checks everything again
 * (`library::mover`); these only word and disable what it would refuse.
 */
import type { Drive, Game, GameMovePhase, GameMoveProgress } from "../../lib/tauri.ts";

/** Why a game cannot be moved right now. */
export type MoveBlock = "running" | "steam" | "busy" | "noFolder";

/** Mirrors `mover::SPACE_MARGIN`. */
export const SPACE_MARGIN = 512 * 1024 * 1024;

const STEAM_LIBRARY = /[\\/]steamapps[\\/]common[\\/]+[^\\/]/i;

/** Steam keeps its own record of the folder: only Steam may move it. */
export const isSteamManaged = (game: Pick<Game, "installDir" | "steamAppId">): boolean =>
  game.steamAppId !== null || STEAM_LIBRARY.test(game.installDir);

/**
 * `null` = it can be moved. The game that is being moved is not blocked: its
 * button reopens the progress.
 */
export function moveBlock(
  game: Pick<Game, "id" | "installDir" | "steamAppId">,
  state: { running: boolean; movingId: string | null; folderMissing?: boolean },
): MoveBlock | null {
  if (state.movingId === game.id) return null;
  if (isSteamManaged(game)) return "steam";
  if (state.running) return "running";
  if (state.folderMissing) return "noFolder";
  return state.movingId !== null ? "busy" : null;
}

const trimEnd = (path: string) => path.replace(/[\\/]+$/, "");

/** `D:\Games` + `C:\Old\Hades` → `D:\Games\Hades`. */
export function destinationOf(parent: string, installDir: string): string {
  const name = trimEnd(installDir).split(/[\\/]/).pop() ?? "";
  return `${trimEnd(parent)}\\${name}`;
}

/** The known drive `path` is on. */
export function driveFor<D extends Pick<Drive, "mount">>(path: string, drives: readonly D[]): D | null {
  const letter = path.slice(0, 2).toLowerCase();
  return drives.find((d) => d.mount.slice(0, 2).toLowerCase() === letter) ?? null;
}

/** Bytes the move needs (margin included) when the drive has less; `null` = enough, or not known. */
export function missingSpace(sizeBytes: number | null, freeBytes: number | null): number | null {
  if (sizeBytes === null || freeBytes === null) return null;
  const needed = sizeBytes + SPACE_MARGIN;
  return freeBytes < needed ? needed : null;
}

/** Share of the bytes copied, 0–1. A game of empty files is done once they are all there. */
export function moveRatio(p: Pick<GameMoveProgress, "phase" | "copiedBytes" | "totalBytes">): number {
  if (p.phase === "scanning") return 0;
  if (p.phase !== "copying") return 1;
  return p.totalBytes > 0 ? Math.min(1, p.copiedBytes / p.totalBytes) : 0;
}

/** Once the library points at the copy there is nothing left to cancel. */
export const canCancelMove = (phase: GameMovePhase): boolean => phase !== "finalizing";
