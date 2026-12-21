/**
 * Quiet while playing (Step 16.15): while any game runs, background notices
 * wait (`holdNotices`); when the last one closes, what waited comes back as
 * one "while you played" summary of at most three points. Errors are never
 * held. Main window only: `ensurePlayQuiet()` from `MainShell`.
 *
 * Game mode (Step 16.16) holds them the same way while it is on, with or
 * without a game; the summary then covers the whole spell.
 *
 * Which games run comes from `useLibrary.running` (fed by `vanta://game-status`
 * and `running_games`), so a game already running at start-up counts too.
 */
import { getT } from "@/i18n";
import { ensureGameMode, useGameMode } from "./game-mode";
import { shouldHold } from "./game-mode-view";
import { formatPlaytime, useLibrary } from "./library";
import { type HeldGroup, holdNotices, releaseNotices, showSummary, summarize, useNotices } from "./notices";

let started = false;
/** Games seen running in this quiet spell, and when the first one started (epoch s). */
let session: { ids: Set<string>; since: number } | null = null;

export function ensurePlayQuiet(): void {
  if (started) return;
  started = true;
  ensureGameMode();
  const look = () => watch(useLibrary.getState().running, useGameMode.getState().view);
  look();
  useLibrary.subscribe((s, before) => {
    if (s.running !== before.running) look();
  });
  useGameMode.subscribe((s, before) => {
    if (s.view?.on !== before.view?.on) look();
  });
}

function watch(running: Record<string, number>, gameMode: { on: boolean; since: number | null } | null): void {
  const ids = Object.keys(running);
  const modeOn = gameMode?.on === true;
  if (shouldHold(ids.length, modeOn)) {
    if (!session) {
      session = { ids: new Set(), since: Number.POSITIVE_INFINITY };
      holdNotices();
    }
    for (const id of ids) {
      session.ids.add(id);
      session.since = Math.min(session.since, running[id] ?? session.since);
    }
    if (modeOn && gameMode.since !== null) session.since = Math.min(session.since, gameMode.since);
    return;
  }
  if (!session) return;
  const ended = session;
  session = null;
  const held = releaseNotices();
  if (held.length === 0) return;
  const t = getT().shell.quiet;
  const games = useLibrary.getState().games;
  const titles = [...ended.ids].map((id) => games.find((g) => g.id === id)?.title).filter((x): x is string => Boolean(x));
  const secs = Number.isFinite(ended.since) ? Math.max(0, Math.floor(Date.now() / 1000) - ended.since) : 0;
  showSummary({
    tone: "info",
    title: t.title,
    message: titles.length > 0 ? titles.join(", ") : undefined,
    aside: formatPlaytime(secs) ?? undefined,
    lines: summarize(held).map(quietLine),
    action: { label: t.seeAll, run: () => useNotices.getState().askHistory() },
  });
}

/** One point of a summary (also deep sleep's "while you were away"). */
export function quietLine(group: HeldGroup): string {
  const t = getT().shell.quiet;
  const names = group.subjects.join(", ");
  switch (group.kind) {
    case "download":
      return t.download(group.count, names);
    case "install":
      return t.install(group.count, names);
    case "backup":
      return t.backup(group.count, names);
    case "rule":
      return t.rule(group.count, names);
    case "other":
      return t.other(group.count);
  }
}
