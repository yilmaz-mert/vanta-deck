/**
 * What a new list of finished downloads announces, once each: a download that
 * just finished (and what comes next), a "Kur ve unut" (Step 16.17) chain
 * that reached its end, stopped, or turned out to need the user, and a plan
 * that was let go. Pure (no Tauri/React import), so `pnpm test` runs it
 * under Node.
 */
import type { AutoInstallStop, AutoInstallView, CompletedDownload, CompletedUpdate, InstallProgress, PlanDrop } from "./tauri.ts";

export type ChainNotice = "done" | "needsWizard" | "stopped";

/** A stop the same chain goes on from, with the choices already made (`torrent_retry_auto_install`). */
export function retryOf(stop: AutoInstallStop | null): "allow" | "retry" | null {
  if (stop === "permissionDenied") return "allow";
  return stop === "noSpace" ? "retry" : null;
}

/** Why a chain needs the user (`needsWizard`); a plan of an older version did not say. */
export const waitReason = (stop: AutoInstallStop | null): "ownSetup" | "missingFiles" | "unsupported" =>
  stop === "ownSetup" || stop === "missingFiles" ? stop : "unsupported";

/**
 * The notice a new list brings for one download: only when its chain just
 * reached the end, stopped or turned out to need the wizard. `before` is
 * `undefined` for a download the list did not hold yet.
 */
export function chainNotice(
  before: Pick<AutoInstallView, "stage" | "stop"> | null | undefined,
  after: Pick<AutoInstallView, "stage" | "stop"> | null,
): ChainNotice | null {
  if (after === null) return null;
  if (before && before.stage === after.stage && before.stop === after.stop) return null;
  switch (after.stage) {
    case "done":
    case "needsWizard":
    case "stopped":
      return after.stage;
    default:
      return null;
  }
}

/** Every notice the new list brings, by download; the first list after start announces nothing. */
export function chainNotices<T extends { id: number; autoInstall: Pick<AutoInstallView, "stage" | "stop"> | null }>(
  before: readonly T[] | null,
  after: readonly T[],
): { item: T; notice: ChainNotice }[] {
  if (before === null) return [];
  const old = new Map(before.map((item) => [item.id, item.autoInstall]));
  return after.flatMap((item) => {
    const notice = chainNotice(old.get(item.id), item.autoInstall);
    return notice ? [{ item, notice }] : [];
  });
}

/** What a finished download needs from the user: its installer, a place for a ready game, or a look at its card. */
export function wayOn(item: Pick<CompletedDownload, "present" | "inPlace" | "holdsGame" | "installed" | "autoInstall" | "setups" | "kind">): "install" | "place" | "look" {
  if (!item.present || item.inPlace || item.holdsGame || item.installed !== null || item.autoInstall !== null) return "look";
  // An installer beside a film is none of its own business.
  if (item.kind === "video" || item.kind === "disc") return "look";
  if (item.setups.length > 0) return "install";
  return item.kind === "ready" ? "place" : "look";
}

/** An install that keeps the next one in line: it runs, or the game is still checked before the downloaded files go (Rust `is_settling`). */
export const holdsTheLine = (run: Pick<InstallProgress, "phase" | "setupFate">): boolean =>
  run.phase === "running" || (run.phase === "completed" && (run.setupFate === "waiting" || run.setupFate === "checking"));

/**
 * Whether the install planned for download `id` starts as soon as it is there. Rust tells a finish before it
 * moves the line, so its card does not say yet what it waits for: another chain, or what `busy` stands for
 * (an install under way, a ready game being moved, a game open).
 */
export const startsNow = (id: number, items: readonly { id: number; autoInstall: Pick<AutoInstallView, "stage"> | null }[], busy: boolean): boolean =>
  !busy && !items.some((item) => item.id !== id && item.autoInstall !== null && !["done", "needsWizard", "stopped"].includes(item.autoInstall.stage));

export type CompletedNews<T> =
  /** `planned`: it installs by itself next. */
  | { kind: "finished"; id: number; name: string; planned: boolean }
  /** Also says that the download finished. */
  | { kind: "dropped"; name: string; why: PlanDrop }
  | { kind: "chain"; item: T; notice: ChainNotice };

/** Everything one update says, each download once. */
export function completedNews<T extends { id: number; autoInstall: Pick<AutoInstallView, "stage" | "stop"> | null }>(
  before: readonly T[] | null,
  update: Pick<CompletedUpdate, "justFinished" | "plansDropped"> & { items: readonly T[] },
): CompletedNews<T>[] {
  // Such a finish is told by its card's own notice, also when nothing is known of the list before.
  const waiting = new Set(update.justFinished.filter((done) => done.after === "ownSetup").map((done) => done.id));
  return [
    ...update.justFinished.flatMap(({ id, name, after }): CompletedNews<T>[] => {
      switch (after) {
        case "ownSetup":
          return [];
        case "user":
        case "install":
          return [{ kind: "finished", id, name, planned: after === "install" }];
        default:
          return [{ kind: "dropped", name, why: after }];
      }
    }),
    ...update.items.filter((item) => waiting.has(item.id)).map((item): CompletedNews<T> => ({ kind: "chain", item, notice: "needsWizard" })),
    ...update.plansDropped.map(({ name, why }): CompletedNews<T> => ({ kind: "dropped", name, why })),
    ...chainNotices(before, update.items.filter((item) => !waiting.has(item.id))).map((news): CompletedNews<T> => ({ kind: "chain", ...news })),
  ];
}
