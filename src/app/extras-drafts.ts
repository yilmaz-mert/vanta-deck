/**
 * The unsaved launch arguments and notes of every game (main window). They
 * outlive the game's page, and deep sleep takes them along (`deep-sleep.ts`).
 *
 * A note saves itself (`saveNote`) when its field or its page is left and
 * before the window sleeps. Launch arguments wait for the form's button
 * (`saveDraft`): Rust may refuse them. A failed save keeps the text.
 */
import { create } from "zustand";
import { getT } from "@/i18n";
import { ipc } from "@/lib/tauri";
import { afterSave, type ExtrasDraft, type ExtrasDrafts, NO_DRAFT, unsaved, withDraft } from "./extras-draft";
import { mutateGame, useLibrary } from "./library";

export const useExtrasDrafts = create<{ drafts: ExtrasDrafts }>()(() => ({ drafts: {} }));

const draftOf = (gameId: string): ExtrasDraft => useExtrasDrafts.getState().drafts[gameId] ?? NO_DRAFT;

function setDraft(gameId: string, draft: ExtrasDraft): void {
  useExtrasDrafts.setState((s) => ({ drafts: withDraft(s.drafts, gameId, draft) }));
}

export function editDraft(gameId: string, change: Partial<ExtrasDraft>): void {
  setDraft(gameId, { ...draftOf(gameId), ...change });
}

/** The game left the library. */
export function forgetDraft(gameId: string): void {
  setDraft(gameId, NO_DRAFT);
}

let turn: Promise<unknown> = Promise.resolve();

/** One save at a time, each with the text as it is then: an older text never lands last. */
function inTurn<T>(save: () => Promise<T>): Promise<T> {
  const mine = turn.then(save);
  turn = mine.catch(() => {});
  return mine;
}

/** Stores a changed note, never the launch arguments. `true`: a new text was stored. */
export function saveNote(gameId: string): Promise<boolean> {
  return inTurn(async () => {
    const game = useLibrary.getState().games.find((g) => g.id === gameId);
    if (!game) return false;
    setDraft(gameId, unsaved(draftOf(gameId), game));
    const { notes } = draftOf(gameId);
    if (notes === null) return false;
    const saved = await mutateGame(getT().library.launch.noteFailed(game.title), () => ipc.library.updateExtras(gameId, null, notes));
    if (!saved) return false;
    setDraft(gameId, afterSave(draftOf(gameId), { launchArgs: null, notes }));
    return true;
  });
}

/** Every changed note, before the window sleeps. */
export async function saveNotes(): Promise<void> {
  await Promise.all(Object.keys(useExtrasDrafts.getState().drafts).map(saveNote));
}

/** Stores all that was typed for this game; throws when Rust refuses it. */
export function saveDraft(gameId: string): Promise<void> {
  return inTurn(async () => {
    const sent = draftOf(gameId);
    if (sent.launchArgs === null && sent.notes === null) return;
    useLibrary.getState().upsert(await ipc.library.updateExtras(gameId, sent.launchArgs, sent.notes));
    setDraft(gameId, afterSave(draftOf(gameId), sent));
  });
}
