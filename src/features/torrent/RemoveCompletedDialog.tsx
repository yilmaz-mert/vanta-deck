import { useLibrary } from "@/app/library";
import { notify } from "@/app/notices";
import { formatSize, useTorrents } from "@/app/torrents";
import { getT, useT } from "@/i18n";
import { Rich } from "@/i18n/rich";
import { type CompletedDownload, errorMessage, ipc } from "@/lib/tauri";
import { gameIn, holdsLibraryGame, sharesFolder } from "./library-game";
import { RemoveFilesDialog } from "./RemoveFilesDialog";

/** Its downloaded files are not on the disk any more (deleted after a verified install, or the folder is gone). */
const filesGone = (item: CompletedDownload) => !item.inPlace && (item.setupWiped || !item.present);

/**
 * Forgets a finished download, with or without its files. `setupFiles`: only
 * the files are the question, so it stays while its game is not in the library.
 */
async function removeCompleted(item: CompletedDownload, deleteFiles: boolean, setupFiles: boolean): Promise<boolean> {
  const c = getT().torrent.completed;
  try {
    const freed = setupFiles && deleteFiles ? (await ipc.torrents.deleteSetup(item.id)).freed : await ipc.torrents.removeCompleted(item.id, deleteFiles);
    notify({ tone: "success", title: deleteFiles ? c.deleted(formatSize(freed)) : filesGone(item) ? c.removed : c.removedKept, message: item.name });
    return true;
  } catch (e) {
    notify({ tone: "error", title: c.removeFailed, message: errorMessage(e) });
    return false;
  }
}

/**
 * Takes a finished download off the list; its files go too when the box is
 * ticked, and never while the library plays a game from them or another
 * download uses the folder. `setupFiles`:
 * asked about the files of an installed game, so deleting them is the question.
 * `null` = closed.
 */
export function RemoveCompletedDialog({ item, setupFiles = false, onClose }: { item: CompletedDownload | null; setupFiles?: boolean; onClose: () => void }) {
  const { completed: t, install: i } = useT().torrent;
  // The list may be older than the library: a game added since counts too.
  const scanned = useLibrary((s) => item !== null && !item.packed && (item.kind === "ready" || item.kind === "unknown") && holdsLibraryGame(s.games, item.folder));
  const target = item?.installed?.folder ?? null;
  const kept = useLibrary((s) => setupFiles && item !== null && target !== null && s.load === "ready" && gameIn(s.games, target, item.suggestedName) === null);
  const played = scanned || item?.holdsGame === true;
  const shared = useTorrents((s) => item !== null && sharesFolder(item.folder, s.rows ?? [], s.completed ?? []));
  // No box to tick, no "N files will go", and no question about files.
  const listOnly = item === null || item.inPlace || filesGone(item) || played || shared;
  return (
    <RemoveFilesDialog
      subject={
        item && {
          name: item.name,
          title: setupFiles && !listOnly ? t.setupDeleteTitle : t.removeTitle,
          note: item.inPlace ? t.inPlaceRemove : filesGone(item) ? t.goneRemove : played ? t.playedRemove : t.sharedRemove,
          ...(setupFiles ? { deleteLabel: t.setupDeleteYes } : {}),
          warning: listOnly ? null : (
            <Rich
              text={kept ? i.cleanBodyKept : setupFiles ? t.setupDeleteBody(item.fileCount) : t.deleteBody}
              values={{
                files: <span className="tabular-nums">{item.fileCount}</span>,
                size: <span className="numeric">{formatSize(item.totalBytes)}</span>,
                target: <span className="numeric">{target}</span>,
              }}
            />
          ),
          remove: (deleteFiles) => removeCompleted(item, deleteFiles, setupFiles),
        }
      }
      onClose={onClose}
    />
  );
}
