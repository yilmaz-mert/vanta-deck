/**
 * Game mode (Step 16.16), as every window sees it: the main window (title bar
 * chip, Settings, palette, quiet notices) and the tray panel (its switch).
 * Asked when the window opens (`ensureGameMode`) and again by the tray each
 * time it is shown, then followed through `vanta://game-mode`. Read with selectors.
 *
 * Switching it raises no notice: a failed part shows as an amber dot and a
 * history line. Only a command that fails outright says so.
 */
import { create } from "zustand";
import { getT } from "@/i18n";
import { errorMessage, events, type GameModeSettings, type GameModeView, ipc } from "@/lib/tauri";
import { notify } from "./notices";

interface GameModeStore {
  /** `null` until read. */
  view: GameModeView | null;
  /** Asked at least once (answered or failed): the tray widget may show. */
  read: boolean;
  /** A switch is under way: the control waits for it. */
  switching: boolean;
}

export const useGameMode = create<GameModeStore>()(() => ({ view: null, read: false, switching: false }));

/** Counts answers: one asked for before another arrived is older than it. */
let answers = 0;

function accept(view: GameModeView): void {
  answers++;
  useGameMode.setState({ view, read: true });
}

export async function loadGameMode(): Promise<void> {
  const before = answers;
  try {
    const view = await ipc.automation.gameMode();
    if (before === answers) accept(view);
  } catch (e) {
    console.error("game mode state failed", e);
    useGameMode.setState({ read: true });
  }
}

let started = false;

/** Idempotent: reads the state and follows Rust's event. */
export function ensureGameMode(): void {
  if (started) return;
  started = true;
  void loadGameMode();
  void events.onGameMode(accept);
}

export async function setGameMode(on: boolean): Promise<void> {
  if (useGameMode.getState().switching) return;
  useGameMode.setState({ switching: true });
  try {
    accept(await ipc.automation.setGameMode(on));
  } catch (e) {
    notify({ tone: "error", title: getT().gameMode.failed, message: errorMessage(e) });
  } finally {
    useGameMode.setState({ switching: false });
  }
}

/** Optimistic: the control moves at once, Rust's answer confirms it. */
export async function saveGameMode(patch: Partial<GameModeSettings>): Promise<void> {
  const view = useGameMode.getState().view;
  if (!view) return;
  const settings = { ...view.settings, ...patch };
  accept({ ...view, settings });
  try {
    accept(await ipc.automation.saveGameMode(settings));
  } catch (e) {
    notify({ tone: "error", title: getT().gameMode.saveFailed, message: errorMessage(e) });
    void loadGameMode();
  }
}
