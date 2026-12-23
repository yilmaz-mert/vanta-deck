/**
 * What the install window shows (no Tauri/React import, so `pnpm test` runs it
 * under Node). An install is told by two things: the chain of "Bitince kur"
 * (`AutoInstallView`), or the run the user started here (`InstallProgress`).
 * - `viewOf`: before, running, done or stopped. A chain checks the game before
 *   it asks the library, a run started here the other way round.
 * - `stepsOf`: the steps of this one install, in their order.
 * - `shownRatio`: the one percentage; the same number as on the card while the
 *   install runs, and it never goes back afterwards.
 * - `wayOnFrom`: the main button of a stop.
 */
import { isDamaged, landedElsewhere } from "../../lib/install-progress.ts";
import type { AutoInstallView, CompletedDownload, InstallProgress, ScanCandidate, SetupFate } from "../../lib/tauri.ts";

export type Step = "install" | "verify" | "library" | "clean";

export type StopReason =
  /** Windows' question was answered with no: nothing has changed. */
  | "denied"
  /** Files of the installed game are not whole. */
  | "damaged"
  /** Vanta could not install it. */
  | "engine"
  /** The game's own setup reported an error. */
  | "own"
  | "cancelled"
  /** The app was closed meanwhile. */
  | "interrupted"
  /** Files were written, but nothing says that it finished. */
  | "unsure"
  /** The user stopped following it. */
  | "dismissed"
  /** The setup window closed well and the folder is empty. */
  | "elsewhere";

export type View =
  | { kind: "setup" }
  /** The game's own setup window is open. */
  | { kind: "ownOpen" }
  /** In line, or Windows is asking. */
  | { kind: "wait" }
  | { kind: "run"; step: Step }
  | { kind: "pick" }
  | { kind: "ready" }
  | { kind: "stop"; why: StopReason };

type Run = Pick<InstallProgress, "phase" | "engine" | "planned" | "library" | "report" | "setupFate" | "interrupted" | "dismissed" | "exitCode" | "writtenBytes">;
type Chain = Pick<AutoInstallView, "stage" | "stop" | "library">;
/** The library's game in the install folder: `null` = none, `undefined` = the library is not read yet. */
type InLibrary = string | null | undefined;

const isSeenTo = (fate: SetupFate | null) => fate !== "waiting" && fate !== "checking";

/** The library is still asked, or the game checked: nothing new can be started from this download. */
export const isSettling = (run: Pick<Run, "phase" | "planned" | "library" | "setupFate"> | null): boolean =>
  run !== null && run.phase === "completed" && !run.planned && (run.library === null || !isSeenTo(run.setupFate));

export function viewOf(chain: Chain | null, run: Run | null, game: InLibrary): View {
  if (run?.phase === "running") return run.engine === "wizard" ? { kind: "ownOpen" } : { kind: "run", step: "install" };
  if (chain) {
    switch (chain.stage) {
      case "queued":
      case "waitingGame":
      case "permission":
        return { kind: "wait" };
      case "installing":
        return { kind: "run", step: "install" };
      case "verifying":
        return { kind: "run", step: "verify" };
      case "library":
        return { kind: "run", step: "library" };
      case "cleaning":
        return { kind: "run", step: "clean" };
      case "done":
        return { kind: (game === undefined ? chain.library === "pick" : game === null) ? "pick" : "ready" };
      case "needsWizard":
        return { kind: "setup" };
      case "stopped":
        // No room, or a folder that cannot be used: what is wrong is said where the folder is chosen.
        if (chain.stop === "permissionDenied") return { kind: "stop", why: "denied" };
        if (chain.stop === "verifyFailed") return { kind: "stop", why: "damaged" };
        if (chain.stop === "installFailed") return { kind: "stop", why: run ? whyStopped(run) : "interrupted" };
        return { kind: "setup" };
    }
  }
  if (run === null) return { kind: "setup" };
  if (run.phase !== "completed") return { kind: "stop", why: whyStopped(run) };
  if (!run.planned && run.library === null) return { kind: "run", step: "library" };
  if (run.setupFate === "damaged" || (isDamaged(run.report) && typeof game !== "string")) return { kind: "stop", why: "damaged" };
  // Asked first: the game is there to be played, whatever becomes of the downloaded files.
  if (game === undefined ? run.library === "pick" : game === null) return { kind: "pick" };
  return isSeenTo(run.setupFate) ? { kind: "ready" } : { kind: "run", step: "verify" };
}

/** Why a run that is over brought no whole game; its card says it with the same words. */
export function whyStopped(run: Omit<Run, "planned" | "library" | "report" | "setupFate">): StopReason {
  if (run.dismissed) return "dismissed";
  if (run.interrupted) return "interrupted";
  if (run.phase === "failed") return run.engine === "arc" ? "engine" : "own";
  if (run.phase === "cancelled") return landedElsewhere(run) ? "elsewhere" : "cancelled";
  // A chain calls a completed run failed only for what its check found.
  return run.phase === "completed" ? "damaged" : "unsure";
}

export function stepsOf(chain: Pick<AutoInstallView, "wipeSetup"> | null, run: Pick<Run, "setupFate"> | null): Step[] {
  if (chain) return ["install", "verify", "library", ...(chain.wipeSetup ? (["clean"] as const) : [])];
  return ["install", "library", ...(run !== null && run.setupFate !== null ? (["verify", "clean"] as const) : [])];
}

/** Everything after the install itself is short beside it. */
const NEARLY = 0.99;

export function shownRatio(step: Step, percent: number | null): number | null {
  if (step !== "install") return NEARLY;
  return percent === null ? null : Math.min(percent / 100, NEARLY);
}

export type WayOn =
  /** The same start once more, Windows asks again. */
  | "allow"
  /** The game's own setup window, in the same folder. */
  | "own"
  /** Back to the first page. */
  | "again"
  /** Which file starts the game. */
  | "add"
  /** The folder it really went to. */
  | "show";

/** The one filled button. `empty`: nothing was written, so there is nothing to add. */
export function wayOnFrom(why: StopReason, empty: boolean): WayOn {
  switch (why) {
    case "denied":
      return "allow";
    case "engine":
      return "own";
    case "elsewhere":
      return "show";
    case "unsure":
    case "dismissed":
      return empty ? "again" : "add";
    default:
      return "again";
  }
}

export const canCleanPartial = (run: Pick<InstallProgress, "partialCleanable" | "phase"> | null): boolean =>
  run !== null && run.partialCleanable && run.phase !== "running";

// ── Which file starts the game ────────────────────────────────────────────

export interface ExeChoice {
  path: string;
  relative: string;
  sizeBytes: number;
  /** The game's folder as the scan sees it; `null` = picked by hand, the library finds it. */
  installDir: string | null;
}

/** More than this is a list to search, not a question. */
const SHOWN = 4;

export const samePath = (a: string, b: string): boolean => a.replaceAll("/", "\\").toLowerCase() === b.replaceAll("/", "\\").toLowerCase();

/** The scan's best guesses, best first, over every folder it found a game in. */
export function exeChoices(candidates: readonly Pick<ScanCandidate, "installDir" | "exeOptions">[]): ExeChoice[] {
  return candidates
    .flatMap(({ installDir, exeOptions }) => exeOptions.map((o) => ({ ...o, installDir })))
    .sort((a, b) => b.score - a.score)
    .slice(0, SHOWN)
    .map(({ path, relative, sizeBytes, installDir }) => ({ path, relative, sizeBytes, installDir }));
}

/** Its game is installed and its installer still there (and no chain of "Bitince kur" at work on it). */
export function canInstallAgain<T extends Pick<CompletedDownload, "present" | "setups" | "inPlace" | "holdsGame" | "installed" | "autoInstall">>(item: T): item is T & { installed: NonNullable<T["installed"]> } {
  const idle = item.autoInstall === null || ["done", "stopped", "needsWizard"].includes(item.autoInstall.stage);
  return idle && item.present && item.setups.length > 0 && !item.inPlace && !item.holdsGame && item.installed !== null;
}
