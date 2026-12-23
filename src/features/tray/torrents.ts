import { create } from "zustand";
import { mergeInstall } from "@/lib/install-progress";
import { events, type InstallProgress, ipc, type TorrentRow } from "@/lib/tauri";

interface TrayTorrents {
  rows: readonly TorrentRow[];
  install: InstallProgress | null;
  /** Rust has answered (or failed to): what is shown is not about to jump. */
  loaded: boolean;
}

/** Live downloads and install for the tray panel. Read with selectors. */
export const useTorrents = create<TrayTorrents>()(() => ({ rows: [], install: null, loaded: false }));

const tookInstall = (next: InstallProgress) => useTorrents.setState((s) => ({ install: mergeInstall(s.install, next) }));

/** Asks for both again: the hidden page may have slept through an event. */
export async function loadTorrents(): Promise<void> {
  await Promise.allSettled([
    ipc.torrents.list().then((rows) => useTorrents.setState({ rows })),
    ipc.torrents.installStatus().then((now) => {
      if (now) tookInstall(now);
    }),
  ]);
  useTorrents.setState({ loaded: true });
}

let started = false;

/** Idempotent. Listening first: an unchanged list is not sent again, and no step of an install is missed in between. */
export function ensureTorrents(): void {
  if (started) return;
  started = true;
  void Promise.allSettled([events.onTorrentProgress(({ rows }) => useTorrents.setState({ rows })), events.onInstallProgress(tookInstall)]).then(loadTorrents);
}
