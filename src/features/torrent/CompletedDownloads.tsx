import { CircleAlert, CircleCheck, FileArchive, FolderInput, FolderOpen, Gamepad2, LibraryBig, PackageOpen, RotateCcw, Trash2, Unlock } from "lucide-react";
import { type ReactNode, useState } from "react";
import { requestScan, useLibrary } from "@/app/library";
import { notify } from "@/app/notices";
import { useReadyMove } from "@/app/ready-move";
import { formatSize, useTorrents } from "@/app/torrents";
import { VantaLoader } from "@/components/brand/VantaLoader";
import { InstallLine } from "@/components/game/InstallLine";
import { Button } from "@/components/ui/button";
import { Dialog, DialogBody, DialogContent, DialogFooter } from "@/components/ui/dialog";
import { ScanBeam } from "@/components/ui/scan-beam";
import { dateFormat, getT, useT } from "@/i18n";
import { Rich } from "@/i18n/rich";
import { moveRatio } from "@/lib/folder-move";
import { formatPercent } from "@/lib/format";
import { type CompletedDownload, errorMessage, ipc } from "@/lib/tauri";
import { cn } from "@/lib/utils";

const fail = (title: string) => (e: unknown) => notify({ tone: "error", title, message: errorMessage(e) });

const DATE: Intl.DateTimeFormatOptions = { day: "numeric", month: "short", hour: "2-digit", minute: "2-digit" };

/**
 * Finished downloads that left the torrent engine: their files are no longer
 * held open, so they can be installed, moved or deleted. Nothing in them runs
 * unless the user starts the installer from its dialog. `onInstall` opens the
 * dialog that fits: the install assistant, or the one for a ready game.
 */
export function CompletedDownloads({ items, onInstall }: { items: CompletedDownload[]; onInstall: (item: CompletedDownload) => void }) {
  const t = useT().torrent.completed;
  const [removing, setRemoving] = useState<CompletedDownload | null>(null);
  if (items.length === 0) return null;
  return (
    <section className="mt-6" aria-labelledby="completed-heading">
      <h2 id="completed-heading" className="flex items-baseline gap-2 text-[13px] font-medium text-foreground">
        {t.heading}
        <span className="numeric text-[12px] font-normal text-faint">{items.length}</span>
        <span className="ml-auto flex items-center gap-1.5 text-[12px] font-normal text-faint">
          <Unlock className="size-3.5" aria-hidden />
          {t.freed}
        </span>
      </h2>
      <ul className="mt-3 grid grid-cols-1 items-stretch gap-3 @4xl:grid-cols-2" aria-label={t.listLabel}>
        {items.map((item) => (
          <CompletedCard key={item.id} item={item} onInstall={() => onInstall(item)} onRemove={() => setRemoving(item)} />
        ))}
      </ul>
      <RemoveCompletedDialog item={removing} onClose={() => setRemoving(null)} />
    </section>
  );
}

/** Whether a game of the library lives in `folder`. */
function holdsLibraryGame(games: readonly { installDir: string }[], folder: string): boolean {
  const key = (path: string) => `${path.replaceAll("/", "\\").replace(/\\+$/, "").toLowerCase()}\\`;
  const own = key(folder);
  return games.some((g) => key(g.installDir).startsWith(own));
}

/** What was found in the folder, in one line. */
function Found({ icon, title, children }: { icon?: ReactNode; title?: string | undefined; children: ReactNode }) {
  return (
    <span className="flex min-w-0 items-center gap-1.5 text-muted-foreground" title={title}>
      {icon}
      <span className="truncate">{children}</span>
    </span>
  );
}

function CompletedCard({ item, onInstall, onRemove }: { item: CompletedDownload; onInstall: () => void; onRemove: () => void }) {
  const t = useT().torrent;
  const install = useTorrents((s) => (s.install?.completedId === item.id ? s.install : null));
  const verifying = useTorrents((s) => s.verify?.completedId === item.id && s.verify.filesDone < s.verify.filesTotal);
  const running = install?.phase === "running";
  const moving = useReadyMove((s) => s.movingId === item.id);
  const moved = useReadyMove((s) => (s.movingId === item.id && s.progress ? formatPercent(moveRatio(s.progress)) : ""));
  const inLibrary = useLibrary((s) => item.kind === "ready" && holdsLibraryGame(s.games, item.folder));
  const busy = running || verifying || moving;
  const working = running || moving;
  const setup = item.setups[0] ?? null;
  const openFolder = () => void ipc.torrents.openCompletedFolder(item.id).catch(fail(t.notices.folderOpenFailed));
  // Remembered with the download, so it is known after a restart too. A later
  // run that did not finish has its own line.
  const installed = item.installed;

  return (
    <li className="card-edge relative flex h-full min-w-0 flex-col rounded-[14px] border border-card-border bg-surface px-5 py-4">
      <ScanBeam active={verifying} />
      <div className="flex items-start gap-3">
        <div className="min-w-0 flex-1">
          <h3 className="truncate text-[14px] font-medium text-foreground select-text" title={item.name}>
            {item.name}
          </h3>
          <p className="numeric mt-1.5 flex min-w-0 items-center gap-2 text-[12px] whitespace-nowrap text-muted-foreground">
            <span
              className={cn(
                "inline-flex h-[22px] shrink-0 items-center gap-1.5 rounded-md border px-1.5 font-sans font-medium text-foreground",
                working ? "border-brand/35 bg-brand/10" : "border-brand-alt/35 bg-brand-alt/10",
              )}
            >
              {working ? <VantaLoader size={14} /> : installed ? <CircleCheck className="size-3.5 text-brand-alt" aria-hidden /> : null}
              {running
                ? t.completed.installingBadge
                : moving
                  ? t.completed.movingBadge
                  : item.inPlace
                    ? t.completed.inPlaceBadge
                    : installed
                      ? t.completed.installedBadge
                      : t.completed.badge}
            </span>
            <span className="truncate">
              {t.completed.meta(formatSize(item.totalBytes), item.fileCount, dateFormat(DATE).format(new Date(item.completedAt * 1000)))}
            </span>
          </p>
        </div>
        <div className="flex shrink-0 items-center gap-1">
          <Button
            size="icon"
            variant="ghost"
            aria-label={t.page.openFolder}
            title={t.page.openFolder}
            disabled={!item.present}
            onClick={openFolder}
          >
            <FolderOpen />
          </Button>
          <Button size="icon" variant="ghost" aria-label={t.completed.removeFromList} title={t.completed.removeFromList} disabled={busy} onClick={onRemove}>
            <Trash2 />
          </Button>
        </div>
      </div>

      {running && install ? <InstallLine install={install} className="mt-3" /> : null}
      <div className="mt-auto flex min-w-0 items-center gap-3 pt-3 text-[12px]">
        {!item.present ? (
          <span className="flex min-w-0 items-center gap-1.5 text-warning">
            <CircleAlert className="size-3.5 shrink-0" aria-hidden />
            <span className="truncate">{t.completed.folderMissing}</span>
          </span>
        ) : running && install ? (
          <span className="numeric min-w-0 truncate text-faint" title={install.target}>
            {install.target}
          </span>
        ) : install?.interrupted ? (
          <span className="flex min-w-0 items-center gap-1.5 text-warning">
            <CircleAlert className="size-3.5 shrink-0" aria-hidden />
            <span className="truncate">{t.completed.interrupted}</span>
          </span>
        ) : moving ? (
          <span className="numeric min-w-0 truncate text-faint">{t.completed.movingBadge}… {moved}</span>
        ) : item.inPlace ? (
          <span className="numeric min-w-0 truncate text-faint" title={item.folder}>
            {item.folder}
          </span>
        ) : installed ? (
          <span className="flex min-w-0 items-baseline gap-2 text-muted-foreground" title={installed.folder}>
            <span className="numeric shrink-0">{t.completed.installedOn(dateFormat(DATE).format(new Date(installed.at * 1000)))}</span>
            <span className="numeric min-w-0 truncate text-faint">{installed.folder}</span>
          </span>
        ) : setup ? (
          <Found icon={<PackageOpen className="size-3.5 shrink-0 text-brand" aria-hidden />} title={setup.relativePath}>
            {item.setups.length > 1 ? t.completed.setupsFound(item.setups.length) : t.completed.setupFound}
            {setup.hasMd5 ? t.completed.hasMd5 : ""}
          </Found>
        ) : item.kind === "ready" ? (
          <Found icon={<Gamepad2 className="size-3.5 shrink-0 text-brand" aria-hidden />}>{inLibrary ? t.completed.inLibrary : t.completed.ready}</Found>
        ) : item.kind === "archive" ? (
          <Found icon={<FileArchive className="size-3.5 shrink-0" aria-hidden />} title={t.completed.archive}>
            {t.completed.archive}
          </Found>
        ) : (
          <Found>{t.completed.unknown}</Found>
        )}
        {item.present && !setup && item.kind !== "ready" ? (
          <Button size="sm" className="ml-auto shrink-0" onClick={openFolder}>
            <FolderOpen />
            {t.completed.openFolder}
          </Button>
        ) : null}
        {item.present && item.inPlace && !moving && !inLibrary ? (
          <Button size="sm" variant="ghost" className="ml-auto shrink-0" onClick={() => requestScan(item.folder)}>
            <LibraryBig />
            {t.completed.addToLibrary}
          </Button>
        ) : null}
        {moving || (item.present && item.kind === "ready" && !item.inPlace && !inLibrary) ? (
          <Button size="sm" variant={moving ? "secondary" : "primary"} className="ml-auto shrink-0" onClick={onInstall}>
            <FolderInput />
            {moving ? t.completed.watchMove : t.completed.moveReady}
          </Button>
        ) : null}
        {item.present && setup && !item.inPlace ? (
          <Button size="sm" variant={running || install ? "secondary" : installed ? "ghost" : "primary"} className="ml-auto shrink-0" onClick={onInstall}>
            {installed && !install ? <RotateCcw /> : <PackageOpen />}
            {running ? t.completed.watchInstall : install ? t.completed.installResult : installed ? t.completed.reinstall : t.completed.startInstall}
          </Button>
        ) : null}
      </div>
    </li>
  );
}

/**
 * Forgetting a finished download keeps its files unless "Dosyaları da sil"
 * is ticked — and deleting asks once more, naming what goes.
 */
function RemoveCompletedDialog({ item, onClose }: { item: CompletedDownload | null; onClose: () => void }) {
  const t = useT();
  const c = t.torrent.completed;
  const [deleteFiles, setDeleteFiles] = useState(false);
  const [confirming, setConfirming] = useState(false);
  const [busy, setBusy] = useState(false);

  const close = () => {
    setDeleteFiles(false);
    setConfirming(false);
    onClose();
  };

  const remove = async () => {
    if (!item || busy) return;
    if (deleteFiles && !confirming) {
      setConfirming(true);
      return;
    }
    setBusy(true);
    try {
      const freed = await ipc.torrents.removeCompleted(item.id, deleteFiles);
      notify(
        deleteFiles
          ? { tone: "success", title: getT().torrent.completed.deleted(formatSize(freed)), message: item.name }
          : { tone: "success", title: getT().torrent.completed.removedKept, message: item.name },
      );
      close();
    } catch (e) {
      notify({ tone: "error", title: getT().torrent.completed.removeFailed, message: errorMessage(e) });
    } finally {
      setBusy(false);
    }
  };

  return (
    <Dialog open={item !== null} onOpenChange={(open) => (open ? undefined : close())}>
      {item ? (
        <DialogContent title={confirming ? c.confirmDeleteTitle : c.removeTitle} description={item.name} size="sm">
          <DialogBody>
            {item.inPlace ? (
              <p className="text-[13px] leading-relaxed text-foreground">{c.inPlaceRemove}</p>
            ) : confirming ? (
              <p className="text-[13px] leading-relaxed text-foreground">
                <Rich
                  text={c.deleteBody}
                  values={{
                    files: <span className="numeric">{item.fileCount}</span>,
                    size: <span className="numeric">{formatSize(item.totalBytes)}</span>,
                  }}
                />
              </p>
            ) : (
              <label className="flex cursor-pointer items-start gap-3 text-[13px] leading-relaxed text-foreground">
                <input
                  type="checkbox"
                  checked={deleteFiles}
                  onChange={(e) => setDeleteFiles(e.target.checked)}
                  className="mt-0.5 size-4 shrink-0 accent-destructive"
                />
                <span>
                  {c.alsoDelete}
                  <span className="block text-[12px] text-muted-foreground">{c.keepOnDisk}</span>
                </span>
              </label>
            )}
          </DialogBody>
          <DialogFooter className="justify-end">
            <Button variant="ghost" onClick={confirming ? () => setConfirming(false) : close} disabled={busy}>
              {confirming ? t.common.back : t.common.cancel}
            </Button>
            <Button variant={deleteFiles ? "primary" : "secondary"} onClick={() => void remove()} disabled={busy}>
              {busy ? <VantaLoader size={16} tone="mono" /> : <Trash2 />}
              {confirming ? c.yesDelete : deleteFiles ? c.removeAndDelete : c.removeFromList}
            </Button>
          </DialogFooter>
        </DialogContent>
      ) : null}
    </Dialog>
  );
}
