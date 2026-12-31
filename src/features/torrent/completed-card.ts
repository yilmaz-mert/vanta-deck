/**
 * How a finished download's card stands, and with it the one step that comes
 * next. Pure: also run by `pnpm test`.
 * - `cardState`: its state, whatever else is known of it; an install under way
 *   or just ended speaks before what is on the disk.
 * - `asksFirst`: whether nothing goes on with it until the user presses
 *   something.
 * - `leadCard`: the card with the page's filled button, if there is one.
 * - `setupNote`: why an installed game's setup files are still there, or its
 *   way into the library is the user's.
 */
import { isDamaged } from "../../lib/install-progress.ts";
import type { AutoInstallView, CompletedDownload, InstallProgress } from "../../lib/tauri.ts";

export type CardState =
  /** A "Bitince kur" chain is on it (`auto-install-view.ts`). */
  | "chain"
  /** An install the user started: running, ended without a game, its game being checked, its game damaged. */
  | "running"
  | "ended"
  | "settling"
  | "damaged"
  | "moving"
  /** The downloaded files are gone; so is the game, or it never was installed. */
  | "gone"
  /** The downloaded files are gone, the game is there. */
  | "cleaned"
  /** The game is played from these files. */
  | "inPlace"
  /** Its game is there, its setup files too. */
  | "installed"
  | "install"
  | "place"
  | "archive"
  /** A film or series, to watch; a copy of a film disc: only its folder to open. */
  | "video"
  | "disc"
  | "unknown";

type Item = Pick<CompletedDownload, "present" | "kind" | "setups" | "installed" | "inPlace" | "holdsGame" | "autoInstall">;
type Run = Pick<InstallProgress, "phase" | "interrupted" | "setupFate" | "library" | "report">;

/** `run` = the install of this download, if one was; `played` = the library has a game in its folder. */
export function cardState(item: Item, run: Run | null, moving: boolean, played: boolean): CardState {
  if (item.autoInstall !== null && item.autoInstall.stage !== "done") return "chain";
  if (run?.phase === "running") return "running";
  if (moving) return "moving";
  if (!item.present) return item.installed === null ? "gone" : "cleaned";
  if (run) {
    const whole = run.phase === "completed";
    // Called off over a game that stands: that game counts.
    if (!whole && (run.phase !== "cancelled" || run.interrupted || item.installed === null)) return "ended";
    if (run.setupFate === "checking" || (run.setupFate === "waiting" && run.library === null)) return "settling";
    if (whole && (isDamaged(run.report) || run.setupFate === "damaged")) return "damaged";
  }
  if (item.inPlace) return "inPlace";
  if (item.installed !== null) return "installed";
  if (item.holdsGame || (item.kind === "ready" && played)) return "inPlace";
  // Before the installers: one beside a film is never offered.
  if (item.kind === "video" || item.kind === "disc") return item.kind;
  if (item.setups.length > 0) return "install";
  return item.kind === "ready" ? "place" : item.kind === "archive" ? "archive" : "unknown";
}

export function asksFirst(item: Item, state: CardState): boolean {
  if (state !== "chain") return state === "install" || state === "place";
  const chain = item.autoInstall;
  if (chain === null || !item.present || item.setups.length === 0) return false;
  return chain.stage === "needsWizard" || (chain.stage === "stopped" && chain.stop !== "verifyFailed");
}

/**
 * The only card that waits for the user. Several wait for the same thing with
 * equal right, so none of them stands out: their buttons look alike.
 */
export function leadCard<T extends Item>(items: readonly T[], stateOf: (item: T) => CardState): T | null {
  const waiting = items.filter((item) => asksFirst(item, stateOf(item)));
  return waiting.length === 1 ? (waiting[0] ?? null) : null;
}

/**
 * `pick`: which file starts the game is unclear; `unchecked`: nothing proved
 * the game whole; `left`: the files could not all be deleted. The last two only
 * when they were to go. `game` = the library's game there (`undefined` = not read yet).
 */
export function setupNote(
  chain: Pick<AutoInstallView, "library" | "wipeSetup" | "wiped" | "unchecked"> | null,
  run: Pick<InstallProgress, "library" | "setupFate"> | null,
  game: string | null | undefined,
): "pick" | "unchecked" | "left" | null {
  if (game === null && (chain ?? run)?.library === "pick") return "pick";
  if (chain) return !chain.wipeSetup || chain.wiped ? null : chain.unchecked ? "unchecked" : "left";
  return run?.setupFate === "unchecked" ? "unchecked" : run?.setupFate === "failed" ? "left" : null;
}
