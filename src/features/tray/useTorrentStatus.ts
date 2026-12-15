import { useEffect, useState } from "react";
import { events, ipc, type TorrentRow } from "@/lib/tauri";

/** What the tray widget shows of the downloads. */
export interface TorrentStatus {
  /** Downloading (or checking) right now. */
  active: number;
  /** Paused, not finished. */
  paused: number;
  /** The first running download, else the first paused one. */
  lead: TorrentRow | null;
  /** Combined download speed, bytes/s. */
  speed: number;
}

/** Downloads that still have something to fetch; finished, seeding and failed ones do not count. */
export function summarizeTorrents(rows: readonly TorrentRow[]): TorrentStatus {
  const running = rows.filter((r) => r.status === "downloading" || r.status === "checking");
  const paused = rows.filter((r) => r.status === "paused" && r.progressBytes < r.totalBytes);
  return {
    active: running.length,
    paused: paused.length,
    lead: running[0] ?? paused[0] ?? null,
    speed: running.reduce((sum, r) => sum + r.downloadSpeed, 0),
  };
}

/** Live downloads status for the tray widget (`vanta://torrent-progress`, and the list whenever it is shown). */
export function useTorrentStatus(): TorrentStatus {
  const [rows, setRows] = useState<readonly TorrentRow[]>([]);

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

  return summarizeTorrents(rows);
}
