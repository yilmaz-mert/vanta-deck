/**
 * Films and series as Rust lists them, for the page, a title's own page and
 * the palette. Rust only says that something changed; who shows it asks again.
 */
import { useEffect, useState } from "react";
import { create } from "zustand";
import { getT } from "@/i18n";
import { errorMessage, events, IpcCallError, ipc, type TitleCard, type TitlePage } from "@/lib/tauri";
import { everyWhileVisible } from "@/lib/visible-interval";
import { notify } from "./notices";
import { usePlayer, watch } from "./player";
import { useUiStore } from "./ui-store";

interface MediaStore {
  /** `null`: not asked yet. */
  titles: TitleCard[] | null;
  /** The downloads were read: before that a film may be missing. */
  ready: boolean;
  failure: string | null;
  /** Bumps with every change Rust tells. */
  revision: number;
}

export const useMedia = create<MediaStore>()(() => ({ titles: null, ready: false, failure: null, revision: 0 }));

let asked = 0;
export async function readTitles(): Promise<void> {
  const mine = ++asked;
  try {
    const { titles, ready } = await ipc.media.list();
    if (mine === asked) useMedia.setState({ titles, ready, failure: null });
  } catch (e) {
    // A list that was read stays when it cannot be read again.
    if (mine === asked) useMedia.setState({ failure: errorMessage(e) });
  }
}

/** What somebody just said is shown at once, before Rust tells. */
function refresh(): void {
  useMedia.setState((s) => ({ revision: s.revision + 1 }));
  void readTitles();
}

let initialized = false;

/** Idempotent. */
export function ensureMedia(): void {
  if (initialized) return;
  initialized = true;
  void events
    .onMediaChanged(refresh)
    .then(readTitles);
  // Where one stands in a film changes when the player says something.
  usePlayer.subscribe((now, before) => {
    if (now.revision !== before.revision) refresh();
  });
}

/** The last page per title, for this session: opened again it is there at once, and the cover that flies to it has its place. */
const lastPages = new Map<string, TitlePage>();

interface Shown {
  page: TitlePage | null;
  /** It is not in the list any more. */
  gone: boolean;
  /** It could not be read, and there is none from before. */
  failure: string | null;
}

export function useTitle(id: string): Shown & { again: () => void } {
  const revision = useMedia((s) => s.revision);
  const [shown, setShown] = useState<Shown & { id: string }>(() => ({ id, page: lastPages.get(id) ?? null, gone: false, failure: null }));
  const [tries, setTries] = useState(0);
  useEffect(() => {
    let left = false;
    ipc.media.title(id).then(
      (page) => {
        lastPages.set(id, page);
        if (!left) setShown({ id, page, gone: false, failure: null });
      },
      (e: unknown) => {
        const gone = e instanceof IpcCallError && e.kind === "notFound";
        if (gone) lastPages.delete(id);
        // Nothing but a title that went takes a page away that was read.
        if (!left) setShown({ id, page: lastPages.get(id) ?? null, gone, failure: gone ? null : errorMessage(e) });
      },
    );
    return () => {
      left = true;
    };
  }, [id, revision, tries]);
  const again = () => setTries((n) => n + 1);
  return shown.id === id ? { ...shown, again } : { page: lastPages.get(id) ?? null, gone: false, failure: null, again };
}

/** Opens what is next of it. */
export function watchTitle({ upNext }: Pick<TitleCard, "upNext">): void {
  if (upNext !== null) void watch({ download: { kind: "hash", id: upNext.pack }, id: upNext.fileId });
}

export async function revealFile(fileId: string): Promise<void> {
  try {
    await ipc.media.reveal(fileId);
  } catch (e) {
    notify({ tone: "error", title: getT().media.notices.revealFailed, message: errorMessage(e) });
  }
}

/** Runs a correction and goes to what the title is now; `false`: it was not made, and that was said. */
export async function correct(change: () => Promise<string>): Promise<boolean> {
  try {
    const id = await change();
    refresh();
    const ui = useUiStore.getState();
    if (ui.detailTitleId !== null && ui.detailTitleId !== id) ui.openTitle(id);
    return true;
  } catch (e) {
    notify({ tone: "error", title: getT().media.notices.fixFailed, message: errorMessage(e) });
    return false;
  }
}

/** "I have seen this", or not yet. The lists of the Downloads page show it too. */
export async function markWatched(files: string[], watched: boolean): Promise<void> {
  try {
    await ipc.media.mark(files, watched);
    usePlayer.setState((s) => ({ revision: s.revision + 1 }));
  } catch (e) {
    notify({ tone: "error", title: getT().media.notices.fixFailed, message: errorMessage(e) });
  }
}

/** The time of day, new with every minute, only while the window is seen. */
export function useMinute(): number {
  const [now, setNow] = useState(() => Date.now());
  useEffect(() => everyWhileVisible(() => setNow(Date.now()), 30_000), []);
  return now;
}
