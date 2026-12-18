import { motion } from "framer-motion";
import { ChevronDown, CircleStop, CloudDownload, CloudUpload, EyeOff, Undo2, FolderSearch, HardDriveDownload, History, Link2, Search, Settings2, Trash2 } from "lucide-react";
import { Fragment, type ReactNode, useEffect, useRef, useState } from "react";
import {
  backupAll,
  backupGame,
  cancelAllBackups,
  formatAgo,
  formatDateTime,
  linkBackup,
  loadCloudGames,
  mutateCloudGame,
  scanRemote,
  useCloud,
} from "@/app/cloud";
import { formatBytes, formatPlaytime, useLibrary } from "@/app/library";
import { notify } from "@/app/notices";
import { useUiStore } from "@/app/ui-store";
import { VantaLoader } from "@/components/brand/VantaLoader";
import { GameCover } from "@/components/game/GameCover";
import { Button } from "@/components/ui/button";
import { BusyButton } from "@/components/ui/busy-button";
import { EmptyState } from "@/components/ui/empty-state";
import { Input } from "@/components/ui/input";
import { Select } from "@/components/ui/select";
import { PageHeader } from "@/components/ui/page-header";
import { Panel, PanelHeader } from "@/components/ui/panel";
import { ProgressBar } from "@/components/ui/progress-bar";
import { StatusDot } from "@/components/ui/status-dot";
import { isActivePhase } from "@/lib/cloud-sync";
import { type BulkProgress, type CloudGame, ipc, type UnmatchedBackup } from "@/lib/tauri";
import { useBriefly } from "@/lib/use-briefly";
import { getT, lower, useT } from "@/i18n";
import { Rich } from "@/i18n/rich";
import { useSteady } from "@/lib/use-steady";
import { cn } from "@/lib/utils";
import { ArchivesPanel } from "./ArchivesPanel";
import { ConnectGuide } from "./ConnectGuide";
import { type DeleteRequest, DeleteBackupDialog } from "./DeleteBackupDialog";
import { BackupButton, CELL, JobBar, ROW_GRID, SaveStateLabel, SnapshotSlots } from "./parts";
import { type RestoreRequest, RestoreDialog } from "./RestoreDialog";

export function CloudSavePage() {
  const t = useT().cloud;
  const status = useCloud((s) => s.status);
  const load = useCloud((s) => s.load);
  const [query, setQuery] = useState("");
  // A row asked for (after a link) is shown whatever was typed.
  const focusAt = useCloud((s) => s.focus?.at ?? null);
  const [seenFocus, setSeenFocus] = useState<number | null>(null);
  if (focusAt !== null && focusAt !== seenFocus) {
    setSeenFocus(focusAt);
    if (query !== "") setQuery("");
  }

  useEffect(() => {
    loadCloudGames();
  }, []);

  if (load === "offline") {
    return (
      <>
        <Header />
        <EmptyState
          className="mt-7"
          icon={CloudUpload}
          title={t.offlineTitle}
          description={t.offlineBody}
        />
      </>
    );
  }
  if (!status) return <Header />;
  if (!status.connected) {
    return (
      <>
        <Header />
        <ConnectGuide />
        <ArchivesPanel />
      </>
    );
  }
  return (
    <>
      <Header actions={<HeaderActions />} />
      <AccountStrip />
      <GamesPanel query={query} onQuery={setQuery} />
      <ArchivesPanel />
      <UnmatchedPanel />
      <IgnoredPanel query={query} />
    </>
  );
}

function Header({ actions }: { actions?: ReactNode }) {
  const t = useT().cloud;
  return (
    <PageHeader
      title={t.title}
      description={t.description}
      actions={actions}
    />
  );
}

function HeaderActions() {
  const p = useT().cloud.page;
  // Wherever it was started: here, the overview, the palette or the tray.
  const bulk = useCloud((s) => s.status?.backupAll ?? null);
  const [running, setRunning] = useState<"all" | "scan" | null>(null);
  const [backedUp, showBackedUp] = useBriefly();
  const run = async (kind: "all" | "scan") => {
    setRunning(kind);
    if (kind === "scan") await scanRemote();
    else if (await backupAll()) showBackedUp();
    setRunning(null);
  };
  return (
    <>
      <Button onClick={() => void run("scan")} disabled={running !== null}>
        {running === "scan" ? <VantaLoader tone="mono" /> : <CloudDownload />}
        {p.scanRemote}
      </Button>
      {bulk ? (
        <BulkRun bulk={bulk} />
      ) : (
        <Button variant="primary" onClick={() => void run("all")} disabled={running !== null}>
          {running === "all" || backedUp ? <VantaLoader tone="mono" done={running !== "all"} /> : <CloudUpload />}
          {p.backupAll}
        </Button>
      )}
    </>
  );
}

/** "Back up all" at work: how many games are done, and the button that stops it. */
function BulkRun({ bulk }: { bulk: BulkProgress }) {
  const p = useT().cloud.page;
  const [stopping, setStopping] = useState(false);
  const stop = async () => {
    setStopping(true);
    if (!(await cancelAllBackups())) setStopping(false);
  };
  return (
    <div className="flex items-center gap-3">
      <div className="w-32">
        <p className="mb-1.5 text-right text-[12px] text-muted-foreground" aria-live="polite">
          <Rich
            text={p.bulkProgress(bulk.total)}
            values={{
              done: <span className="numeric text-foreground">{bulk.done}</span>,
              total: <span className="numeric">{bulk.total}</span>,
            }}
          />
        </p>
        <ProgressBar size="sm" label={p.backupAll} value={bulk.total > 0 ? bulk.done / bulk.total : null} />
      </div>
      <Button onClick={() => void stop()} disabled={stopping}>
        {stopping ? <VantaLoader tone="mono" /> : <CircleStop />}
        {p.stopAll}
      </Button>
    </div>
  );
}

function AccountStrip() {
  const p = useT().cloud.page;
  const status = useCloud((s) => s.status);
  const openSettings = useUiStore((s) => s.openSettings);
  if (!status) return null;
  const { settings } = status;
  return (
    <Panel className="mt-7 flex-row flex-wrap items-center gap-x-10 gap-y-4 px-5 py-4">
      <Fact term={p.account}>
        <span className="flex items-center gap-2">
          <StatusDot tone="ok" />
          <span className="truncate">{status.accountEmail}</span>
        </span>
      </Fact>
      <Fact term={p.lastBackup}>
        <span className="numeric">{formatAgo(status.lastSyncAt)}</span>
      </Fact>
      <Fact term={p.onExit}>
        {settings.autoBackup ? (
          <Rich text={p.backupAfter} values={{ secs: <span className="numeric">{settings.backupDelaySecs}</span> }} />
        ) : (
          p.autoOff
        )}
      </Fact>
      <Fact term={p.kept}>
        <Rich text={p.perGame} values={{ count: <span className="numeric">{settings.keepCount}</span> }} />
      </Fact>
      <Button variant="ghost" size="sm" className="ml-auto" onClick={() => openSettings("cloud")}>
        <Settings2 />
        {p.settings}
      </Button>
    </Panel>
  );
}

function Fact({ term, children }: { term: string; children: ReactNode }) {
  return (
    <div className="min-w-0">
      <p className="text-[12px] text-faint">{term}</p>
      <p className="mt-1 text-[13px] text-foreground">{children}</p>
    </div>
  );
}

// ── Games ─────────────────────────────────────────────────────────────────

/** The games whose title contains what was typed, as in the library. */
function matching(games: CloudGame[], query: string): CloudGame[] {
  const needle = lower(query.trim());
  return needle === "" ? games : games.filter((g) => lower(g.title).includes(needle));
}

const isPending = (game: CloudGame) => game.state === "changed" || game.state === "neverBackedUp";

function GamesPanel({ query, onQuery }: { query: string; onQuery: (query: string) => void }) {
  const p = useT().cloud.page;
  const games = useCloud((s) => s.games);
  const libraryCount = useLibrary((s) => s.games.length);
  // Until the library is read, "no games" would be a guess.
  const libraryRead = useLibrary((s) => s.load !== "loading");
  const navigate = useUiStore((s) => s.navigate);
  // What waited for a backup when the page opened comes first, and stays there:
  // a row does not move away while its backup runs.
  const [first, setFirst] = useState<ReadonlySet<string> | null>(null);
  if (games !== null && first === null) setFirst(new Set(games.filter(isPending).map((g) => g.gameId)));

  if (games === null || !libraryRead) return null;
  if (libraryCount === 0) {
    return (
      <EmptyState
        className="mt-3"
        icon={History}
        art="backups"
        title={p.noGames}
        description={p.noGamesBody}
      >
        <Button className="mt-5" onClick={() => navigate("library")}>
          {p.openLibrary}
        </Button>
      </EmptyState>
    );
  }

  const followed = games.filter((g) => !g.ignored);
  const located = followed.filter((g) => g.paths.length > 0);
  // A game with versions on Drive is listed even before its saves are found here (a linked backup).
  const shown = (g: CloudGame) => g.paths.length > 0 || g.snapshotCount > 0;
  const listed = followed.filter(shown);
  const unlocated = matching(followed.filter((g) => !shown(g)), query);
  const found = matching(listed, query);
  const rows = [...found.filter((g) => first?.has(g.gameId)), ...found.filter((g) => !first?.has(g.gameId))];
  return (
    <>
      <Panel className="mt-3">
        <PanelHeader
          title={p.backedUpGames}
          aside={
            <div className="flex items-center gap-4">
              <span className="hidden text-[12px] text-muted-foreground @2xl:inline">
                <Rich text={p.located(located.length)} values={{ count: <span className="numeric text-foreground">{located.length}</span> }} />
              </span>
              <div className="relative w-[220px]">
                <Search className="pointer-events-none absolute top-1/2 left-2.5 size-3.5 -translate-y-1/2 text-faint" aria-hidden />
                <Input type="search" className="h-8 pl-8" aria-label={p.searchGames} placeholder={p.searchGames} value={query} onChange={(e) => onQuery(e.target.value)} />
              </div>
            </div>
          }
        />
        {listed.length === 0 ? (
          <p className="max-w-[68ch] px-5 pt-1 pb-5 text-[13px] leading-relaxed text-muted-foreground">
            {p.noneLocated}
          </p>
        ) : rows.length === 0 ? (
          <p className="px-5 pt-2 pb-5 text-[13px] text-muted-foreground">{p.noMatch}</p>
        ) : (
          <ul className="px-3 pt-1 pb-3">
            {rows.map((g) => (
              <GameRow key={g.gameId} game={g} />
            ))}
          </ul>
        )}
      </Panel>
      {unlocated.length > 0 ? <UnlocatedPanel games={unlocated} searching={query.trim() !== ""} startsOpen={listed.length === 0} /> : null}
    </>
  );
}

/**
 * A section that opens from its title. While the page is searched it is open:
 * what it holds is then a result, not a list to keep out of the way.
 */
function FoldPanel({ title, searching, startsOpen = false, children }: { title: ReactNode; searching: boolean; startsOpen?: boolean; children: ReactNode }) {
  const [open, setOpen] = useState(startsOpen);
  const shown = open || searching;
  return (
    <Panel className="mt-3">
      <button
        type="button"
        aria-expanded={shown}
        disabled={searching}
        onClick={() => setOpen(!open)}
        className="flex w-full items-center gap-2 rounded-[14px] px-5 py-4 text-left text-[13px] font-medium text-foreground outline-none focus-visible:ring-2 focus-visible:ring-ring"
      >
        <ChevronDown className={cn("size-4 shrink-0 text-faint transition-transform", shown && "rotate-180")} aria-hidden />
        {title}
      </button>
      {shown ? children : null}
    </Panel>
  );
}

const MAX_SLOTS = 12;

function GameRow({ game }: { game: CloudGame }) {
  const p = useT().cloud.page;
  const cover = useLibrary((s) => s.games.find((g) => g.id === game.gameId));
  const job = useCloud((s) => s.jobs[game.gameId]);
  const keep = useCloud((s) => s.status?.settings.keepCount ?? 5);
  const openGame = useUiStore((s) => s.openGame);
  const active = job ? isActivePhase(job.phase) : game.busy;
  const steady = useSteady(active);
  const focus = useCloud((s) => (s.focus?.gameId === game.gameId ? s.focus : null));
  const row = useRef<HTMLLIElement>(null);

  useEffect(() => {
    if (focus === null) return;
    // After the page's own scroll to the top, and once the list is laid out.
    const frame = window.requestAnimationFrame(() => {
      const calm = window.matchMedia("(prefers-reduced-motion: reduce)").matches;
      row.current?.scrollIntoView({ block: "center", behavior: calm ? "auto" : "smooth" });
    });
    return () => window.cancelAnimationFrame(frame);
  }, [focus]);

  return (
    <li ref={row} className={cn(ROW_GRID, "relative rounded-xl px-2 py-2.5 hover:bg-elevated")}>
      {/* Lights up once over the row: no size or place changes. */}
      {focus ? (
        <motion.span
          key={focus.at}
          aria-hidden
          className="pointer-events-none absolute inset-0 rounded-xl border border-brand bg-brand/10"
          initial={{ opacity: 0 }}
          animate={{ opacity: [0, 1, 1, 0] }}
          transition={{ duration: 1.8, times: [0, 0.12, 0.6, 1], ease: "easeOut" }}
        />
      ) : null}
      <button
        type="button"
        onClick={() => openGame(game.gameId)}
        className={cn(CELL.name, "flex items-center gap-3 rounded-sm text-left outline-none focus-visible:ring-2 focus-visible:ring-ring")}
      >
        {cover ? <GameCover game={cover} className="w-9 shrink-0 rounded-sm border border-hairline" /> : null}
        <span className="min-w-0">
          <span className="block truncate text-[13px] font-medium text-foreground">{game.title}</span>
          <span className="mt-0.5 block truncate text-[12px] text-muted-foreground">
            {game.localFiles > 0 ? (
              <Rich
                text={p.filesSize(game.localFiles)}
                values={{
                  files: <span className="numeric">{game.localFiles}</span>,
                  size: <span className="numeric">{formatBytes(game.localBytes)}</span>,
                }}
              />
            ) : (
              p.noLocalSaves
            )}
          </span>
        </span>
      </button>
      {/* In two rows (narrow pages) the state stands under the title, not under the cover. */}
      <div className={cn(CELL.status, cover && "pl-12 @2xl:pl-0")}>
        <SaveStateLabel state={game.state} job={steady || !active ? job : undefined} />
        {steady ? <JobBar job={job} /> : null}
        {!steady && game.lastError ? (
          <span className="truncate text-[12px] text-destructive" title={game.lastError}>
            {game.lastError}
          </span>
        ) : null}
      </div>
      <div className={CELL.versions}>
        {/* Past a dozen the slots no longer fit the column. */}
        {keep <= MAX_SLOTS ? (
          <SnapshotSlots count={game.snapshotCount} keep={keep} />
        ) : (
          <span className="numeric text-[12px] text-muted-foreground">
            {p.versionsOf(Math.min(game.snapshotCount, keep), keep)}
          </span>
        )}
        <span className="numeric text-[12px] text-faint">{game.lastBackupAt ? formatAgo(game.lastBackupAt) : p.noBackup}</span>
      </div>
      <BackupButton
        gameId={game.gameId}
        title={game.title}
        job={job}
        active={active}
        size="sm"
        className={CELL.action}
        disabled={game.state === "noFiles"}
        aria-label={p.backupOf(game.title)}
        onBackup={() => void backupGame({ gameId: game.gameId, title: game.title })}
      >
        {p.backup}
      </BackupButton>
    </li>
  );
}

function UnlocatedPanel({ games, searching, startsOpen }: { games: CloudGame[]; searching: boolean; startsOpen: boolean }) {
  const p = useT().cloud.page;
  const [finding, setFinding] = useState<string | null>(null);
  const find = async (game: CloudGame) => {
    setFinding(game.gameId);
    const updated = await mutateCloudGame(getT().cloud.page.notLocated(game.title), () =>
      ipc.cloud.detectPaths(game.gameId, null),
    );
    if (updated?.ignored) notify({ tone: "info", title: getT().cloud.page.onlineIgnored(game.title) });
    setFinding(null);
  };
  const openGame = useUiStore((s) => s.openGame);
  return (
    <FoldPanel
      searching={searching}
      startsOpen={startsOpen}
      title={
        <>
          {p.unlocatedTitle}
          <span className="numeric ml-auto text-[12px] font-normal text-muted-foreground">{games.length}</span>
        </>
      }
    >
      <p className="max-w-[72ch] px-5 text-[13px] leading-relaxed text-muted-foreground">
        {p.unlocatedBody}
      </p>
      <ul className="px-5 pt-2 pb-3">
        {games.map((g) => (
          <li key={g.gameId} className="flex items-center gap-3 border-b border-hairline py-2.5 last:border-b-0">
            <span className="min-w-0 flex-1 truncate text-[13px] text-foreground">{g.title}</span>
            <Button
              size="sm"
              variant="ghost"
              title={p.ignoreTitle}
              onClick={() => void setIgnored(g, true)}
            >
              <EyeOff />
              {p.ignore}
            </Button>
            <Button size="sm" variant="ghost" onClick={() => openGame(g.gameId)}>
              {p.addManually}
            </Button>
            <Button size="sm" onClick={() => void find(g)} disabled={finding !== null}>
              {finding === g.gameId ? <VantaLoader tone="mono" /> : <FolderSearch />}
              {p.findLocation}
            </Button>
          </li>
        ))}
      </ul>
    </FoldPanel>
  );
}

function setIgnored(game: CloudGame, ignored: boolean) {
  return mutateCloudGame(getT().cloud.page.updateFailed(game.title), () => ipc.cloud.setGameIgnored(game.gameId, ignored));
}

/** Ignored games, collapsed at the bottom of the page. */
function IgnoredPanel({ query }: { query: string }) {
  const games = useCloud((s) => s.games);
  const p = useT().cloud.page;
  const ignored = matching(games?.filter((g) => g.ignored) ?? [], query);
  if (ignored.length === 0) return null;
  return (
    <FoldPanel
      searching={query.trim() !== ""}
      // One text, so the spaces around the number survive the row's flex layout.
      title={
        <span>
          <Rich text={p.ignoredGames} values={{ count: <span className="numeric">{ignored.length}</span> }} />
        </span>
      }
    >
      <ul className="px-5 pb-3">
        {ignored.map((g) => (
          <li key={g.gameId} className="flex items-center gap-3 border-b border-hairline py-2.5 last:border-b-0">
            <span className="min-w-0 flex-1 truncate text-[13px] text-muted-foreground">{g.title}</span>
            <Button size="sm" variant="ghost" onClick={() => void setIgnored(g, false)}>
              <Undo2 />
              {p.undo}
            </Button>
          </li>
        ))}
      </ul>
    </FoldPanel>
  );
}

// ── Unmatched cloud backups ───────────────────────────────────────────────

function UnmatchedPanel() {
  const p = useT().cloud.page;
  const unmatched = useCloud((s) => s.unmatched);
  const [request, setRequest] = useState<RestoreRequest | null>(null);
  const [removal, setRemoval] = useState<DeleteRequest | null>(null);
  if (unmatched.length === 0 && removal === null) return null;
  return (
    <Panel className="mt-3">
      <PanelHeader title={p.unmatchedTitle} />
      <p className="max-w-[72ch] px-5 pt-1 text-[13px] leading-relaxed text-muted-foreground">
        {p.unmatchedBody}
      </p>
      <dl className="mt-2 grid max-w-[72ch] grid-cols-[auto_minmax(0,1fr)] gap-x-3 gap-y-1 px-5 text-[13px] leading-relaxed">
        {p.unmatchedHelp.map(({ term, text }) => (
          <Fragment key={term}>
            <dt className="font-medium text-foreground">{term}</dt>
            <dd className="text-muted-foreground">{text}</dd>
          </Fragment>
        ))}
      </dl>
      <ul className="px-5 pt-2 pb-3">
        {unmatched.map((u) => (
          <UnmatchedRow key={u.gameId} backup={u} onRestore={setRequest} onDelete={setRemoval} />
        ))}
      </ul>
      <RestoreDialog request={request} onClose={() => setRequest(null)} />
      <DeleteBackupDialog request={removal} onClose={() => setRemoval(null)} />
    </Panel>
  );
}

function UnmatchedRow({
  backup,
  onRestore,
  onDelete,
}: {
  backup: UnmatchedBackup;
  onRestore: (r: RestoreRequest) => void;
  onDelete: (r: DeleteRequest) => void;
}) {
  const p = useT().cloud.page;
  const games = useLibrary((s) => s.games);
  const [target, setTarget] = useState(backup.suggestedGameId ?? "");
  const [linking, setLinking] = useState(false);
  const targetGame = games.find((g) => g.id === target);
  const link = async () => {
    if (!targetGame) return;
    setLinking(true);
    // Linked, the row leaves the list (`vanta://cloud-changed`).
    await linkBackup({ gameId: targetGame.id, title: targetGame.title }, backup.gameId);
    setLinking(false);
  };
  const selectId = `unmatched-${backup.gameId}`;
  const played = backup.playtimeSecs ? formatPlaytime(backup.playtimeSecs) : null;
  return (
    <li className="flex flex-wrap items-center gap-3 border-b border-hairline py-3 last:border-b-0">
      <div className="min-w-0 flex-1">
        <p className="truncate text-[13px] font-medium text-foreground">{backup.title}</p>
        <p className="mt-0.5 text-[12px] text-muted-foreground">
          <Rich
            text={played ? `${p.unmatchedMeta(backup.snapshotCount)}, ${p.unmatchedPlayed}` : p.unmatchedMeta(backup.snapshotCount)}
            values={{
              count: <span className="numeric">{backup.snapshotCount}</span>,
              time: <span className="numeric">{played}</span>,
              date: <span className="numeric">{formatDateTime(backup.latestAt)}</span>,
              size: <span className="numeric">{formatBytes(backup.latestSizeBytes)}</span>,
            }}
          />
        </p>
      </div>
      <label htmlFor={selectId} className="sr-only">
        {p.restoreTarget(backup.title)}
      </label>
      <Select
        id={selectId}
        value={target}
        onValueChange={setTarget}
        className="w-[220px]"
        options={[{ value: "", label: p.pickGame }, ...games.map((g) => ({ value: g.id, label: g.title }))]}
      />
      <BusyButton
        size="sm"
        busy={linking}
        disabled={!targetGame || linking}
        title={targetGame ? p.linkTitle : p.pickFirst}
        icon={<Link2 />}
        onClick={() => void link()}
      >
        {p.link}
      </BusyButton>
      <Button
        size="sm"
        disabled={!targetGame || linking}
        title={targetGame ? p.restoreTitle : p.pickFirst}
        onClick={() =>
          targetGame &&
          onRestore({
            gameId: targetGame.id,
            title: targetGame.title,
            snapshotId: backup.latestSnapshotId,
            createdAt: backup.latestAt,
            sizeBytes: backup.latestSizeBytes,
            fileCount: null,
            targets: [],
            fromOtherRecord: backup.title,
          })
        }
      >
        <HardDriveDownload />
        {p.restore}
      </Button>
      <Button
        size="sm"
        variant="ghost"
        disabled={linking}
        title={p.deleteTitle}
        aria-label={p.deleteOf(backup.title)}
        onClick={() =>
          onDelete({ gameId: backup.gameId, title: backup.title, versions: backup.snapshotCount, bytes: backup.totalSizeBytes })
        }
      >
        <Trash2 />
        {p.deleteFromDrive}
      </Button>
    </li>
  );
}
