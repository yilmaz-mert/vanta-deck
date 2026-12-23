/** Starting an install from the window, and downloading a damaged one once more. */
import { notify } from "@/app/notices";
import { formatSize, receiveInstall, useTorrents } from "@/app/torrents";
import { useUiStore } from "@/app/ui-store";
import { getT } from "@/i18n";
import { type CompletedDownload, errorMessage, type InstallOptionsInput, IpcCallError, ipc, type TorrentInspectUpdate } from "@/lib/tauri";
import { parentFolder } from "./install-options";

/** Everything one start needs, so that it can be repeated with the same choices. */
export interface Start {
  target: string;
  options: InstallOptionsInput;
}

/** `denied`: Windows was told no, and nothing has changed. */
export async function startInstall(completedId: number, { target, options }: Start): Promise<"started" | "denied" | "failed"> {
  try {
    // Through the same ordering as the events: a run that already ended is never put back to "running" by this late reply.
    receiveInstall(await ipc.torrents.installStart(completedId, target, options));
    useUiStore.getState().setInstallRoot(parentFolder(target));
    return "started";
  } catch (e) {
    if (e instanceof IpcCallError && e.kind === "elevationCancelled") return "denied";
    notify({ tone: "error", title: getT().torrent.install.startFailed, message: errorMessage(e) });
    return "failed";
  }
}

/** Whether Rust could read what the torrent holds; `false` also when the download window was closed first. */
function previewed(id: number): Promise<boolean> {
  return new Promise((resolve) => {
    let seen = false;
    let off: () => void = () => {};
    const look = (update: TorrentInspectUpdate | null) => {
      if (update?.id === id && update.state === "resolving") seen = true;
      // Its first news may still be on the way.
      else if (update?.id === id || seen) {
        off();
        resolve(update?.id === id && update.state === "ready");
      }
    };
    off = useTorrents.subscribe((s) => look(s.confirm));
    look(useTorrents.getState().confirm);
  });
}

/**
 * The same torrent from the start, through the usual download window. The
 * damaged files go only once it is sure that it can still be downloaded.
 * `false`: it could not even be asked for.
 */
export async function downloadAgain(item: CompletedDownload): Promise<boolean> {
  let id: number;
  try {
    id = await ipc.torrents.inspect({ kind: "completed", id: item.id });
  } catch (e) {
    notify({ tone: "error", title: getT().torrent.notices.previewFailed, message: errorMessage(e) });
    return false;
  }
  void previewed(id).then(async (found) => {
    if (!found) return;
    try {
      const freed = await ipc.torrents.removeCompleted(item.id, true);
      notify({ tone: "success", title: getT().remove.download.done, message: `${item.suggestedName} · ${getT().remove.freed(formatSize(freed))}` });
      // The download window read the free space before they went; it reads it again when the app comes to the front.
      window.dispatchEvent(new Event("focus"));
    } catch (e) {
      notify({ tone: "error", title: getT().torrent.install.stop.downloadLost, message: errorMessage(e) });
    }
  });
  return true;
}
