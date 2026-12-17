import { useEffect, useState } from "react";
import { mergeInstall } from "@/lib/install-progress";
import { events, type InstallProgress, ipc, type TorrentRow } from "@/lib/tauri";
import { type DownloadSummary, isInstalling, summarizeDownloads } from "@/lib/torrent-summary";

export interface TorrentStatus extends DownloadSummary {
  /** The install running now. */
  install: InstallProgress | null;
  /** Rust has answered (or failed to): what is shown is not about to jump. */
  loaded: boolean;
}

/**
 * Live downloads and install for the tray widget. Its window is built on the
 * first click, so both are asked for once; from then on the events tell.
 */
export function useTorrentStatus(): TorrentStatus {
  const [rows, setRows] = useState<readonly TorrentRow[]>([]);
  const [install, setInstall] = useState<InstallProgress | null>(null);
  const [loaded, setLoaded] = useState({ rows: false, install: false });

  useEffect(() => {
    let gone = false;
    let off: (() => void) | undefined;
    const load = () => {
      ipc.torrents
        .list()
        .then((list) => {
          if (!gone) setRows(list);
        })
        .catch(() => {})
        .finally(() => {
          if (!gone) setLoaded((l) => (l.rows ? l : { ...l, rows: true }));
        });
    };
    // Hidden for a while, the page is still there: look again whenever the widget is shown.
    window.addEventListener("focus", load);
    void events
      .onTorrentProgress(({ rows }) => setRows(rows))
      .then((unlisten) => {
        if (gone) {
          unlisten();
          return;
        }
        off = unlisten;
        // Listening first: an unchanged list is not sent again.
        load();
      });
    return () => {
      gone = true;
      window.removeEventListener("focus", load);
      off?.();
    };
  }, []);

  useEffect(() => {
    let gone = false;
    let off: (() => void) | undefined;
    void events
      .onInstallProgress((next) => setInstall((before) => mergeInstall(before, next)))
      .then((unlisten) => {
        if (gone) {
          unlisten();
          return;
        }
        off = unlisten;
        // Listening first: no step of the install is missed in between.
        return ipc.torrents.installStatus().then((now) => {
          if (now && !gone) setInstall((before) => mergeInstall(before, now));
        });
      })
      .catch(() => {})
      .finally(() => {
        if (!gone) setLoaded((l) => ({ ...l, install: true }));
      });
    return () => {
      gone = true;
      off?.();
    };
  }, []);

  return { ...summarizeDownloads(rows), install: isInstalling(install) ? install : null, loaded: loaded.rows && loaded.install };
}
