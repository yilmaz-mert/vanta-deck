/**
 * Pure rules of moving a game to another drive (no Tauri/React import, so
 * `pnpm test` runs them under Node). Rust checks everything again
 * (`library::mover`); these only word and disable what it would refuse.
 */
import type { Drive, Game, Store, UninstallMethod } from "../../lib/tauri.ts";

export { canCancelMove, missingSpace, moveRatio, SPACE_MARGIN } from "../../lib/folder-move.ts";

/** Why a game cannot be moved right now. */
export type MoveBlock = "running" | "steam" | "xbox" | "busy" | "noFolder";

const STEAM_LIBRARY = /[\\/]steamapps[\\/]common[\\/]+[^\\/]/i;

/** Steam keeps its own record of the folder: only Steam may move it. */
export const isSteamManaged = (game: Pick<Game, "installDir" | "steamAppId">): boolean =>
  game.steamAppId !== null || STEAM_LIBRARY.test(game.installDir);

/**
 * `null` = it can be moved. The game that is being moved is not blocked: its
 * button reopens the progress.
 */
export function moveBlock(
  game: Pick<Game, "id" | "installDir" | "steamAppId" | "store">,
  state: { running: boolean; movingId: string | null; folderMissing?: boolean },
): MoveBlock | null {
  if (state.movingId === game.id) return null;
  if (isSteamManaged(game)) return "steam";
  // An Xbox package is Windows' to move (`library::mover` refuses it too).
  if (game.store === "xbox") return "xbox";
  if (state.running) return "running";
  if (state.folderMissing) return "noFolder";
  return state.movingId !== null ? "busy" : null;
}

/**
 * Whether the store keeps its own record of the folder, which a move leaves
 * pointing at the old place (Epic's manifest, GOG's and Ubisoft's registry
 * keys; `mover::store_record_left_behind`). Vanta never writes them: it says so.
 */
export const storeRecordLeftBehind = (store: Store | null): store is "epic" | "gog" | "ubisoft" =>
  store === "epic" || store === "gog" || store === "ubisoft";

/**
 * The store that goes on listing the game as installed when Vanta deletes its
 * folder: nobody told the store. `null` when the game goes another way.
 */
export const storeStillLists = (store: Store | null, method: UninstallMethod): "epic" | "gog" | "ubisoft" | null =>
  method === "folder" && storeRecordLeftBehind(store) ? store : null;

/**
 * The name of a folder that may be only a part of a game (`x64`, `Game`…), for
 * a record made from an `.exe` alone; `null` for any other. Saving the game in
 * "Düzenle" looks for the whole folder again (`Library::update`), which stays
 * this one when Vanta is not sure (`scanner::game_root`). It never leaves a
 * `Release`, so that one gets no such advice.
 */
export function innerFolder(installDir: string): string | null {
  const name = trimEnd(installDir).split(/[\\/]/).pop() ?? "";
  return /^(binaries|bin|bin32|bin64|x64|x86|win32|win64|game|data|live|retail)$/i.test(name) ? name : null;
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
