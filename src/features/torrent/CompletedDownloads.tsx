import { CircleAlert, CircleCheck, FileArchive, FolderInput, FolderOpen, Gamepad2, LibraryBig, PackageOpen, RotateCcw, Trash2 } from "lucide-react";
import { type ReactNode, useState } from "react";
import { requestScan, useLibrary } from "@/app/library";
import { notify } from "@/app/notices";
import { useReadyMove } from "@/app/ready-move";
import { formatSize, useTorrents } from "@/app/torrents";
import { useUiStore } from "@/app/ui-store";
import { VantaLoader } from "@/components/brand/VantaLoader";
import { InstallLine } from "@/components/game/InstallLine";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { CARD } from "@/components/ui/panel";
import { ScanBeam } from "@/components/ui/scan-beam";
import { dateFormat, useT } from "@/i18n";
import { Rich } from "@/i18n/rich";
import { moveRatio } from "@/lib/folder-move";
import { formatPercent } from "@/lib/format";
import { type CompletedDownload, errorMessage, ipc } from "@/lib/tauri";
import { cn } from "@/lib/utils";
import { ChainBadge, ChainBody } from "./AutoInstallParts";
import { isChainBusy } from "./auto-install-view";
import { holdsLibraryGame } from "./library-game";
import { RemoveCompletedDialog } from "./RemoveCompletedDialog";
import { useInstalledGame } from "./use-installed-game";

const fail = (title: string) => (e: unknown) => notify({ tone: "error", title, message: errorMessage(e) });

const DATE: Intl.DateTimeFormatOptions = { day: "numeric", month: "short", hour: "2-digit", minute: "2-digit" };

/**
 * Finished downloads that left the torrent engine: their files are no longer
 * held open, so they can be installed, moved or deleted. Nothing in them runs
 * unless the user starts the installer from its dialog, or marked the
 * download "Bitince kur" (then its card shows the chain). `onInstall` opens
 * the dialog that fits: the install assistant, or the one for a ready game.
 */
export function CompletedDownloads({ items, onInstall }: { items: CompletedDownload[]; onInstall: (item: CompletedDownload) => void }) {
  const t = useT().torrent.completed;
  const [removing, setRemoving] = useState<CompletedDownload | null>(null);
  if (items.length === 0) return null;
  return (
    <section className="mt-6" aria-labelledby="completed-heading">
      <h2 id="completed-heading" className="flex items-baseline gap-2 text-[15px] font-semibold tracking-[-0.01em] text-foreground">
        {t.heading}
        <span className="tabular-nums text-[12px] font-normal text-faint">{items.length}</span>
      </h2>
      <ul className="mt-3 grid grid-cols-1 items-stretch gap-3 @4xl:grid-cols-2" aria-label={t.listLabel}>
        {items.map((item) => (
          <CompletedCard key={item.id} item={item} onInstall={() => onInstall(item)} onRemove={() => setRemoving(item)} />
        ))}
      </ul>
      <RemoveCompletedDialog canKeep item={removing} onClose={() => setRemoving(null)} />
    </section>
  );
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
  const chain = item.autoInstall;
  // A chain step under way (or Windows' prompt on screen) cannot be called off.
  const chainBusy = chain !== null && (isChainBusy(chain.stage) || chain.stage === "permission");
  // Its installed game is being checked (or is about to be), then the setup files go.
  const settling = install?.phase === "completed" && (install.setupFate === "checking" || (install.setupFate === "waiting" && install.library === null));
  const busy = running || verifying || moving || chainBusy || settling;
  const working = running || moving;
  const setup = item.setups[0] ?? null;
  const openFolder = () => void ipc.torrents.openCompletedFolder(item.id).catch(fail(t.notices.folderOpenFailed));
  // Remembered with the download, so it is known after a restart too. A later
  // run that did not finish has its own line.
  const installed = item.installed;
  // An installed card says when it was installed. The download's own numbers are in its tooltip: its size beside "Installed" read as the game's.
  // The game it was installed as, whatever became of the downloaded files since.
  const game = useInstalledGame(installed?.folder ?? null, item.suggestedName, install?.gameId);
  const askingLibrary = install?.phase === "completed" && !install.planned && install.library === null;
  const toLibrary = installed !== null && chain === null && !working && !askingLibrary && game !== undefined;
  const settled = installed !== null && chain === null && !working && !item.inPlace;
  const finished = dateFormat(DATE).format(new Date(item.completedAt * 1000));
  const meta = t.completed.meta(formatSize(item.totalBytes), item.fileCount, finished);

  return (
    <li className={cn(CARD, "relative flex h-full min-w-0 flex-col px-5 py-4")}>
      <ScanBeam active={verifying} />
      <div className="flex items-start gap-3">
        <div className="min-w-0 flex-1">
          <h3 className="truncate text-[13px] font-medium text-foreground select-text" title={item.name}>
            {item.name}
          </h3>
          <p className="tabular-nums mt-1.5 flex min-w-0 items-center gap-2 text-[12px] whitespace-nowrap text-muted-foreground">
            <Badge tone="strong" className={cn(running && "border-work-install/35 bg-work-install/10")}>
              {chain ? (
                <ChainBadge chain={chain} />
              ) : (
                <>
                  {working ? <VantaLoader size={14} /> : installed ? <CircleCheck aria-hidden /> : null}
                  {running
                    ? t.completed.installingBadge
                    : moving
                      ? t.completed.movingBadge
                      : item.inPlace
                        ? t.completed.inPlaceBadge
                        : installed
                          ? t.completed.installedBadge
                          : t.completed.badge}
                </>
              )}
            </Badge>
            <span className="truncate" title={settled ? `${t.completed.badge} · ${meta}` : undefined}>
              {settled ? (
                dateFormat(DATE).format(new Date(installed.at * 1000))
              ) : (
                <Rich text={t.completed.meta("{size}", item.fileCount, finished)} values={{ size: <span className="numeric">{formatSize(item.totalBytes)}</span> }} />
              )}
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

      {chain ? <ChainBody completedId={item.id} name={item.suggestedName} chain={chain} files={!item.present ? "noFolder" : setup === null ? "noSetup" : "ok"} onInstall={onInstall} /> : null}
      {!chain && running && install ? <InstallLine install={install} className="mt-3" /> : null}
      <div className={cn("mt-auto flex min-w-0 items-center gap-3 pt-3 text-[12px]", chain && "hidden")}>
        {item.setupWiped && !item.present ? (
          // Deleted on purpose after a verified install: nothing is missing.
          <span className="flex min-w-0 items-baseline gap-2 text-muted-foreground" title={installed?.folder}>
            <span className="shrink-0">{t.auto.setupWiped}</span>
            {installed ? <span className="numeric min-w-0 truncate text-faint">{installed.folder}</span> : null}
          </span>
        ) : !item.present ? (
          <span className="flex min-w-0 items-center gap-1.5 text-warning">
            <CircleAlert className="size-3.5 shrink-0" aria-hidden />
            <span className="truncate">{t.completed.folderMissing}</span>
          </span>
        ) : running && install ? (
          <span className="numeric min-w-0 truncate text-faint" title={install.target}>
            {install.target}
          </span>
        ) : install?.interrupted && install.phase !== "completed" ? (
          <span className="flex min-w-0 items-center gap-1.5 text-warning">
            <CircleAlert className="size-3.5 shrink-0" aria-hidden />
            <span className="truncate">{t.completed.interrupted}</span>
          </span>
        ) : moving ? (
          <span className="tabular-nums min-w-0 truncate text-faint">{t.completed.movingBadge}… <span className="numeric">{moved}</span></span>
        ) : item.inPlace ? (
          <span className="numeric min-w-0 truncate text-faint" title={item.folder}>
            {item.folder}
          </span>
        ) : settling ? (
          <Found icon={<VantaLoader size={14} />} title={t.completed.checkingInstalledHint}>
            {t.completed.checkingInstalled}
          </Found>
        ) : installed ? (
          <span className="numeric min-w-0 truncate text-muted-foreground" title={installed.folder}>
            {installed.folder}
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
        {toLibrary ? (
          <Button
            size="sm"
            variant={game === null ? "secondary" : "ghost"}
            className="ml-auto shrink-0"
            onClick={() => (game === null ? requestScan(installed.folder, true) : useUiStore.getState().openGame(game))}
          >
            <LibraryBig />
            {game === null ? t.completed.addToLibrary : t.auto.actions.openGame}
          </Button>
        ) : null}
        {moving || (item.present && item.kind === "ready" && !item.inPlace && !inLibrary) ? (
          <Button size="sm" variant={moving ? "secondary" : "primary"} className="ml-auto shrink-0" onClick={onInstall}>
            <FolderInput />
            {moving ? t.completed.watchMove : t.completed.moveReady}
          </Button>
        ) : null}
        {item.present && setup && !item.inPlace ? (
          <Button size="sm" variant={running || install ? "secondary" : installed ? "ghost" : "primary"} className={cn("shrink-0", !toLibrary && "ml-auto")} onClick={onInstall}>
            {installed && !install ? <RotateCcw /> : <PackageOpen />}
            {running ? t.completed.watchInstall : install ? t.completed.installResult : installed ? t.completed.reinstall : t.completed.startInstall}
          </Button>
        ) : null}
      </div>
    </li>
  );
}
