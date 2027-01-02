import { FolderOpen, FolderSync, HardDrive } from "lucide-react";
import { type ReactNode, useEffect, useState } from "react";
import { formatBytes } from "@/app/library";
import { notify } from "@/app/notices";
import { loadTorrentSettings, updateTorrentSettings, useTorrents } from "@/app/torrents";
import { Button } from "@/components/ui/button";
import { Figure } from "@/components/ui/figure";
import { useT } from "@/i18n";
import { dialogs, type Drive, errorMessage, ipc } from "@/lib/tauri";
import { cn } from "@/lib/utils";
import { everyWhileVisible } from "@/lib/visible-interval";
import { isCrowded } from "@/features/maintenance-hub/disk";
import { mountOf } from "./drop";

const REFRESH_MS = 20_000;

/** The folder new downloads go into and how much room its drive has left — live. The lower row of the page's add card. */
export function DiskStrip({ aside }: { aside?: ReactNode }) {
  const t = useT().torrent;
  const settings = useTorrents((s) => s.settings);
  const [drives, setDrives] = useState<Drive[] | null>(null);

  useEffect(() => loadTorrentSettings(), []);

  // Free space changes while downloading: read the totals again every few seconds.
  useEffect(() => {
    let gone = false;
    const read = () =>
      ipc.storage
        .drives(false)
        .then((d) => {
          if (!gone) setDrives(d);
        })
        .catch(() => {});
    void read();
    const stop = everyWhileVisible(() => void read(), REFRESH_MS);
    // Back from making room: this line and a card that waits for it say the same.
    window.addEventListener("focus", read);
    return () => {
      gone = true;
      window.removeEventListener("focus", read);
      stop();
    };
  }, [settings?.downloadDir]);

  if (!settings) return null;
  const mount = mountOf(settings.downloadDir);
  const drive = mount ? drives?.find((d) => d.mount.toUpperCase() === mount) : undefined;
  const low = drive ? isCrowded(drive) : false;

  const open = () =>
    ipc.storage
      .openFolder(settings.downloadDir)
      .catch((e: unknown) => notify({ tone: "error", title: t.notices.folderOpenFailed, message: t.notices.folderCreatedOnFirst(errorMessage(e)) }));
  const change = async () => {
    const picked = await dialogs.pickFolder(t.disk.pickFolder);
    if (picked) await updateTorrentSettings({ downloadDir: picked });
  };

  return (
    // One row that never wraps: labels give way to icons, then the path is cut short.
    // Only below 576 px is it two rows, the limit on its own with both ends used.
    <div className="flex flex-col gap-2 border-t border-hairline px-5 py-2.5 text-[13px] @xl:flex-row @xl:items-center @xl:gap-2.5">
      <div className="flex min-w-0 flex-1 items-center gap-2.5">
        <HardDrive className="size-4 shrink-0 text-muted-foreground" aria-hidden />
        <p className="flex min-w-0 flex-1 items-baseline gap-x-2 whitespace-nowrap">
          <span className="numeric min-w-0 truncate text-foreground select-text" title={settings.downloadDir}>
            {settings.downloadDir}
          </span>
          <span className="text-faint" aria-hidden>
            ·
          </span>
          {drive ? (
            <span
              className={cn("tabular-nums shrink-0", low ? "text-warning" : "text-muted-foreground")}
              title={low ? `${formatBytes(drive.freeBytes)} ${t.disk.free}${t.disk.almostFull}` : undefined}
            >
              <span className="numeric mr-0.5 font-medium text-foreground"><Figure>{formatBytes(drive.freeBytes)}</Figure></span> {t.disk.free}
              {low ? <span className="@max-5xl:sr-only">{t.disk.almostFull}</span> : null}
            </span>
          ) : (
            <span className="shrink-0 text-faint">{t.disk.readingFree}</span>
          )}
        </p>
        <div className="flex shrink-0 items-center gap-1">
          <Button size="sm" variant="ghost" className="@max-4xl:w-8 @max-4xl:px-0" aria-label={t.disk.openFolder} title={t.disk.openFolder} onClick={() => void open()}>
            <FolderOpen aria-hidden />
            <span className="@max-4xl:hidden">{t.disk.openFolder}</span>
          </Button>
          <Button size="sm" variant="ghost" className="@max-4xl:w-8 @max-4xl:px-0" aria-label={t.disk.change} title={t.disk.change} onClick={() => void change()}>
            <FolderSync aria-hidden />
            <span className="@max-4xl:hidden">{t.disk.change}</span>
          </Button>
        </div>
      </div>
      {aside ? <div className="shrink-0 @xl:border-l @xl:border-hairline @xl:pl-2.5">{aside}</div> : null}
    </div>
  );
}
