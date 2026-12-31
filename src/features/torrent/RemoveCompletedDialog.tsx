import { useLibrary } from "@/app/library";
import { notify } from "@/app/notices";
import { formatSize, useTorrents } from "@/app/torrents";
import { GameCover } from "@/components/game/GameCover";
import { getT, useT } from "@/i18n";
import { type CompletedDownload, errorMessage, ipc, type PayloadKind } from "@/lib/tauri";
import { gameIn, holdsLibraryGame, sharesFolder } from "./library-game";
import { RemoveFilesDialog } from "./RemoveFilesDialog";

/** What may itself be a game that is played (`LibraryGames::live_in` in Rust); in a film's folder a game is the user's. */
const MAY_BE_PLAYED: Record<PayloadKind, boolean> = { ready: true, unknown: true, video: true, disc: true, repack: false, installer: false, archive: false };

/** Its downloaded files are not on the disk any more (deleted after a verified install, or the folder is gone). */
const filesGone = (item: CompletedDownload) => !item.inPlace && (item.setupWiped || !item.present);

/**
 * Forgets a finished download, with or without its files. The setup files of
 * an installed game (`setup`) go alone while that game is not in the library:
 * the row is then the only trace of it.
 */
async function removeCompleted(item: CompletedDownload, deleteFiles: boolean, setup: boolean): Promise<boolean> {
  const r = getT().remove;
  try {
    const freed = setup && deleteFiles ? (await ipc.torrents.deleteSetup(item.id)).freed : await ipc.torrents.removeCompleted(item.id, deleteFiles);
    if (deleteFiles) notify({ tone: "success", title: setup ? r.setupsDone : r.download.done, message: r.freed(formatSize(freed)) });
    else notify({ tone: "success", title: r.list.done(item.suggestedName), message: filesGone(item) ? undefined : r.list.doneNote });
    return true;
  } catch (e) {
    notify({ tone: "error", title: !deleteFiles ? r.list.failed : setup ? r.setupsFailed : r.download.failed, message: errorMessage(e) });
    return false;
  }
}

/**
 * Deletes a finished download; never its files while the library plays a game
 * from them or another download uses the folder. Of an installed game the
 * setup files are the question itself. `canKeep`: with the quiet way to forget
 * only the row (the Downloads list; the maintenance page is about freeing
 * space). `null` = closed.
 */
export function RemoveCompletedDialog({ item, canKeep = false, onClose }: { item: CompletedDownload | null; canKeep?: boolean; onClose: () => void }) {
  const { completed: t } = useT().torrent;
  const r = useT().remove.setupDialog;
  // The list may be older than the library: a game added since counts too.
  const scanned = useLibrary((s) => item !== null && !item.packed && MAY_BE_PLAYED[item.kind] && holdsLibraryGame(s.games, item.folder));
  const target = item?.installed?.folder ?? null;
  const game = useLibrary((s) => (item !== null && target !== null ? gameIn(s.games, target, item.suggestedName) : null));
  const read = useLibrary((s) => s.load === "ready");
  const shared = useTorrents((s) => item !== null && sharesFolder(item.folder, s.rows ?? [], s.completed ?? []));
  if (item === null) return <RemoveFilesDialog subject={null} onClose={onClose} />;

  const played = scanned || item.holdsGame;
  // No box to tick, no size that will go, and no question about files.
  const listOnly = item.inPlace || filesGone(item) || played || shared;
  const setup = item.installed !== null && !listOnly;
  return (
    <RemoveFilesDialog
      subject={{
        name: game?.title ?? item.name,
        art: game ? <GameCover game={game} eager className="w-14 shrink-0 rounded-lg border border-card-border" /> : undefined,
        files: listOnly ? null : { bytes: item.totalBytes, path: item.folder, open: () => void ipc.torrents.openCompletedFolder(item.id).catch((e: unknown) => notify({ tone: "error", title: getT().torrent.notices.folderOpenFailed, message: errorMessage(e) })) },
        note: !listOnly ? (read && game === null ? r.keptRow : r.kept) : item.inPlace ? t.inPlaceRemove : filesGone(item) ? t.goneRemove : played ? t.playedRemove : t.sharedRemove,
        setup,
        canKeep,
        remove: (deleteFiles) => removeCompleted(item, deleteFiles, setup),
      }}
      onClose={onClose}
    />
  );
}
