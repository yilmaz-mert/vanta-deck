/**
 * Is something running that the user may have turned away from: a game, a
 * download, an install, a backup or a restore. The logo's dot breathes then.
 */
import { isActivePhase } from "@/lib/cloud-sync";
import { isInstalling } from "@/lib/torrent-summary";
import { useCloud } from "./cloud";
import { useLibrary } from "./library";
import { useDownloadSummary, useTorrents } from "./torrents";

export function useAtWork(): boolean {
  const playing = useLibrary((s) => Object.keys(s.running).length > 0);
  const downloading = useDownloadSummary().active > 0;
  const installing = useTorrents((s) => isInstalling(s.install));
  const syncing = useCloud((s) => Object.values(s.jobs).some((job) => isActivePhase(job.phase)));
  return playing || downloading || installing || syncing;
}
