/**
 * Pure rules of removing an installed game (no Tauri/React import, so
 * `pnpm test` runs them under Node). Rust checks everything again
 * (`library::uninstall`); these only word and disable what it would refuse.
 */
import type { CloudGame, UninstallMethod, UninstallPlan, UninstallReport } from "./tauri.ts";

/** Why a game cannot be removed right now. */
export type UninstallBlock = "running" | "moving" | "busy";

/**
 * `null` = it can be removed. The game that is being removed is not blocked:
 * its button reopens the dialog.
 */
export function uninstallBlock(
  gameId: string,
  state: { running: boolean; movingId: string | null; removingId: string | null },
): UninstallBlock | null {
  if (state.removingId === gameId) return null;
  if (state.running) return "running";
  if (state.movingId === gameId) return "moving";
  return state.removingId !== null ? "busy" : null;
}

/** What "remove" means: from the disk, or only from the library. */
export type RemovalChoice = "disk" | "library";

/**
 * The answer that is picked. `chosen`: the user's own click, if any.
 * Not on the disk, or refused by Rust: only the library can let go of the
 * game. A folder that may hold other things starts with the library too;
 * what an uninstaller left (`leftover`) has buttons of its own.
 */
export function removalChoice(
  chosen: RemovalChoice | null,
  plan: Pick<UninstallPlan, "method" | "unsure"> | null,
  state: { refused: boolean; leftover: boolean },
): RemovalChoice {
  if (state.refused || plan?.method === "record") return "library";
  return chosen ?? (plan?.unsure && !state.leftover ? "library" : "disk");
}

const key = (path: string) => `${path.replaceAll("/", "\\").replace(/\\+$/, "").toLowerCase()}\\`;

/** `path` is `folder` or lies in it. */
const isInside = (path: string, folder: string): boolean => key(path).startsWith(key(folder));

/**
 * What to say about the game's saves before the game goes.
 * - `insideUnsaved`: they are in the folder and have no current backup.
 * - `insideSaved`: they are in the folder, the backup is current.
 * - `unsaved`: they are elsewhere and stay, but have no current backup.
 * - `saved`: they are elsewhere and stay, the backup is current.
 * - `unknown`: no save was found. Not worth a word when Steam removes the game.
 */
export type SaveAdvice = "insideUnsaved" | "insideSaved" | "unsaved" | "saved" | "unknown";

export function saveAdvice(
  saves: Pick<CloudGame, "paths" | "state"> | null,
  folder: string,
  method: UninstallMethod,
): SaveAdvice | null {
  if (method === "record") return null;
  const found = (saves?.paths ?? []).filter((path) => path.found && path.resolved !== null);
  if (found.length === 0) return method === "steam" ? null : "unknown";
  const inside = found.some((path) => path.resolved !== null && isInside(path.resolved, folder));
  const current = saves?.state === "upToDate";
  if (inside) return current ? "insideSaved" : "insideUnsaved";
  return current ? "saved" : "unsaved";
}

/**
 * How a removal ended.
 * - `handedOver`: Steam or Windows was opened; it goes on there.
 * - `done`: nothing is left.
 * - `kept`: the game's own uninstaller closed and the game is still there.
 * - `rest`: the uninstaller is through, files are left in the folder.
 * - `stuck`: some of the files could not be deleted; `denied`: none could.
 */
export type UninstallEnd = "handedOver" | "done" | "kept" | "rest" | "stuck" | "denied";

export function endOf(method: UninstallMethod, report: Pick<UninstallReport, "gone" | "files" | "left">): UninstallEnd {
  if (method === "steam" || method === "windows") return "handedOver";
  if (report.gone && report.left === 0) return "done";
  if (method === "own") return report.gone ? "rest" : "kept";
  return report.files === 0 ? "denied" : "stuck";
}
