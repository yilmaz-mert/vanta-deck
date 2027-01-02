import { ChevronDown, HardDriveDownload, History, ScanSearch, Trash2 } from "lucide-react";
import { useEffect, useRef, useState } from "react";
import { backupGame, formatAgo, formatDateTime, isRestoreCut, scanDisk, useCloud } from "@/app/cloud";
import { formatBytes } from "@/app/library";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { BusyButton } from "@/components/ui/busy-button";
import { Figure } from "@/components/ui/figure";
import { Panel, PanelHeader } from "@/components/ui/panel";
import { useT } from "@/i18n";
import { Rich } from "@/i18n/rich";
import { isActivePhase } from "@/lib/cloud-sync";
import { shortSavePath, storeSaveOfPaths } from "@/lib/stores";
import { type CloudGame, errorMessage, ipc, type Snapshot } from "@/lib/tauri";
import { useSteady } from "@/lib/use-steady";
import { cn } from "@/lib/utils";
import { type DeleteRequest, DeleteBackupDialog } from "./DeleteBackupDialog";
import { BackupButton, CELL, Glow, JobBar, needsBackup, RestoreAgainButton, ROW_GRID, SaveErrorLine, SaveStateLabel, useAskedFor } from "./parts";
import { type RestoreRequest, RestoreDialog } from "./RestoreDialog";

/** Save folders of games that are not in the library: find, back up, restore, delete from Drive. */
export function ArchivesPanel() {
  const a = useT().cloud.archives;
  const archives = useCloud((s) => s.archives);
  const connected = useCloud((s) => s.status?.connected ?? false);
  const [scanning, setScanning] = useState(false);
  const [restore, setRestore] = useState<RestoreRequest | null>(null);
  const [removal, setRemoval] = useState<DeleteRequest | null>(null);

  const scan = async () => {
    setScanning(true);
    await scanDisk();
    setScanning(false);
  };

  return (
    <Panel className="mt-3">
      <PanelHeader
        title={a.title}
        aside={
          <BusyButton busy={scanning} icon={<ScanSearch />} size="sm" onClick={() => void scan()} disabled={scanning}>
            {a.scan}
          </BusyButton>
        }
      />
      {archives.length === 0 ? (
        <p className="max-w-[72ch] px-5 pt-1 pb-5 text-[13px] leading-relaxed text-muted-foreground">
          {a.body}
        </p>
      ) : (
        <ul className="px-3 pb-3">
          {archives.map((a) => (
            <ArchiveRow key={a.gameId} archive={a} connected={connected} onRestore={setRestore} onDelete={setRemoval} />
          ))}
        </ul>
      )}
      <RestoreDialog request={restore} onClose={() => setRestore(null)} />
      <DeleteBackupDialog request={removal} onClose={() => setRemoval(null)} />
    </Panel>
  );
}

function ArchiveRow({
  archive,
  connected,
  onRestore,
  onDelete,
}: {
  archive: CloudGame;
  connected: boolean;
  onRestore: (request: RestoreRequest) => void;
  onDelete: (request: DeleteRequest) => void;
}) {
  const t = useT().cloud;
  const job = useCloud((s) => s.jobs[archive.gameId]);
  const [open, setOpen] = useState(false);
  const active = job ? isActivePhase(job.phase) : archive.busy;
  const steady = useSteady(active);
  const row = useRef<HTMLLIElement>(null);
  // Asked for = its versions are: they open under it.
  const focus = useAskedFor(archive.gameId, row);
  const [seenFocus, setSeenFocus] = useState<number | null>(null);
  if (focus !== null && focus.at !== seenFocus) {
    setSeenFocus(focus.at);
    setOpen(true);
  }
  const folder = archive.paths[0]?.resolved ?? archive.paths[0]?.template;
  // A store's own save folder is named short, store first; the full path is its tooltip.
  const shown = (archive.paths[0] && shortSavePath(archive.paths[0].template)) ?? folder;
  const storeSave = storeSaveOfPaths(archive.paths);

  return (
    <li ref={row} className="relative rounded-xl px-2 py-2.5 hover:bg-elevated">
      <Glow focus={focus} />
      <div className={ROW_GRID}>
        <div className={CELL.name}>
          <p className="flex min-w-0 items-center gap-2">
            <span className="truncate text-[13px] font-medium text-foreground">{archive.title}</span>
            {storeSave === "xbox" ? (
              <Badge size="sm" title={t.archives.xboxSaveHint}>
                {t.archives.xboxSave}
              </Badge>
            ) : null}
          </p>
          <p className="mt-0.5 truncate text-[12px] text-muted-foreground" title={folder}>
            {archive.localFiles > 0 ? (
              <Rich
                text={t.page.filesSize(archive.localFiles)}
                values={{
                  files: <span className="tabular-nums">{archive.localFiles}</span>,
                  size: <span className="numeric"><Figure>{formatBytes(archive.localBytes)}</Figure></span>,
                }}
              />
            ) : (
              t.archives.noFiles
            )}
            {shown ? <span className="numeric text-faint">, {shown}</span> : null}
          </p>
        </div>
        <div className={CELL.status}>
          <SaveStateLabel game={archive} job={steady || !active ? job : undefined} />
          {steady ? <JobBar job={job} /> : null}
          {steady ? null : <SaveErrorLine game={archive} />}
        </div>
        {/* Kept when empty: it holds the column. */}
        <div className={CELL.versions}>
          {archive.snapshotCount > 0 ? (
            <Button size="sm" variant="ghost" aria-expanded={open} onClick={() => setOpen((v) => !v)}>
              <History />
              <Rich text={t.archives.versions(archive.snapshotCount)} values={{ count: <span className="tabular-nums">{archive.snapshotCount}</span> }} />
              <ChevronDown className={cn("transition-transform", open && "rotate-180")} />
            </Button>
          ) : null}
        </div>
        {isRestoreCut(archive) && !active ? (
          <RestoreAgainButton game={archive} />
        ) : (
          <BackupButton
            gameId={archive.gameId}
            title={archive.title}
            job={job}
            active={active}
            size="sm"
            variant={needsBackup(archive) ? "secondary" : "ghost"}
            className={CELL.action}
            disabled={!connected || archive.localFiles === 0}
            hint={connected ? undefined : t.archives.connectToBackup}
            aria-label={t.page.backupOf(archive.title)}
            onBackup={() => void backupGame({ gameId: archive.gameId, title: archive.title })}
          >
            {t.page.backup}
          </BackupButton>
        )}
      </div>
      {open ? <Versions archive={archive} disabled={!connected || active} onRestore={onRestore} onDelete={onDelete} /> : null}
    </li>
  );
}

function Versions({
  archive,
  disabled,
  onRestore,
  onDelete,
}: {
  archive: CloudGame;
  disabled: boolean;
  onRestore: (request: RestoreRequest) => void;
  onDelete: (request: DeleteRequest) => void;
}) {
  const t = useT().cloud;
  const revision = useCloud((s) => s.revision);
  const [snapshots, setSnapshots] = useState<Snapshot[] | string>([]);

  useEffect(() => {
    let cancelled = false;
    ipc.cloud
      .gameDetail(archive.gameId)
      .then((d) => !cancelled && setSnapshots(d.snapshots))
      .catch((e: unknown) => !cancelled && setSnapshots(errorMessage(e)));
    return () => {
      cancelled = true;
    };
  }, [archive.gameId, revision]);

  if (typeof snapshots === "string") {
    return <p className="mt-2 text-[12px] text-destructive">{snapshots}</p>;
  }
  return (
    <ul className="mt-2 flex flex-col gap-1 border-t border-hairline pt-2">
      {snapshots.map((s) => (
        <li key={s.id} className="flex items-center gap-3 text-[12px] text-muted-foreground">
          <span className="tabular-nums text-foreground">{formatDateTime(s.createdAt)}</span>
          <span className="numeric"><Figure>{formatBytes(s.sizeBytes)}</Figure></span>
          <span className="tabular-nums flex-1 text-faint">{formatAgo(s.createdAt)}</span>
          <Button
            size="sm"
            variant="ghost"
            disabled={disabled}
            onClick={() =>
              onRestore({
                gameId: archive.gameId,
                title: archive.title,
                snapshotId: s.id,
                createdAt: s.createdAt,
                sizeBytes: s.sizeBytes,
                fileCount: s.fileCount,
                targets: archive.paths.flatMap((p) => p.resolved ?? []),
                storeSave: storeSaveOfPaths(archive.paths),
              })
            }
          >
            <HardDriveDownload />
            {t.page.restore}
          </Button>
        </li>
      ))}
      {snapshots.length > 0 ? (
        <li className="flex justify-end pt-1">
          <Button
            size="sm"
            variant="quietDanger"
            disabled={disabled}
            title={t.page.deleteTitle}
            onClick={() =>
              onDelete({
                gameId: archive.gameId,
                title: archive.title,
                versions: snapshots.length,
                bytes: snapshots.reduce((sum, s) => sum + s.sizeBytes, 0),
              })
            }
          >
            <Trash2 />
            {t.archives.deleteAll}
          </Button>
        </li>
      ) : null}
    </ul>
  );
}
