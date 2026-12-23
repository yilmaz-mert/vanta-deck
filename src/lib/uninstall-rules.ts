/**
 * Pure rules of removing an installed game (no Tauri/React import, so
 * `pnpm test` runs them under Node). Rust checks everything again
 * (`library::uninstall`); these only word and disable what it would refuse.
 */
import type { CloudGame, UninstallMethod, UninstallPlan, UninstallReport, UninstallWait } from "./tauri.ts";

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

/** What a try left to decide. */
type Ended = { end: UninstallEnd; report: Pick<UninstallReport, "left" | "links"> };

/**
 * How a try ended, after one that had already deleted a part of the game
 * (`before`): that no file went this time does not make the game whole again.
 */
export const endAfter = (before: UninstallEnd | null, end: UninstallEnd): UninstallEnd =>
  end === "untouched" && (before === "stuck" || before === "rest") ? "stuck" : end;

/**
 * What the dialog is about.
 * - `ask`: Vanta deletes the folder (also while the way is read, and when Rust refuses).
 * - `others`: Steam, its own uninstaller or Windows does it.
 * - `stuck`: some files could not be deleted; `rest`: its own uninstaller left some.
 * - `links`: only links are left. No deletion takes them, so none is offered.
 * - `missing`: the folder is not there any more; only the entry is left.
 */
export type RemovalView = "ask" | "others" | "stuck" | "rest" | "links" | "missing";

/** `method`: of the plan as last read; `null` while it is read again after a try, or was refused. */
export function removalView(method: UninstallMethod | null, ended: Ended | null): RemovalView {
  if (method === "record") return "missing";
  if (ended?.end === "rest" || ended?.end === "stuck") {
    if (ended.report.left === 0 && ended.report.links > 0) return "links";
    // Another uninstaller may still know what is left (`own`, `windows`).
    if (method === null || method === "folder") return ended.end;
  }
  if (method === null) return ended?.end === "kept" ? "others" : "ask";
  return method === "folder" ? "ask" : "others";
}

/**
 * The plan to show when it was read again under an open dialog: the new one
 * (its numbers), unless another way or warning would move what is on the
 * screen: then only what it waits for is new. Rust looks at the way again
 * before anything is deleted. A folder that is gone always counts.
 */
export function planOnReturn<P extends Pick<UninstallPlan, "method" | "unsure" | "waitsFor">>(shown: P | null, next: P): P {
  if (shown === null || next.method === "record" || (shown.method === next.method && shown.unsure === next.unsure)) return next;
  return { ...shown, waitsFor: next.waitsFor };
}

/** Whether the dialog still waits for the same thing. */
export function sameWait(a: UninstallWait | null, b: UninstallWait | null): boolean {
  if (a === null || b === null) return a === b;
  return a.kind === b.kind && (a.kind !== "program" || (b.kind === "program" && a.name === b.name));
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
