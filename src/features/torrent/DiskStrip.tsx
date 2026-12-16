import { FolderOpen, FolderSync, HardDrive } from "lucide-react";
import { type ReactNode, useEffect, useState } from "react";
import { formatBytes } from "@/app/library";
import { notify } from "@/app/notices";
import { loadTorrentSettings, updateTorrentSettings, useTorrents } from "@/app/torrents";
import { Button } from "@/components/ui/button";
import { useT } from "@/i18n";
import { dialogs, type Drive, errorMessage, ipc } from "@/lib/tauri";
import { cn } from "@/lib/utils";
import { isCrowded } from "@/features/maintenance-hub/disk";
import { mountOf } from "./drop";

const REFRESH_MS = 20_000;

/** The folder new downloads go into and how much room its drive has left — live. */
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
    const timer = window.setInterval(() => void read(), REFRESH_MS);
    return () => {
      gone = true;
      window.clearInterval(timer);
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
    <div className="card-edge mt-3 rounded-xl border border-card-border bg-surface px-4 py-2.5 text-[13px]">
      {/* The aside's line sits 13 px to its left: between two groups on one row it shows,
          at the start of a row of its own it falls outside this box and is clipped. */}
      <div className="flex flex-wrap items-center gap-x-3 gap-y-2 [clip-path:inset(-8px)]">
        <HardDrive className="size-4 shrink-0 text-muted-foreground" aria-hidden />
        <p className="flex min-w-0 grow basis-[320px] items-baseline gap-x-2 whitespace-nowrap">
          <span className="numeric min-w-0 truncate text-foreground select-text" title={settings.downloadDir}>
            {settings.downloadDir}
          </span>
          <span className="text-faint" aria-hidden>
            ·
          </span>
          {drive ? (
            <span className={cn("numeric shrink-0", low ? "text-warning" : "text-muted-foreground")}>
              <span className="font-medium text-foreground">{formatBytes(drive.freeBytes)}</span> {t.disk.free}
              {low ? t.disk.almostFull : ""}
            </span>
          ) : (
            <span className="shrink-0 text-faint">{t.disk.readingFree}</span>
          )}
        </p>
        <div className="mr-3 flex shrink-0 items-center gap-1">
          <Button size="sm" variant="ghost" onClick={() => void open()}>
            <FolderOpen aria-hidden />
            {t.disk.openFolder}
          </Button>
          <Button size="sm" variant="ghost" onClick={() => void change()}>
            <FolderSync aria-hidden />
            {t.disk.change}
          </Button>
        </div>
        {aside ? <div className="-ml-[13px] flex shrink-0 items-center gap-2 border-l border-card-border pl-3">{aside}</div> : null}
      </div>
    </div>
  );
}
