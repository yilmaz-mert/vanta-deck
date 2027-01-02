import { Check, CircleAlert, CircleCheck, Disc3, Eye, FileArchive, Film, FolderInput, FolderOpen, Gamepad2, HardDrive, LibraryBig, ListChecks, ListX, PackageOpen, Trash2 } from "lucide-react";
import { useState } from "react";
import { requestScan, useLibrary } from "@/app/library";
import { useCanWatch } from "@/app/player";
import { useReadyMove } from "@/app/ready-move";
import { formatSize, openCompletedFolder, useTorrents } from "@/app/torrents";
import { useUiStore } from "@/app/ui-store";
import { VantaLoader } from "@/components/brand/VantaLoader";
import { InstallLine } from "@/components/game/InstallLine";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Figure } from "@/components/ui/figure";
import { CARD } from "@/components/ui/panel";
import { ScanBeam } from "@/components/ui/scan-beam";
import { dateFormat, useT } from "@/i18n";
import { Dot, Rich } from "@/i18n/rich";
import { moveRatio } from "@/lib/folder-move";
import { formatPercent, plainSize } from "@/lib/format";
import type { CompletedDownload, InstallProgress } from "@/lib/tauri";
import { cn } from "@/lib/utils";
import { ChainBadge, ChainBody } from "./AutoInstallParts";
import { isChainBusy } from "./auto-install-view";
import { WatchButton } from "@/features/player";
import { CardFoot } from "./CardFoot";
import { type CardState, cardState, leadCard, setupNote } from "./completed-card";
import { FilmFoot } from "./FilmFoot";
import { stopTitle } from "./InstallEnd";
import { whyStopped } from "./install-view";
import { holdsLibraryGame, sharesFolder } from "./library-game";
import { RemoveCompletedDialog } from "./RemoveCompletedDialog";
import { useInstalledGame } from "./use-installed-game";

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
  // A filled button only when a single card waits for the user; several look alike.
  const movingId = useReadyMove((s) => s.movingId);
  const games = useLibrary((s) => s.games);
  const lead = useTorrents((s) => leadCard(items, (item) => stateOf(item, s.install, movingId, games))?.id);
  if (items.length === 0) return null;
  return (
    <section className="mt-6" aria-labelledby="completed-heading">
      <h2 id="completed-heading" className="flex items-baseline gap-2 text-[15px] font-semibold tracking-[-0.01em] text-foreground">
        {t.heading}
        <span className="tabular-nums text-[12px] font-normal text-faint">{items.length}</span>
      </h2>
      <ul className="mt-3 grid grid-cols-1 items-stretch gap-3 @4xl:grid-cols-2" aria-label={t.listLabel}>
        {items.map((item) => (
          <CompletedCard
            key={item.id}
            item={item}
            lead={item.id === lead}
            onInstall={() => onInstall(item)}
            onRemove={() => setRemoving(item)}
          />
        ))}
      </ul>
      <RemoveCompletedDialog canKeep item={removing} onClose={() => setRemoving(null)} />
    </section>
  );
}

/** The cards whose one step is to open their folder. */
const TO_OPEN = { video: Film, disc: Disc3, archive: FileArchive, unknown: FileArchive } as const;

type Games = readonly { installDir: string; exePath: string }[];

const stateOf = (item: CompletedDownload, install: InstallProgress | null, movingId: number | null, games: Games): CardState =>
  cardState(item, install?.completedId === item.id ? install : null, movingId === item.id, holdsLibraryGame(games, item.folder));

interface CardProps {
  item: CompletedDownload;
  /** Its next step is the page's filled button. */
  lead: boolean;
  onInstall: () => void;
  onRemove: () => void;
}

function CompletedCard({ item, lead, onInstall, onRemove }: CardProps) {
  const t = useT().torrent;
  const movingId = useReadyMove((s) => s.movingId);
  const games = useLibrary((s) => s.games);
  const state = useTorrents((s) => stateOf(item, s.install, movingId, games));
  const install = useTorrents((s) => (s.install?.completedId === item.id ? s.install : null));
  const verifying = useTorrents((s) => s.verify?.completedId === item.id && s.verify.filesDone < s.verify.filesTotal);
  const running = state === "running";
  const moving = state === "moving";
  const chain = state === "chain" ? item.autoInstall : null;
  // A chain step under way (or Windows' prompt on screen) cannot be called off.
  const chainBusy = chain !== null && (isChainBusy(chain.stage) || chain.stage === "permission");
  const busy = running || verifying || moving || chainBusy || state === "settling";
  const working = running || moving;
  // Remembered with the download, so it is known after a restart too.
  const installed = item.installed;
  // An installed card says when it was installed, its tooltip where. The download's own numbers are there too: its size beside "Installed" read as the game's.
  const settled = installed !== null && chain === null && !working && !item.inPlace;
  const finished = dateFormat(DATE).format(new Date(item.completedAt * 1000));
  const meta = t.completed.meta(formatSize(item.totalBytes), item.fileCount, finished);
  const shared = useTorrents((s) => state === "installed" && sharesFolder(item.folder, s.rows ?? [], s.completed ?? []));
  // Its setup files go from the foot, and that question also takes it off the list: nothing up here says it again.
  const wipes = state === "installed" && !shared && !item.holdsGame;
  // Its files are gone, or the game or another download needs them: it can only leave the list.
  const listOnly = state === "installed" || state === "cleaned" || state === "inPlace";
  // A film is watched from here; its folder is one of the small buttons then.
  const canWatch = useCanWatch() && state === "video";
  const removeLabel = listOnly ? t.completed.takeOffList : t.completed.removeFromList;

  return (
    <li className={cn(CARD, "relative flex h-full min-w-0 flex-col px-5 py-4")}>
      <ScanBeam active={verifying} />
      <div className="flex items-start gap-3">
        <div className="min-w-0 flex-1">
          <h3 className="truncate text-[13px] font-medium text-foreground select-text" title={item.name}>
            {item.name}
          </h3>
          <p className="tabular-nums mt-1.5 flex min-w-0 items-center gap-2 text-[12px] whitespace-nowrap text-muted-foreground">
            <span className="truncate" title={settled ? `${installed.folder}\n${t.completed.badge} · ${meta}` : undefined}>
              {settled ? (
                dateFormat(DATE).format(new Date(installed.at * 1000))
              ) : (
                <Rich text={t.completed.meta("{size}", item.fileCount, finished)} values={{ size: <span className="numeric"><Figure>{formatSize(item.totalBytes)}</Figure></span> }} />
              )}
            </span>
            <Badge tone={running ? "install" : "strong"}>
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
          </p>
        </div>
        <div className="flex shrink-0 items-center gap-1">
          {/* Not where the foot's own button says it. */}
          {state in TO_OPEN && !canWatch ? null : (
            <Button
              size="icon"
              variant="ghost"
              aria-label={t.page.openFolder}
              title={t.page.openFolder}
              disabled={!item.present}
              onClick={() => openCompletedFolder(item.id)}
            >
              <FolderOpen />
            </Button>
          )}
          {state === "gone" || wipes ? null : (
            <Button size="icon" variant={listOnly ? "ghost" : "quietDanger"} aria-label={removeLabel} title={removeLabel} disabled={busy} onClick={onRemove}>
              {listOnly ? <ListX /> : <Trash2 />}
            </Button>
          )}
        </div>
      </div>

      {chain ? (
        <ChainBody completedId={item.id} chain={chain} files={!item.present ? "noFolder" : item.setups.length === 0 ? "noSetup" : "ok"} lead={lead} onInstall={onInstall} />
      ) : (
        <>
          {running && install ? <InstallLine install={install} className="mt-3" /> : null}
          <Foot item={item} state={state} wipes={wipes} lead={lead} onInstall={onInstall} onRemove={onRemove} />
        </>
      )}
    </li>
  );
}

/** Without a chain: one line about how it stands, and the one step that comes next. */
function Foot({ item, state, wipes, lead, onInstall, onRemove }: CardProps & { state: CardState; wipes: boolean }) {
  const t = useT().torrent;
  const c = t.completed;
  const install = useTorrents((s) => (s.install?.completedId === item.id ? s.install : null));
  const moved = useReadyMove((s) => (state === "moving" && s.progress ? formatPercent(moveRatio(s.progress)) : ""));
  // Its game: where it was installed, or in the download itself.
  const folder = item.installed?.folder ?? item.folder;
  const own = useInstalledGame(folder, item.suggestedName, install?.gameId ?? item.autoInstall?.gameId ?? null);
  const inside = useLibrary((s) => (state === "inPlace" ? (s.games.find((g) => holdsLibraryGame([g], item.folder))?.id ?? null) : null));
  // `undefined` = the library is not read yet.
  const game = own ?? inside ?? own;
  const canWatch = useCanWatch() && item.kind === "video";
  // The library is still looking for the game's program.
  const asking = install?.phase === "completed" && !install.planned && install.library === null;

  const next = lead ? { size: "sm" as const, variant: "primary" as const } : { size: "sm" as const };
  const toGame =
    game === undefined || (game === null && asking) ? null : game === null ? (
      <Button size="sm" onClick={() => requestScan(folder, true)}>
        <LibraryBig />
        {c.addToLibrary}
      </Button>
    ) : (
      <Button size="sm" onClick={() => useUiStore.getState().openGame(game)}>
        <LibraryBig />
        {t.auto.actions.openGame}
      </Button>
    );
  const result = (
    <Button size="sm" onClick={onInstall}>
      <ListChecks />
      {c.installResult}
    </Button>
  );

  switch (state) {
    case "running":
      return (
        <CardFoot
          icon={<HardDrive className="text-faint" aria-hidden />}
          title={install?.target}
          actions={
            <Button size="sm" onClick={onInstall}>
              <Eye />
              {c.watchInstall}
            </Button>
          }
        >
          <span className="numeric line-clamp-1 break-all text-faint">{install?.target}</span>
        </CardFoot>
      );
    case "ended": {
      const why = install ? whyStopped(install) : "interrupted";
      return (
        // Calling it off was the user's own choice: nothing to warn of.
        <CardFoot icon={<CircleAlert aria-hidden />} warning={why !== "cancelled"} actions={result}>
          {why === "interrupted" ? t.install.stop.interrupted : stopTitle(t.install, why)}
        </CardFoot>
      );
    }
    case "damaged":
      return (
        <CardFoot icon={<CircleAlert aria-hidden />} warning actions={result}>
          {c.damaged}
        </CardFoot>
      );
    case "settling":
      return (
        <CardFoot icon={<VantaLoader size={14} />} title={c.checkingInstalledHint}>
          {c.checkingInstalled}
        </CardFoot>
      );
    case "moving":
      return (
        <CardFoot
          icon={<FolderInput aria-hidden />}
          actions={
            <Button size="sm" onClick={onInstall}>
              <Eye />
              {c.watchMove}
            </Button>
          }
        >
          {c.movingBadge} <span className="numeric"><Figure>{moved}</Figure></span>
        </CardFoot>
      );
    case "gone":
      return (
        <CardFoot
          icon={item.setupWiped ? <Check className="text-faint" aria-hidden /> : <CircleAlert aria-hidden />}
          warning={!item.setupWiped}
          actions={
            <Button size="sm" onClick={onRemove}>
              <ListX />
              {c.takeOffList}
            </Button>
          }
        >
          {item.setupWiped ? t.auto.setupWiped : c.folderMissing}
        </CardFoot>
      );
    case "cleaned":
      // The game is fine, so nothing is wrong: the files were deleted after the install, or by hand.
      return (
        <CardFoot icon={<Check className="text-faint" aria-hidden />} title={folder} actions={toGame}>
          {setupNote(item.autoInstall, install, game) === "pick" ? t.auto.done.pick : item.setupWiped ? t.auto.setupWiped : c.folderMissing}
        </CardFoot>
      );
    case "inPlace":
      return (
        <CardFoot
          icon={<Gamepad2 className="text-faint" aria-hidden />}
          title={item.folder}
          actions={
            <>
              {canWatch ? <WatchButton download={{ kind: "finished", id: item.id }} id={null} goesOn={false} /> : null}
              {toGame}
            </>
          }
        >
          {game ? c.readyInLibrary : c.ready}
        </CardFoot>
      );
    case "installed": {
      const note = setupNote(item.autoInstall, install, game);
      return (
        <>
          {note ? (
            <p className="flex items-start gap-1.5 pt-3 text-[12px] leading-relaxed text-muted-foreground">
              <CircleAlert className={cn("mt-[3px] size-3.5 shrink-0", note === "left" && "text-warning")} aria-hidden />
              {t.auto.done[note]}
            </p>
          ) : null}
          {/* The game is there to open, its setup files are there to go: the buttons say both. */}
          <div className="mt-auto flex min-h-11 items-center gap-3 pt-3">
            {!wipes ? null : (
              <Button size="sm" variant="quietDanger" className="-ml-3 min-w-0 shrink" title={c.wipeHint} onClick={onRemove}>
                <Trash2 />
                <span className="truncate">
                  {c.wipeSetup}
                  {/* Some of them went already: the size of all of them would not be true. */}
                  {note === "left" ? null : (
                    <span>
                      <Dot />
                      {plainSize(item.totalBytes)}
                    </span>
                  )}
                </span>
              </Button>
            )}
            <span className="ml-auto shrink-0">{toGame}</span>
          </div>
        </>
      );
    }
    case "install":
      return (
        <CardFoot
          icon={<PackageOpen className="text-brand" aria-hidden />}
          title={item.setups[0]?.relativePath}
          actions={
            <Button {...next} onClick={onInstall}>
              <PackageOpen />
              {t.auto.actions.install}
            </Button>
          }
        >
          {item.setups.length > 1 ? c.setupsFound(item.setups.length) : c.setupFound}
        </CardFoot>
      );
    case "place":
      return (
        <CardFoot
          icon={<Gamepad2 className="text-brand" aria-hidden />}
          actions={
            <Button {...next} onClick={onInstall}>
              <FolderInput />
              {c.moveReady}
            </Button>
          }
        >
          {c.ready}
        </CardFoot>
      );
    case "video":
    case "disc":
    case "archive":
    case "unknown": {
      if (state === "video" && canWatch) return <FilmFoot item={item} />;
      const Icon = TO_OPEN[state];
      return (
        <CardFoot
          icon={<Icon className={cn(state === "video" && "text-faint")} aria-hidden />}
          actions={
            <Button size="sm" onClick={() => openCompletedFolder(item.id)}>
              <FolderOpen />
              {c.openFolder}
            </Button>
          }
        >
          {c[state]}
        </CardFoot>
      );
    }
    case "chain":
      return null;
  }
}
