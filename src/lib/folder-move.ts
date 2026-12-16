/**
 * Pure rules of moving a folder to another place (no Tauri/React import):
 * a library game and a finished download that is ready to play go the same
 * way (`core::folder_move`), so they show and check the same.
 */
import type { GameMovePhase, GameMoveProgress } from "./tauri.ts";

/** Mirrors `folder_move::SPACE_MARGIN`. */
export const SPACE_MARGIN = 512 * 1024 * 1024;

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
