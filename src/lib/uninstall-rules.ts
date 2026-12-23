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
 * - `done`: no file and no link is left (an empty folder may be).
 * - `kept`: the game's own uninstaller closed and the game is still there.
 * - `rest`: the uninstaller is through, files are left in the folder.
 * - `stuck`: something of it could not be deleted; `untouched`: no file could.
 */
export type UninstallEnd = "handedOver" | "done" | "kept" | "rest" | "stuck" | "untouched";

export function endOf(method: UninstallMethod, report: Pick<UninstallReport, "gone" | "files" | "left" | "links">): UninstallEnd {
  if (method === "steam" || method === "windows") return "handedOver";
  if (report.gone && report.left === 0 && report.links === 0) return "done";
  if (method === "own") return report.gone ? "rest" : "kept";
  return report.files === 0 && report.left > 0 ? "untouched" : "stuck";
}

/**
 * What is left to do by hand after Vanta could not delete every file.
 * - `explorer`: Windows can (its own admin prompt, the Recycle Bin): show the folder there.
 * - `gone`: the folder is not there any more; only the library's entry is left.
 * `now`: the plan as last read (none for a drive that is away, that is an error
 * of its own). The entry is still never forgotten without asking. Links that
 * stayed are no failure.
 */
export type ByHand = "explorer" | "gone";

export function byHand(ended: { end: UninstallEnd; report: Pick<UninstallReport, "left"> } | null, now: Pick<UninstallPlan, "method"> | null): ByHand | null {
  if (ended === null || (ended.end !== "stuck" && ended.end !== "untouched") || ended.report.left === 0) return null;
  return now?.method === "record" ? "gone" : "explorer";
}

/** Only links stayed. No deletion takes them (`core::folder_remove`), so none is offered; the user can remove them in Explorer. */
export const onlyLinksLeft = (ended: { report: Pick<UninstallReport, "left" | "links"> } | null): boolean =>
  ended !== null && ended.report.left === 0 && ended.report.links > 0;

/**
 * The plan to show when it was read again under an open dialog: the new one
 * (its numbers), unless another way or warning would move what is on the
 * screen. Rust looks at the way again before anything is deleted.
 */
export function planOnReturn<P extends Pick<UninstallPlan, "method" | "unsure">>(shown: P | null, next: P): P {
  return shown === null || (shown.method === next.method && shown.unsure === next.unsure) ? next : shown;
}

/** Why something stayed after Vanta deleted, with how much of it: only what Windows said, never a guess. */
export function whatStayed({ left, held, links }: Pick<UninstallReport, "left" | "held" | "links">): { why: "held" | "refused" | "links"; count: number }[] {
  const all = [
    { why: "held" as const, count: held },
    { why: "refused" as const, count: left - held },
    { why: "links" as const, count: links },
  ];
  return all.filter(({ count }) => count > 0);
}
