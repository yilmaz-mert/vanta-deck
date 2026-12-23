/**
 * The one small window that asks for a SteamGridDB key, opened from the library's
 * suggestion, from a game's artwork and from Settings. Here only: who opened it and
 * whether the key page was opened (kept for the session: whoever closed the window to
 * look at the browser finds it where it was). The key itself never comes here.
 */
import { create } from "zustand";
import { fetchMissingArtwork } from "./library";

export type KeyReason = "covers" | "pick" | "settings" | "change";

interface CoverKeyState {
  /** `null`: closed. */
  reason: KeyReason | null;
  /** `pick`: goes on with what the key was needed for. */
  then: (() => void) | null;
  /** One opening of the window from the next: an answer may come after it was closed. */
  visit: number;
  pageOpened: boolean;
}

export const useCoverKey = create<CoverKeyState>()(() => ({ reason: null, then: null, visit: 0, pageOpened: false }));

export const openCoverKey = (reason: KeyReason, then: (() => void) | null = null): void =>
  useCoverKey.setState((s) => ({ reason, then, visit: s.visit + 1 }));

export const closeCoverKey = (): void => useCoverKey.setState({ reason: null, then: null });

/** Whether the window opened as `visit` is still on screen. */
export const stillOpen = (visit: number): boolean => {
  const now = useCoverKey.getState();
  return now.reason !== null && now.visit === visit;
};

/** Fills the gaps. The window that asked for it says what came of it, a notice once it is closed. */
export const fillCovers = (visit: number) => fetchMissingArtwork(true, () => stillOpen(visit));
