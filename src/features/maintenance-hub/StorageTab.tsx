import { ArrowRight, ArrowUp, ChevronDown, ChevronRight, CloudCheck, FolderOpen, Gamepad2, X } from "lucide-react";
import { type CSSProperties, type RefObject, useEffect, useRef, useState } from "react";
import { useCloud, useCloudGames } from "@/app/cloud";
import { formatBytes, formatLastPlayed, formatPlaytime, useLibrary } from "@/app/library";
import { notify } from "@/app/notices";
import { VantaLoader } from "@/components/brand/VantaLoader";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Figure } from "@/components/ui/figure";
import { Panel, PanelHeader } from "@/components/ui/panel";
import { ProgressBar } from "@/components/ui/progress-bar";
import { ScanBeam } from "@/components/ui/scan-beam";
import { Segmented } from "@/components/ui/segmented";
import { assetUrl, dialogs, errorMessage, type GameStorage, ipc, type StorageScanProgress } from "@/lib/tauri";
import { playtimeOfPlayed } from "@/lib/copies";
import { formatPercent } from "@/lib/format";
import { bringIntoView } from "@/lib/reveal";
import { useSteady } from "@/lib/use-steady";
import { cn } from "@/lib/utils";
import { formatCount, useT } from "@/i18n";
import { Dot, Rich } from "@/i18n/rich";
import { MoveGameIconButton, UninstallIconButton } from "@/features/library";
import { cleanableBytes } from "./care";
import { breadcrumbs, crowdedSystemDrive } from "./disk";
import { DriveCard, mountLabel } from "./DriveBar";
import { FreeSpaceCard } from "./FreeSpaceCard";
import { analyseFolder, cancelFolderScan, ensureDefaultDrive, selectDrive, useFolders } from "./folder-store";
import { visibleEntries } from "./folders";
import { useHub } from "./hub-store";
import { ensureSystemScan, loadDrives, loadGameStorage, useSystem } from "./system-store";

/** How long the tab waits for the games' sizes before it picks the drive without them. */
const GAMES_WAIT_MS = 3000;

export function StorageTab() {
  const drives = useSystem((s) => s.drives);
  const games = useSystem((s) => s.games);
  const folders = useRef<HTMLElement>(null);

  useEffect(() => {
    loadDrives({ detailed: true });
    loadGameStorage();
    // The suggestion strip needs to know what the care tab could free.
    ensureSystemScan();
  }, []);

  // Opens on the drive with the most games (else the system drive) and lists its folders at once.
  useEffect(() => {
    ensureDefaultDrive();
  }, [drives, games]);
  useEffect(() => {
    const timer = window.setTimeout(() => ensureDefaultDrive(true), GAMES_WAIT_MS);
    return () => window.clearTimeout(timer);
  }, []);

  // The keyboard goes along when the pressed card scrolls away.
  const showFolders = () =>
    requestAnimationFrame(() => {
      if (bringIntoView(folders.current)) folders.current?.focus({ preventScroll: true });
    });

  return (
    <div className="flex min-h-0 flex-1 flex-col gap-4">
      <DrivesSection onPick={showFolders} />
      <FreeSpaceCard />
      {/* Tall window: the two panels share what the drive cards leave and scroll inside themselves. */}
      <div className="grid grid-cols-1 gap-3 @5xl:grid-cols-12 @5xl:tall:min-h-[380px] @5xl:tall:flex-1 @5xl:tall:grid-rows-[minmax(0,1fr)]">
        <GamesPanel className="@5xl:col-span-7 @5xl:tall:min-h-0" />
        <FolderPanel ref={folders} className="@5xl:col-span-5 @5xl:tall:min-h-0" />
      </div>
    </div>
  );
}

// ── Smart disk suggestion ─────────────────────────────────────────────────

/**
 * The action strip under a crowded system drive's legend: what the care
 * center could free there. Nothing when the drive has room or nothing is
 * cleanable.
 */
function CleanupAction({ cleanable }: { cleanable: number }) {
  const s = useT().maintenance.storage;
  const setTab = useHub((state) => state.setTab);
  return (
    <button
      type="button"
      onClick={() => setTab("care")}
      className="flex w-full items-center gap-2.5 rounded-lg border border-warning/35 bg-warning/[0.07] px-3 py-2 text-left text-[12px] outline-none transition-colors hover:bg-warning/[0.12] focus-visible:ring-2 focus-visible:ring-ring"
    >
      <span className="min-w-0 flex-1 truncate text-muted-foreground">
        <Rich text={s.cleanupHint} values={{ size: <span className="numeric font-medium text-foreground"><Figure>{formatBytes(cleanable)}</Figure></span> }} />
      </span>
      <span className="inline-flex shrink-0 items-center gap-1 font-medium text-warning">
        {s.clean}
        <ArrowRight className="size-3.5" aria-hidden />
      </span>
    </button>
  );
}

// ── Drives ────────────────────────────────────────────────────────────────

/** `onPick`: the user pressed a drive (not the choice made for them when the tab opens). */
function DrivesSection({ onPick }: { onPick: () => void }) {
  const t = useT().maintenance.storage;
  const drives = useSystem((s) => s.drives);
  const measuring = useSystem((s) => s.measuring);
  const caches = useSystem((s) => s.care?.caches);
  const selected = useFolders((s) => s.selected);
  const crowded = drives ? crowdedSystemDrive(drives) : null;
  const cleanable = caches ? cleanableBytes(caches) : 0;

  return (
    <section aria-label={t.drives}>
      <h2 className="mb-3 text-[15px] font-semibold tracking-[-0.01em] text-foreground">{t.drives}</h2>
      {drives === null ? (
        <p className="text-[13px] text-muted-foreground">{t.drivesReading}</p>
      ) : drives.length === 0 ? (
        <p className="text-[13px] text-muted-foreground">{t.noDrives}</p>
      ) : (
        <div className={cn("grid grid-cols-1 gap-3", drives.length === 2 ? "@3xl:grid-cols-2" : drives.length > 2 && "@3xl:grid-cols-2 @5xl:grid-cols-3")}>
          {drives.map((d, i) => (
            <DriveCard
              key={d.mount}
              className={loneLast(drives.length, i)}
              drive={d}
              measuring={measuring}
              selected={selected === d.mount}
              onSelect={() => {
                selectDrive(d.mount);
                onPick();
              }}
              action={crowded?.mount === d.mount && cleanable > 0 ? <CleanupAction cleanable={cleanable} /> : undefined}
            />
          ))}
        </div>
      )}
    </section>
  );
}

/** A last drive that would sit alone in its row takes the whole row (2 columns, then 3). */
function loneLast(count: number, index: number): string | undefined {
  if (count < 3 || index !== count - 1) return undefined;
  return cn(count % 2 === 1 && "@3xl:@max-5xl:col-span-2", count % 3 === 1 && "@5xl:col-span-3");
}

// ── Games by size × last played ───────────────────────────────────────────

type GameSort = "smart" | "size" | "played";
const SHOWN_AT_FIRST = 10;

function sortGames(games: GameStorage[], sort: GameSort): GameStorage[] {
  if (sort === "smart") return games; // Rust ranks size × idle time
  const copy = [...games];
  if (sort === "size") copy.sort((a, b) => (b.sizeBytes ?? -1) - (a.sizeBytes ?? -1));
  else copy.sort((a, b) => (a.lastPlayedAt ?? 0) - (b.lastPlayedAt ?? 0));
  return copy;
}

function MiniCover({ path, title }: { path: string | null; title: string }) {
  const src = assetUrl(path);
  return (
    <span className="grid h-[42px] w-7 shrink-0 place-items-center overflow-hidden rounded-sm border border-hairline bg-elevated">
      {src ? (
        <img src={src} alt="" width={28} height={42} loading="lazy" decoding="async" draggable={false} className="size-full object-cover" title={title} />
      ) : (
        <Gamepad2 className="size-3.5 text-faint" aria-hidden />
      )}
    </span>
  );
}

function GamesPanel({ className }: { className?: string }) {
  const t = useT();
  const st = t.maintenance.storage;
  const games = useSystem((s) => s.games);
  const library = useLibrary((s) => s.games);
  const cloudGames = useCloud((s) => s.games);
  useCloudGames();
  const [sort, setSort] = useState<GameSort>("smart");
  const [all, setAll] = useState(false);

  const backedUp = new Set((cloudGames ?? []).filter((g) => g.lastBackupAt !== null || g.snapshotCount > 0).map((g) => g.gameId));
  const inLibrary = new Map(library.map((g) => [g.id, g]));
  const sorted = games ? sortGames(games, sort) : [];
  const shown = all ? sorted : sorted.slice(0, SHOWN_AT_FIRST);
  const largest = Math.max(1, ...sorted.map((g) => g.sizeBytes ?? 0));
  const openFolder = (id: string) =>
    ipc.library.openFolder(id).catch((e: unknown) => notify({ tone: "error", title: t.maintenance.notices.folderOpenFailed, message: errorMessage(e) }));

  return (
    <Panel className={className}>
      <PanelHeader
        title={st.gamesTitle}
        aside={<Segmented label={t.library.sortBy} options={st.sorts} value={sort} onChange={setSort} />}
      />
      {games === null ? (
        <p className="px-5 pt-2 pb-5 text-[13px] text-muted-foreground">{st.gamesMeasuring}</p>
      ) : games.length === 0 ? (
        <p className="px-5 pt-2 pb-5 text-[13px] text-muted-foreground">{st.noGames}</p>
      ) : (
        <div className="px-2 pt-2 pb-3 @5xl:tall:min-h-0 @5xl:tall:flex-1 @5xl:tall:overflow-y-auto">
          <table className="w-full table-fixed text-[13px]">
            <thead>
              <tr className="text-left text-[12px] text-faint">
                <th className="px-3 pb-2 font-normal">{st.colGame}</th>
                <th className="w-[56px] px-2 pb-2 font-normal">{st.colDrive}</th>
                <th className="w-[148px] px-2 pb-2 font-normal">{st.colSize}</th>
                <th className="w-[112px] px-1 pb-2" aria-label={st.colAction} />
              </tr>
            </thead>
            <tbody>
              {shown.map((g) => {
                const playtime = formatPlaytime(playtimeOfPlayed(inLibrary.get(g.gameId)));
                return (
                  <tr key={g.gameId} className="border-t border-hairline">
                    <td className="px-3 py-2" title={g.installDir}>
                      <div className="flex items-center gap-3">
                        <MiniCover path={g.coverPath} title={g.title} />
                        <div className="min-w-0 flex-1">
                          <p className="flex items-center gap-2">
                            <span className="truncate text-foreground">{g.title}</span>
                            {backedUp.has(g.gameId) ? (
                              <Badge size="sm">
                                <CloudCheck aria-hidden />
                                {st.backedUp}
                              </Badge>
                            ) : null}
                          </p>
                          <p className="mt-0.5 truncate text-[12px] text-muted-foreground">
                            {formatLastPlayed(g.lastPlayedAt)}
                            {playtime ? (
                              <>
                                <Dot />
                                <span className="numeric"><Figure>{playtime}</Figure></span>
                              </>
                            ) : null}
                          </p>
                        </div>
                      </div>
                    </td>
                    <td className="numeric px-2 py-2 text-muted-foreground">{g.drive ? mountLabel(g.drive) : "—"}</td>
                    <td className="px-2 py-2">
                      {g.sizeBytes === null ? (
                        <span className="text-faint">{st.noFolder}</span>
                      ) : (
                        <div className="flex items-center gap-2">
                          <span className="numeric w-[64px] shrink-0 text-foreground"><Figure>{formatBytes(g.sizeBytes)}</Figure></span>
                          <span aria-hidden className="h-1.5 min-w-0 flex-1 overflow-hidden rounded-full bg-track">
                            <span
                              className="block h-full origin-left rounded-full bg-brand/80"
                              style={{ transform: `scaleX(${g.sizeBytes / largest})` }}
                            />
                          </span>
                        </div>
                      )}
                    </td>
                    <td className="px-1 py-1 text-right whitespace-nowrap">
                      <MoveGameIconButton gameId={g.gameId} folderMissing={g.sizeBytes === null} />
                      <Button size="icon" variant="ghost" aria-label={st.openGameFolder(g.title)} title={st.openFolder} onClick={() => void openFolder(g.gameId)}>
                        <FolderOpen aria-hidden />
                      </Button>
                      <UninstallIconButton gameId={g.gameId} />
                    </td>
                  </tr>
                );
              })}
            </tbody>
          </table>
          {sorted.length > SHOWN_AT_FIRST ? (
            <div className="mt-2 flex justify-center">
              <Button size="sm" variant="ghost" className="tabular-nums" onClick={() => setAll((v) => !v)}>
                {all ? st.showLess : st.showAll(sorted.length)}
              </Button>
            </div>
          ) : null}
        </div>
      )}
    </Panel>
  );
}

// ── Folder analyser ───────────────────────────────────────────────────────

function FolderPanel({ ref, className }: { ref: RefObject<HTMLElement | null>; className?: string }) {
  const t = useT();
  const st = t.maintenance.storage;
  const scan = useFolders((s) => s.scan);
  const busy = useFolders((s) => s.busy);
  // What shows while a folder is read: only for a reading that lasts, so a small folder opens without a flash.
  const reading = useSteady(busy);
  const progress = useFolders((s) => s.progress);
  const selected = useFolders((s) => s.selected);
  const drives = useSystem((s) => s.drives) ?? [];
  const [showHidden, setShowHidden] = useState(false);
  /** The panel is the page's end: with a shorter list the page would end sooner and the switch would leave the pointer. */
  const [held, setHeld] = useState(0);

  const pick = async () => {
    const path = await dialogs.pickFolder(st.pickFolder);
    if (path) analyseFolder(path);
  };

  const open = (path: string) =>
    ipc.storage.openFolder(path).catch((e: unknown) => notify({ tone: "error", title: t.maintenance.notices.folderOpenFailed, message: errorMessage(e) }));

  const { shown, hiddenCount } = visibleEntries(scan?.entries ?? [], showHidden);
  const largest = Math.max(1, ...shown.map((e) => e.bytes));
  const crumbs = scan ? breadcrumbs(scan.path) : [];

  return (
    <Panel
      ref={ref}
      tabIndex={-1}
      aria-label={st.folderTitle}
      style={{ "--held": `${held}px` } as CSSProperties}
      className={cn("outline-none focus-visible:ring-2 focus-visible:ring-ring @max-5xl:min-h-(--held)", className)}
    >
      <ScanBeam active={reading} />
      <PanelHeader
        className="flex-wrap"
        title={st.folderTitle}
        aside={
          <span className="flex flex-wrap items-center justify-end gap-2">
            {drives.length > 1 && selected !== null ? (
              <Segmented
                label={st.drives}
                options={Object.fromEntries(drives.map((d) => [d.mount, mountLabel(d.mount)]))}
                value={selected}
                onChange={(mount) => {
                  setHeld(ref.current?.offsetHeight ?? 0);
                  selectDrive(mount);
                }}
              />
            ) : null}
            <Button size="sm" disabled={busy} onClick={() => void pick()}>
              {st.chooseFolder}
            </Button>
          </span>
        }
      />
      <div className="flex min-h-0 flex-1 flex-col px-5 pt-1 pb-5">
        {reading ? (
          <ScanProgressLine progress={progress} onCancel={cancelFolderScan} />
        ) : scan === null ? (
          <p className="max-w-[52ch] text-[13px] leading-relaxed text-muted-foreground">
            {selected === null ? st.drivesReading : st.folderIntro}
          </p>
        ) : null}

        {scan !== null ? (
          <div className={cn("flex min-h-0 flex-1 flex-col", reading ? "mt-4 opacity-50 transition-opacity" : "transition-opacity")}>
            <div className="flex items-center gap-1.5">
              <Button size="icon" variant="ghost" aria-label={st.parent} title={st.parent} disabled={busy || scan.parent === null} onClick={() => scan.parent && analyseFolder(scan.parent)}>
                <ArrowUp aria-hidden />
              </Button>
              {crumbs.length > 0 ? (
                <nav aria-label={st.path} className="min-w-0 flex-1">
                  <ol className="flex flex-wrap items-center gap-x-0.5 text-[13px] select-text">
                    {crumbs.map((c, i) => {
                      const last = i === crumbs.length - 1;
                      return (
                        <li key={c.path} className="flex min-w-0 items-center gap-0.5">
                          {i > 0 ? <ChevronRight className="size-3.5 shrink-0 text-faint" aria-hidden /> : null}
                          {last ? (
                            <span className="truncate font-medium text-foreground" aria-current="page">
                              {c.label}
                            </span>
                          ) : (
                            <button
                              type="button"
                              disabled={busy}
                              onClick={() => analyseFolder(c.path)}
                              className="numeric truncate rounded px-1 text-muted-foreground outline-none hover:text-foreground hover:underline focus-visible:ring-2 focus-visible:ring-ring disabled:no-underline"
                            >
                              {c.label}
                            </button>
                          )}
                        </li>
                      );
                    })}
                  </ol>
                </nav>
              ) : (
                <p className="min-w-0 flex-1 truncate text-[13px] text-foreground select-text" title={scan.path}>
                  {scan.path}
                </p>
              )}
              <Button size="icon" variant="ghost" aria-label={st.openThisInExplorer} title={st.openInExplorer} onClick={() => void open(scan.path)}>
                <FolderOpen aria-hidden />
              </Button>
            </div>
            <p className="mt-1 pl-1 text-[12px] text-muted-foreground">
              <Rich
                text={st.filesLine}
                values={{
                  size: <span className="numeric text-foreground"><Figure>{formatBytes(scan.totalBytes)}</Figure></span>,
                  count: <span className="tabular-nums">{formatCount(scan.totalFiles)}</span>,
                }}
              />
            </p>
            {scan.cancelled ? <p className="mt-2 text-[12px] text-warning">{st.cancelled}</p> : null}
            {shown.length === 0 && hiddenCount === 0 ? (
              <p className="mt-4 text-[13px] text-muted-foreground">{st.emptyFolder}</p>
            ) : (
              <ul className="mt-3 flex max-h-[560px] flex-col gap-1 overflow-y-auto @5xl:tall:max-h-none @5xl:tall:min-h-0 @5xl:tall:flex-1">
                {shown.map((entry) => (
                  <li key={`${entry.path}-${entry.isDir}`} className="relative shrink-0 overflow-hidden rounded-lg">
                    <span
                      aria-hidden
                      className="absolute inset-y-0 left-0 w-full origin-left bg-brand/[0.09]"
                      style={{ transform: `scaleX(${entry.bytes / largest})` }}
                    />
                    <div className="relative flex items-center gap-2.5 px-3 py-1.5">
                      {entry.isDir ? (
                        <button
                          type="button"
                          disabled={busy}
                          onClick={() => analyseFolder(entry.path)}
                          className="min-w-0 flex-1 truncate rounded text-left text-[13px] text-foreground outline-none hover:underline focus-visible:ring-2 focus-visible:ring-ring disabled:no-underline"
                          title={st.drillIn(entry.name, formatCount(entry.files))}
                        >
                          {entry.name}
                        </button>
                      ) : (
                        <span className="min-w-0 flex-1 truncate text-[13px] text-muted-foreground">{entry.name}</span>
                      )}
                      <span className="numeric w-[46px] shrink-0 text-right text-[12px] text-muted-foreground">
                        {scan.totalBytes > 0 ? formatPercent(entry.bytes / scan.totalBytes) : "—"}
                      </span>
                      <span className="numeric w-[68px] shrink-0 text-right text-[13px] text-foreground"><Figure>{formatBytes(entry.bytes)}</Figure></span>
                      {entry.isDir ? (
                        <Button size="icon" variant="ghost" aria-label={st.openEntry(entry.name)} title={st.openInExplorer} className="size-7" onClick={() => void open(entry.path)}>
                          <FolderOpen aria-hidden />
                        </Button>
                      ) : (
                        <span className="size-7 shrink-0" />
                      )}
                    </div>
                  </li>
                ))}
                {hiddenCount > 0 ? (
                  <li className="shrink-0">
                    <button
                      type="button"
                      aria-expanded={showHidden}
                      onClick={() => setShowHidden((v) => !v)}
                      className="flex w-full items-center gap-2 rounded-lg px-3 py-1.5 text-left text-[12px] text-faint outline-none hover:bg-elevated/50 hover:text-muted-foreground focus-visible:ring-2 focus-visible:ring-ring"
                    >
                      <ChevronDown className={cn("size-3.5 shrink-0 transition-transform", showHidden && "rotate-180")} aria-hidden />
                      {showHidden ? st.hideHidden : st.showHidden(hiddenCount)}
                    </button>
                  </li>
                ) : null}
              </ul>
            )}
            {scan.more > 0 || scan.skipped > 0 ? (
              <p className="mt-3 text-[12px] text-faint">
                {scan.more > 0 ? st.more(scan.more) : ""}
                {scan.skipped > 0 ? st.skipped(scan.skipped) : ""}
              </p>
            ) : null}
          </div>
        ) : null}
      </div>
    </Panel>
  );
}

function ScanProgressLine({ progress, onCancel }: { progress: StorageScanProgress | null; onCancel: () => void }) {
  const st = useT().maintenance.storage;
  const ratio = progress && progress.total > 0 ? progress.done / progress.total : null;
  return (
    <div className="flex items-center gap-3" aria-live="polite">
      <VantaLoader size={16} className="shrink-0" />
      <div className="min-w-0 flex-1">
        <div className="flex items-baseline gap-2 text-[12px] text-muted-foreground">
          <span className="truncate">{progress ? progress.current : st.listing}</span>
          {progress ? (
            <span className="tabular-nums ml-auto shrink-0">
              {progress.done}/{progress.total}
            </span>
          ) : null}
        </div>
        <ProgressBar className="mt-1.5" size="sm" label={st.folderTitle} value={ratio} />
      </div>
      <Button size="sm" variant="ghost" onClick={onCancel}>
        <X aria-hidden />
        {st.stop}
      </Button>
    </div>
  );
}
