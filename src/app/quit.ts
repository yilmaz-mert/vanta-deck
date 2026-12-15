/**
 * The question before quitting (`vanta://quit-blocked`). The tray menu, the
 * tray widget and the palette only ask to quit; when that would cut something
 * short, Rust brings this window forward and asks here. Only `quitAnyway`
 * answers yes.
 */
import { create } from "zustand";
import { getT } from "@/i18n";
import { type BusyItem, errorMessage, events, ipc } from "@/lib/tauri";
import { notify } from "./notices";

interface QuitState {
  /** What quitting now would cut short; `null` = no question open. */
  items: BusyItem[] | null;
}

export const useQuit = create<QuitState>()(() => ({ items: null }));

let initialized = false;

/** Idempotent: follows the question. */
export function ensureQuitQuestion(): void {
  if (initialized) return;
  initialized = true;
  void events.onQuitBlocked((items) => useQuit.setState({ items }));
}

/** The app stays open. */
export function stay(): void {
  useQuit.setState({ items: null });
}

export async function quitAnyway(): Promise<void> {
  try {
    await ipc.confirmQuit();
  } catch (e) {
    stay();
    notify({ tone: "error", title: getT().shell.quit.failed, message: errorMessage(e) });
  }
}
