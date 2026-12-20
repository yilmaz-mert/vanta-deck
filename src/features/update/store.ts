/**
 * Where an update stands, for the title bar and Settings (main window only).
 * `startUpdates()` once at the window root; Rust announces every change.
 */
import { create } from "zustand";
import { notify } from "@/app/notices";
import { getT } from "@/i18n";
import { errorMessage, events, ipc, type UpdateStatus } from "@/lib/tauri";

export const useUpdate = create<{
  status: UpdateStatus | null;
  /** The question before the app closes for the update is open. */
  asking: boolean;
}>()(() => ({ status: null, asking: false }));

const take = (status: UpdateStatus) => useUpdate.setState({ status });

let started = false;

export function startUpdates(): void {
  if (started) return;
  started = true;
  void events.onUpdateStatus(take);
  // The user clicked the Windows notification (the app was in the tray).
  void events.onUpdateAsk(() => void askUpdate());
  ipc.updateStatus().then(
    (status) => {
      sayIfUpdated(status.current);
      // An announcement that came first is newer.
      if (useUpdate.getState().status === null) take(status);
    },
    (err: unknown) => console.error("update status: read failed", err),
  );
}

/** The version this window last ran as; a different one means an update (or a new install over it) went in. */
const LAST_VERSION = "vanta.lastVersion";

function sayIfUpdated(current: string): void {
  let before: string | null;
  try {
    before = localStorage.getItem(LAST_VERSION);
    localStorage.setItem(LAST_VERSION, current);
  } catch {
    return;
  }
  if (before === null || before === current) return;
  const t = getT().shell.update;
  notify({ tone: "success", title: t.updatedTitle(current), message: t.updatedMessage, action: { label: t.ask.notes, run: openUpdateNotes } });
}

export async function checkForUpdate(): Promise<void> {
  try {
    take(await ipc.updateCheck());
  } catch (err) {
    notify({ tone: "error", title: getT().settings.update.checkFailed, message: errorMessage(err) });
  }
}

/**
 * Downloads if need be, then asks in the middle of the window: the app is
 * about to close, and this is what that would cut short (asked anew each
 * time, so the list is today's). Nothing installs without `confirmUpdate`.
 */
export async function askUpdate(): Promise<void> {
  try {
    const status = await ipc.updateInstall(false);
    take(status);
    if (status.phase.state === "ready") useUpdate.setState({ asking: true });
  } catch (err) {
    notify({ tone: "error", title: getT().shell.update.failed, message: errorMessage(err) });
  }
}

export function closeUpdateQuestion(): void {
  useUpdate.setState({ asking: false });
}

/** The user's yes: the app closes and the installer runs. */
export async function confirmUpdate(): Promise<void> {
  closeUpdateQuestion();
  try {
    take(await ipc.updateInstall(true));
  } catch (err) {
    notify({ tone: "error", title: getT().shell.update.failed, message: errorMessage(err) });
  }
}

export async function setAutoCheck(on: boolean): Promise<void> {
  try {
    take(await ipc.updateSetAutoCheck(on));
  } catch (err) {
    notify({ tone: "error", title: getT().settings.update.autoFailed, message: errorMessage(err) });
  }
}

export function openUpdateNotes(): void {
  ipc.updateOpenNotes().catch((err: unknown) => notify({ tone: "error", title: getT().settings.update.notesFailed, message: errorMessage(err) }));
}
