/**
 * Deep sleep (0.2.4): Rust closes `main` when it has been hidden in the tray
 * long enough or a game starts (`core::main_sleep`). It asks this page first
 * (`vanta://may-sleep`): the page says no while the user is in the middle of
 * something, otherwise it leaves its page, open game, notice history and the
 * launch arguments typed but not saved (a typed note is saved first).
 * Rust hands that, unread, to the next `main` as `window.__VANTA_WOKE__`,
 * which `wakeUp` puts back before the first render. What happened meanwhile
 * (or since a start in the tray, before there was a window) Rust kept
 * (`core::away_log`); `replayMissed` turns it into the notices the
 * page would have shown: errors as they are, the rest into the history,
 * unread, and one "while you were away" summary. Only the notices: the
 * stores load their own fresh state, an old event never overwrites it.
 *
 * Main window only: `wakeUp()` from `open-shell`, `ensureDeepSleep()` and `replayMissed()` from `MainShell`.
 */
import { getT } from "@/i18n";
import { type CompletedDownload, events, ipc, type MissedEvent } from "@/lib/tauri";
import { ruleNotice } from "./automation";
import { useCatalog } from "./catalog";
import { useClawdstageUpdate } from "./clawdstage-update";
import { backupNotice, linkedNotice, useCloud } from "./cloud";
import { saveNotes, useExtrasDrafts } from "./extras-drafts";
import { useGameMove } from "./game-move";
import { coversWaiting } from "./library";
import { ALL_NAV_ITEMS, type PageId } from "./navigation";
import { keepUnseen, type Notice, notify, restoreHistory, showSummary, summarize, useNotices } from "./notices";
import { quietLine } from "./play-quiet";
import { noteNotice, usePlayer } from "./player";
import { useQuit } from "./quit";
import { useFilmMove } from "./film-move";
import { useReadyMove } from "./ready-move";
import { useSleep } from "./sleep";
import { completedNotices, installEndNotice, setupKeptNotice, useTorrents } from "./torrents";
import { presenceNotices, useUninstall } from "./uninstall";
import { useUiStore } from "./ui-store";
import { leave, readWoke, type Woke } from "./woke";

declare global {
  interface Window {
    /** Set by Rust's init script on a `main` built after deep sleep; unchecked. */
    __VANTA_WOKE__?: unknown;
  }
}

const PAGES: readonly string[] = ALL_NAV_ITEMS.map((item) => item.id);

let woken = false;

/**
 * This page was loaded again (the error screen's "Yenile"): Rust's script hands over what
 * the sleeping window left once more, but it is old by now.
 */
const loadedAgain = (): boolean => performance.getEntriesByType("navigation").some((n) => n instanceof PerformanceNavigationTiming && n.type === "reload");

/** Once, before `MainShell` first renders: the page the sleeping window was on. */
export function wakeUp(): void {
  if (woken) return;
  woken = true;
  const woke = loadedAgain() ? null : readWoke(window.__VANTA_WOKE__, PAGES);
  delete window.__VANTA_WOKE__;
  if (!woke) return;
  const ui = useUiStore.getState();
  ui.navigate(woke.page as PageId);
  if (woke.page === "library" && woke.detailGameId !== null) ui.openGame(woke.detailGameId);
  if (woke.page === "media" && woke.detailTitleId !== null) ui.openTitle(woke.detailTitleId);
  restoreHistory(woke.history);
  useExtrasDrafts.setState({ drafts: woke.drafts });
}

/** The user is in the middle of something this page would lose. */
function busyHere(): boolean {
  if (document.querySelector('[role="dialog"], [role="alertdialog"]')) return true;
  const ui = useUiStore.getState();
  return (
    ui.settingsOpen ||
    ui.paletteOpen ||
    useSleep.getState().countdown !== null ||
    useTorrents.getState().confirm !== null ||
    useQuit.getState().items !== null ||
    useGameMove.getState().movingId !== null ||
    useReadyMove.getState().movingId !== null ||
    useFilmMove.getState().moving ||
    // The run with the key saved a moment ago starts from here, after the one going on.
    coversWaiting() ||
    // One after the other, from this page: the rest would never be added.
    useCatalog.getState().adding ||
    // The setup files of a deleted game go from here too, and its outcome is told here.
    useUninstall.getState().working !== null ||
    useUninstall.getState().wiping !== null ||
    // A film is on its way, or the player's one-time download: how that ends is told here.
    usePlayer.getState().opening !== null ||
    usePlayer.getState().installing ||
    // Whether the new ClawdStage works is told here.
    useClawdstageUpdate.getState().running ||
    // The user is at Google's page in the browser; the outcome is told here.
    useCloud.getState().connectBusy
  );
}

/** The notices the page would have shown for what it missed, oldest first. */
function noticesOf(missed: readonly MissedEvent[]): Omit<Notice, "id">[] {
  // A download list says what moved on since the one before it.
  let completed: CompletedDownload[] | null = null;
  return missed.flatMap((m): Omit<Notice, "id">[] => {
    switch (m.kind) {
      case "cloudSync":
        return [backupNotice(m.payload)].filter((n) => n !== null);
      case "cloudLinked":
        return [linkedNotice(m.payload)].filter((n) => n !== null);
      case "automationNotice":
        return [ruleNotice(m.payload)];
      case "libraryPresence":
        return presenceNotices(m.payload);
      case "torrentCompleted": {
        const notices = completedNotices(completed, m.payload, false);
        completed = m.payload.items;
        return notices;
      }
      case "installProgress":
        return [installEndNotice(m.payload), setupKeptNotice(m.payload)].filter((n) => n !== null);
      case "playerNote":
        return [noteNotice(m.payload)];
    }
  });
}

let replayed = false;

/** Once, after the listeners are up: what happened while there was no window (nothing after an ordinary start). */
export async function replayMissed(): Promise<void> {
  if (replayed) return;
  replayed = true;
  let missed: MissedEvent[];
  try {
    missed = await ipc.takeMissedEvents();
  } catch {
    return;
  }
  const quiet: Omit<Notice, "id">[] = [];
  for (const notice of noticesOf(missed)) {
    if (notice.tone === "error") notify(notice);
    else {
      keepUnseen(notice);
      quiet.push(notice);
    }
  }
  if (quiet.length === 0) return;
  const t = getT().shell.quiet;
  showSummary({
    tone: "info",
    title: t.away,
    lines: summarize(quiet).map(quietLine),
    action: { label: t.seeAll, run: () => useNotices.getState().askHistory() },
  });
}

/** What this page leaves; `null`: it stays. */
async function whatIsLeft(): Promise<Woke | null> {
  if (busyHere()) return null;
  // One that cannot be saved goes along as a draft.
  await saveNotes();
  if (busyHere()) return null;
  const ui = useUiStore.getState();
  return leave(ui, useNotices.getState().history, useExtrasDrafts.getState().drafts);
}

let listening = false;

/** Idempotent: answers Rust's question. */
export function ensureDeepSleep(): void {
  if (listening) return;
  listening = true;
  void events.onMaySleep(() => {
    whatIsLeft()
      .then(ipc.mainSleepAnswer)
      .catch(() => {
        // Too late or too big: the window simply stays.
      });
  });
}
