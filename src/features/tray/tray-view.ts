/**
 * What the tray panel shows: which game stands in front, which ones on the
 * shelf, the one piece of work under them and what game mode did. Pure (no
 * Tauri or React import): `scripts/tray-view.test.mjs` loads it.
 */
import { partLines } from "../../app/game-mode-view.ts";
import type { Messages } from "../../i18n/index.ts";
import { oncePerGame } from "../../lib/copies.ts";
import { type DownloadSummary, installBarState, installRatio, isInstalling, rowBarState, rowRatio } from "../../lib/torrent-summary.ts";
import type { Game, GameModeView, InstallProgress, ServiceStatus } from "@/lib/tauri";

/** Covers on the shelf, besides the game in front. */
export const SHELF = 4;

/** The game that has run longest: its session is the one the panel counts. */
export function playingGame(games: readonly Game[], running: Readonly<Record<string, number>>): { game: Game; startedAt: number } | null {
  let found: { game: Game; startedAt: number } | null = null;
  for (const game of games) {
    const startedAt = running[game.id];
    if (startedAt !== undefined && (found === null || startedAt < found.startedAt)) found = { game, startedAt };
  }
  return found;
}

/** The last game: the most recently played, else the newest. The tray's menu names the same one (`library`). */
export function lastGame(games: readonly Game[]): Game | null {
  return [...games].sort((a, b) => (b.lastPlayedAt ?? -1) - (a.lastPlayedAt ?? -1) || b.addedAt - a.addedAt)[0] ?? null;
}

/** When a game was last touched: played, or added and not played since. */
const touched = (game: Game): number => Math.max(game.lastPlayedAt ?? 0, game.addedAt);

/**
 * The shelf beside the game in front: other running games, then by what was
 * played or added last, so a game just installed is there to start. A folder
 * scan adds many at once: at most two never played ones stand before the
 * played ones. Joined copies are one game.
 */
export function shelfGames(games: readonly Game[], running: Readonly<Record<string, number>>, front: Game | null): Game[] {
  const group = front?.copies?.group;
  const recent = games
    .filter((g) => g.id !== front?.id && (group === undefined || g.copies?.group !== group || g.id in running))
    .sort((a, b) => Number(b.id in running) - Number(a.id in running) || touched(b) - touched(a));
  const others = oncePerGame(recent);
  const fresh = others.filter((g) => g.lastPlayedAt === null && !(g.id in running));
  const held = new Set(fresh.slice(2).map((g) => g.id));
  return [...others.filter((g) => !held.has(g.id)), ...others.filter((g) => held.has(g.id))].slice(0, SHELF);
}

/** The picked game comes to the front and the one that stood there takes its place; the others stay where they are. */
export function bringForward(main: Game, shelf: readonly Game[], picked: string | null): { front: Game; shelf: Game[] } {
  const front = shelf.find((g) => g.id === picked);
  return front ? { front, shelf: shelf.map((g) => (g === front ? main : g)) } : { front: main, shelf: [...shelf] };
}

/** What the work is doing, in one word of `tray.work`. */
export type WorkWord = keyof Messages["tray"]["work"];

export interface PanelWork {
  kind: "install" | "download";
  name: string;
  word: WorkWord;
  /** 0–1; `null` when nobody knows how far. */
  ratio: number | null;
  /** `muted`: it stands still because the user or game mode asked. */
  state: "normal" | "neutral" | "muted" | "error";
  etaSecs: number | null;
  /** Bytes/s of all downloads; `null` while none runs. */
  speed: number | null;
  /** Downloads standing besides the one named. */
  others: number;
  /** What the word at its end does to all downloads; `null`: nothing to pause or resume. */
  action: "pause" | "resume" | null;
}

/** "Clair Obscur Expedition 33 [Repack]" is a file's name: the bracket at its end says nothing here. */
const plainName = (name: string): string => name.replace(/\s*\[[^\]]*\]\s*$/, "") || name;

/** The one piece of work under the games: an install before the downloads. */
export function panelWork(downloads: DownloadSummary, install: InstallProgress | null, pausedByMode: boolean): PanelWork | null {
  const { active, paused, failed, lead } = downloads;
  const action = active > 0 ? "pause" : paused > 0 ? "resume" : null;
  const speed = active > 0 ? downloads.speed : null;
  if (isInstalling(install)) {
    const word = install.cancelRequested ? "stopping" : install.engine === "wizard" ? "wizard" : "installing";
    const etaSecs = install.cancelRequested ? null : install.etaSecs;
    // Its own numbers only: the speed and the pause belong to the downloads beside it.
    return { kind: "install", name: plainName(install.name), word, ratio: installRatio(install), state: installBarState(install), etaSecs, speed: null, others: active, action: null };
  }
  if (lead === null) return null;
  const word = lead.status === "checking" ? "checking" : active > 0 ? "downloading" : failed > 0 ? "failed" : pausedByMode ? "pausedByMode" : "paused";
  return {
    kind: "download",
    name: plainName(lead.name),
    word,
    ratio: rowRatio(lead),
    state: rowBarState(lead),
    etaSecs: active > 0 ? lead.etaSecs : null,
    speed,
    others: Math.max(0, active + paused + failed - 1),
    action,
  };
}

/** Whether game mode is what stopped the downloads. */
export const modePausedDownloads = (view: GameModeView | null): boolean =>
  view?.on === true && view.parts.some((p) => p.part === "downloads" && (p.outcome === "applied" || p.outcome === "shared"));

/** What game mode did, in one sentence, and before it what it could not do. `null` while it is off or did nothing. */
export function modeSentence(view: GameModeView | null, dpi: ServiceStatus["state"] | null, m: Pick<Messages, "gameMode" | "tray">): { failed: string; done: string } | null {
  if (!view?.on) return null;
  const { gameMode: g, tray: w } = m;
  // The tray does not read the hardware service: the fans show what game mode asked for.
  const lines = partLines(view, { hardware: null, dpi }, g);
  const fan = view.settings.fanProfile;
  const word = {
    downloads: w.modeDid.downloads,
    power: w.modeDid.power,
    fans: fan === null ? "" : w.modeDid.fans(g.choices.fans[fan]),
    dpi: view.settings.dpi === "stop" ? w.modeDid.dpiStop : w.modeDid.dpiLight,
    notices: "",
  };
  const done = lines.flatMap(({ part, tone }) => (tone === "ok" && word[part] ? [word[part]] : [])).join(", ");
  const failed = lines.flatMap(({ part, tone, detail }) => (tone === "warn" ? [`${g.parts[part]}: ${detail}.`] : [])).join(" ");
  return done || failed ? { failed, done: w.sentence(done) } : null;
}
