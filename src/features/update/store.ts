/**
 * Where an update stands, for the title bar and Settings (main window only).
 * `startUpdates()` once at the window root; Rust announces every change.
 */
import { create } from "zustand";
import { notify } from "@/app/notices";
import { getT } from "@/i18n";
import { errorMessage, events, ipc, type UpdateStatus } from "@/lib/tauri";

export const useUpdate = create<{ status: UpdateStatus | null }>()(() => ({ status: null }));

const take = (status: UpdateStatus) => useUpdate.setState({ status });

let started = false;

export function startUpdates(): void {
  if (started) return;
  started = true;
  void events.onUpdateStatus(take);
  ipc.updateStatus().then(
    // An announcement that came first is newer.
    (status) => useUpdate.getState().status === null && take(status),
    (err: unknown) => console.error("update status: read failed", err),
  );
}

export async function checkForUpdate(): Promise<void> {
  try {
    take(await ipc.updateCheck());
  } catch (err) {
    notify({ tone: "error", title: getT().settings.update.checkFailed, message: errorMessage(err) });
  }
}

/** Downloads, then installs unless something would be cut short; the app ends when it installs. */
export async function installUpdate(): Promise<void> {
  try {
    take(await ipc.updateInstall());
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
