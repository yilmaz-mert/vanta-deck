/**
 * Deep sleep (0.2.4): Rust closes `main` when it has been hidden in the tray
 * long enough or a game starts (`core::main_sleep`). It asks this page first
 * (`vanta://may-sleep`): the page says no while the user is in the middle of
 * something, otherwise it leaves its page, open game and notice history.
 * Rust hands that, unread, to the next `main` as `window.__VANTA_WOKE__`,
 * which `wakeUp` puts back before the first render.
 *
 * Main window only: `wakeUp()` and `ensureDeepSleep()` from `MainShell`.
 */
import { ipc, events } from "@/lib/tauri";
import { useGameMove } from "./game-move";
import { ALL_NAV_ITEMS, type PageId } from "./navigation";
import { restoreHistory, useNotices } from "./notices";
import { useQuit } from "./quit";
import { useReadyMove } from "./ready-move";
import { useSleep } from "./sleep";
import { useTorrents } from "./torrents";
import { useUiStore } from "./ui-store";
import { leave, readWoke } from "./woke";

declare global {
  interface Window {
    /** Set by Rust's init script on a `main` built after deep sleep; unchecked. */
    __VANTA_WOKE__?: unknown;
  }
}

const PAGES: readonly string[] = ALL_NAV_ITEMS.map((item) => item.id);

let woken = false;

/** Once, before `MainShell` first renders: the page the sleeping window was on. */
export function wakeUp(): void {
  if (woken) return;
  woken = true;
  const woke = readWoke(window.__VANTA_WOKE__, PAGES);
  delete window.__VANTA_WOKE__;
  if (!woke) return;
  const ui = useUiStore.getState();
  ui.navigate(woke.page as PageId);
  if (woke.page === "library" && woke.detailGameId !== null) ui.openGame(woke.detailGameId);
  restoreHistory(woke.history);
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
    useReadyMove.getState().movingId !== null
  );
}

let listening = false;

/** Idempotent: answers Rust's question. */
export function ensureDeepSleep(): void {
  if (listening) return;
  listening = true;
  void events.onMaySleep(() => {
    const ui = useUiStore.getState();
    const leaves = busyHere() ? null : leave(ui.page, ui.detailGameId, useNotices.getState().history);
    ipc.mainSleepAnswer(leaves).catch(() => {
      // Too late or too big: the window simply stays.
    });
  });
}
