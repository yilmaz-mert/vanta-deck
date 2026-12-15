import { useEffect, useState } from "react";
import { mergeInstall } from "@/lib/install-progress";
import { events, type InstallProgress, ipc, type TorrentRow } from "@/lib/tauri";
import { type DownloadSummary, isInstalling, summarizeDownloads } from "@/lib/torrent-summary";

export interface TorrentStatus extends DownloadSummary {
  /** The install running now. */
  install: InstallProgress | null;
}

/**
 * Live downloads and install for the tray widget. The widget may not ask for
 * the install (`torrent_install_status` is for `main` only); its webview
 * lives from the start of the app, so the events alone tell everything.
 */
export function useTorrentStatus(): TorrentStatus {
  const [rows, setRows] = useState<readonly TorrentRow[]>([]);
  const [install, setInstall] = useState<InstallProgress | null>(null);

  useEffect(() => {
    let gone = false;
    let off: (() => void) | undefined;
    const load = () => {
      ipc.torrents
        .list()
        .then((list) => {
          if (!gone) setRows(list);
        })
        .catch(() => {});
    };
    // The webview stays alive while hidden: look again whenever the widget is shown.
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
        if (gone) unlisten();
        else off = unlisten;
      });
    return () => {
      gone = true;
      off?.();
    };
  }, []);

  return { ...summarizeDownloads(rows), install: isInstalling(install) ? install : null };
}
