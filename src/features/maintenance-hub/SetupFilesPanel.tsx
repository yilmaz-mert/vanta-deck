import { ExternalLink, FolderOpen, Trash2 } from "lucide-react";
import { useEffect, useState } from "react";
import { attemptDone, formatBytes } from "@/app/library";
import { refreshCompleted, useTorrents } from "@/app/torrents";
import { Button } from "@/components/ui/button";
import { Figure } from "@/components/ui/figure";
import { Panel, PanelHeader } from "@/components/ui/panel";
import { RemoveCompletedDialog } from "@/features/torrent";
import { getT, useT } from "@/i18n";
import { Rich } from "@/i18n/rich";
import { type CompletedDownload, ipc } from "@/lib/tauri";
import { leftoverSetups } from "./care";

/**
 * What installed games left behind: their repacks, each with its size and its
 * own question before anything is deleted (nothing is picked beforehand). The
 * last row leads to Windows' own list for every other program.
 */
export function SetupFilesPanel({ className }: { className?: string }) {
  const s = useT().maintenance.setups;
  const completed = useTorrents((state) => state.completed);
  const [removing, setRemoving] = useState<CompletedDownload | null>(null);
  // A game removed or a folder deleted elsewhere since the list was read.
  useEffect(() => refreshCompleted(), []);

  const items = leftoverSetups(completed ?? []);
  const total = items.reduce((sum, item) => sum + item.totalBytes, 0);

  return (
    <Panel className={className}>
      <PanelHeader title={s.title} aside={total > 0 ? <span className="numeric text-[13px] text-foreground"><Figure>{formatBytes(total)}</Figure></span> : null} />
      <p className="max-w-[72ch] px-5 text-[12px] leading-relaxed text-muted-foreground">{completed !== null && items.length === 0 ? s.none : s.intro}</p>
      {items.length > 0 ? (
        <ul className="mt-2 px-2">
          {items.map((item) => (
            <li key={item.id} className="flex items-center gap-2 border-t border-hairline px-3 py-2 first:border-t-0">
              <div className="min-w-0 flex-1">
                <p className="truncate text-[13px] text-foreground" title={item.name}>
                  {item.name}
                </p>
                <p className="mt-0.5 truncate text-[12px] text-muted-foreground" title={item.installed?.folder}>
                  <Rich text={s.installedAt("{folder}")} values={{ folder: <span className="numeric">{item.installed?.folder}</span> }} />
                </p>
              </div>
              <span className="numeric w-[72px] shrink-0 text-right text-[13px] text-foreground"><Figure>{formatBytes(item.totalBytes)}</Figure></span>
              <Button
                size="icon"
                variant="ghost"
                aria-label={s.openFolder(item.name)}
                title={item.folder}
                onClick={() => void attemptDone(getT().maintenance.notices.folderOpenFailed, () => ipc.storage.openFolder(item.folder))}
              >
                <FolderOpen aria-hidden />
              </Button>
              <Button size="sm" aria-label={s.remove(item.name)} onClick={() => setRemoving(item)}>
                <Trash2 aria-hidden />
                {s.removeShort}
              </Button>
            </li>
          ))}
        </ul>
      ) : null}
      <div className="mt-3 flex items-center gap-6 border-t border-hairline px-5 py-3.5">
        <div className="min-w-0 flex-1">
          <p className="text-[13px] font-medium text-foreground">{s.otherTitle}</p>
          <p className="mt-0.5 text-[12px] leading-relaxed text-muted-foreground">{s.other}</p>
        </div>
        <Button size="sm" onClick={() => void attemptDone(getT().maintenance.setups.openAppsFailed, () => ipc.maintenance.openInstalledApps())}>
          <ExternalLink aria-hidden />
          {s.openApps}
        </Button>
      </div>
      <RemoveCompletedDialog item={removing} onClose={() => setRemoving(null)} />
    </Panel>
  );
}
