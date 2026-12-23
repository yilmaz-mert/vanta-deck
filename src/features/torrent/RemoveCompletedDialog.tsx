import { notify } from "@/app/notices";
import { formatSize } from "@/app/torrents";
import { getT, useT } from "@/i18n";
import { Rich } from "@/i18n/rich";
import { type CompletedDownload, errorMessage, ipc } from "@/lib/tauri";
import { RemoveFilesDialog } from "./RemoveFilesDialog";

/** Its downloaded files are not on the disk any more (deleted after a verified install, or the folder is gone). */
const filesGone = (item: CompletedDownload) => !item.inPlace && (item.setupWiped || !item.present);

/** Forgets a finished download, with or without its files. */
async function removeCompleted(item: CompletedDownload, deleteFiles: boolean): Promise<boolean> {
  const c = getT().torrent.completed;
  try {
    const freed = await ipc.torrents.removeCompleted(item.id, deleteFiles);
    notify({ tone: "success", title: deleteFiles ? c.deleted(formatSize(freed)) : filesGone(item) ? c.removed : c.removedKept, message: item.name });
    return true;
  } catch (e) {
    notify({ tone: "error", title: c.removeFailed, message: errorMessage(e) });
    return false;
  }
}

/** Takes a finished download off the list; its files go too when the box is ticked. `null` = closed. */
export function RemoveCompletedDialog({ item, onClose }: { item: CompletedDownload | null; onClose: () => void }) {
  const t = useT().torrent.completed;
  return (
    <RemoveFilesDialog
      subject={
        item && {
          name: item.name,
          title: t.removeTitle,
          note: item.inPlace ? t.inPlaceRemove : t.goneRemove,
          // Nothing to delete: no box to tick, no "N files will go".
          warning: item.inPlace || filesGone(item) ? null : (
            <Rich
              text={t.deleteBody}
              values={{
                files: <span className="tabular-nums">{item.fileCount}</span>,
                size: <span className="numeric">{formatSize(item.totalBytes)}</span>,
              }}
            />
          ),
          remove: (deleteFiles) => removeCompleted(item, deleteFiles),
        }
      }
      onClose={onClose}
    />
  );
}
