/**
 * Quiet while playing (Step 16.15): while any game runs, background notices
 * wait (`holdNotices`); when the last one closes, what waited comes back as
 * one "while you played" summary of at most three points. Errors are never
 * held. Main window only: `ensurePlayQuiet()` from `MainShell`.
 *
 * Which games run comes from `useLibrary.running` (fed by `vanta://game-status`
 * and `running_games`), so a game already running at start-up counts too.
 */
import { getT } from "@/i18n";
import { formatPlaytime, useLibrary } from "./library";
import { type HeldGroup, holdNotices, releaseNotices, showSummary, summarize, useNotices } from "./notices";

let started = false;
/** Games seen running in this quiet spell, and when the first one started (epoch s). */
let session: { ids: Set<string>; since: number } | null = null;

export function ensurePlayQuiet(): void {
  if (started) return;
  started = true;
  watch(useLibrary.getState().running);
  useLibrary.subscribe((s, before) => {
    if (s.running !== before.running) watch(s.running);
  });
}

function watch(running: Record<string, number>): void {
  const ids = Object.keys(running);
  if (ids.length > 0) {
    if (!session) {
      session = { ids: new Set(), since: Number.POSITIVE_INFINITY };
      holdNotices();
    }
    for (const id of ids) {
      session.ids.add(id);
      session.since = Math.min(session.since, running[id] ?? session.since);
    }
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
    lines: summarize(held).map(line),
    action: { label: t.seeAll, run: () => useNotices.getState().askHistory() },
  });
}

function line(group: HeldGroup): string {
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
