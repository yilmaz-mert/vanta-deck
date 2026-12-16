import { ChevronDown, CircleStop, CloudDownload, CloudUpload, EyeOff, Undo2, FolderSearch, HardDriveDownload, History, Settings2, Unlink } from "lucide-react";
import { type ReactNode, useEffect, useState } from "react";
import {
  backupAll,
  backupGame,
  cancelAllBackups,
  formatAgo,
  formatDateTime,
  loadCloudGames,
  mutateCloudGame,
  scanRemote,
  useCloud,
} from "@/app/cloud";
import { formatBytes, useLibrary } from "@/app/library";
import { notify } from "@/app/notices";
import { useUiStore } from "@/app/ui-store";
import { VantaLoader } from "@/components/brand/VantaLoader";
import { GameCover } from "@/components/game/GameCover";
import { Button } from "@/components/ui/button";
import { EmptyState } from "@/components/ui/empty-state";
import { Select } from "@/components/ui/select";
import { PageHeader } from "@/components/ui/page-header";
import { Panel, PanelHeader } from "@/components/ui/panel";
import { ProgressBar } from "@/components/ui/progress-bar";
import { StatusDot } from "@/components/ui/status-dot";
import { isActivePhase } from "@/lib/cloud-sync";
import { type BulkProgress, type CloudGame, ipc, type UnmatchedBackup } from "@/lib/tauri";
import { getT, useT } from "@/i18n";
import { Rich } from "@/i18n/rich";
import { cn } from "@/lib/utils";
import { ArchivesPanel } from "./ArchivesPanel";
import { ConnectGuide } from "./ConnectGuide";
import { BackupButton, CELL, JobBar, ROW_GRID, SaveStateLabel, SnapshotSlots } from "./parts";
import { type RestoreRequest, RestoreDialog } from "./RestoreDialog";

export function CloudSavePage() {
  const t = useT().cloud;
  const status = useCloud((s) => s.status);
  const load = useCloud((s) => s.load);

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
      <GamesPanel />
      <ArchivesPanel />
      <UnmatchedPanel />
      <IgnoredPanel />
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
  const run = async (kind: "all" | "scan") => {
    setRunning(kind);
    await (kind === "all" ? backupAll() : scanRemote());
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
          {running === "all" ? <VantaLoader tone="mono" /> : <CloudUpload />}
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

function GamesPanel() {
  const p = useT().cloud.page;
  const games = useCloud((s) => s.games);
  const libraryCount = useLibrary((s) => s.games.length);
  const navigate = useUiStore((s) => s.navigate);

  if (games === null) return null;
  if (libraryCount === 0) {
    return (
      <EmptyState
        className="mt-3"
        icon={History}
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
  const unlocated = followed.filter((g) => g.paths.length === 0);
  return (
    <>
      <Panel className="mt-3">
        <PanelHeader
          icon={CloudUpload}
          title={p.backedUpGames}
          aside={
            <span className="text-[12px] text-muted-foreground">
              <Rich text={p.located(located.length)} values={{ count: <span className="numeric text-foreground">{located.length}</span> }} />
            </span>
          }
        />
        {located.length === 0 ? (
          <p className="max-w-[68ch] px-5 pt-1 pb-5 text-[13px] leading-relaxed text-muted-foreground">
            {p.noneLocated}
          </p>
        ) : (
          <ul className="px-3 pb-3">
            {located.map((g) => (
              <GameRow key={g.gameId} game={g} />
            ))}
          </ul>
        )}
      </Panel>
      {unlocated.length > 0 ? <UnlocatedPanel games={unlocated} /> : null}
    </>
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

  return (
    <li className={cn(ROW_GRID, "rounded-xl px-2 py-2.5 hover:bg-elevated")}>
      <button
        type="button"
        onClick={() => openGame(game.gameId)}
        className={cn(CELL.name, "flex items-center gap-3 rounded-lg text-left outline-none focus-visible:ring-2 focus-visible:ring-ring")}
      >
        {cover ? <GameCover game={cover} className="w-9 shrink-0 rounded-md border border-hairline" /> : null}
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
      <div className={CELL.status}>
        <SaveStateLabel state={game.state} job={job} />
        {active ? <JobBar job={job} /> : null}
        {!active && game.lastError ? (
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

function UnlocatedPanel({ games }: { games: CloudGame[] }) {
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
    <Panel className="mt-3">
      <PanelHeader
        icon={FolderSearch}
        title={p.unlocatedTitle}
        aside={<span className="numeric text-[12px] text-muted-foreground">{games.length}</span>}
      />
      <p className="max-w-[72ch] px-5 pt-1 text-[13px] leading-relaxed text-muted-foreground">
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
    </Panel>
  );
}

function setIgnored(game: CloudGame, ignored: boolean) {
  return mutateCloudGame(getT().cloud.page.updateFailed(game.title), () => ipc.cloud.setGameIgnored(game.gameId, ignored));
}

/** Ignored games, collapsed at the bottom of the page. */
function IgnoredPanel() {
  const games = useCloud((s) => s.games);
  const p = useT().cloud.page;
  const ignored = games?.filter((g) => g.ignored) ?? [];
  if (ignored.length === 0) return null;
  return (
    <Panel className="mt-3">
      <details className="group">
        <summary className="flex cursor-pointer list-none items-center gap-2 rounded-xl px-5 py-4 text-[13px] font-medium text-foreground outline-none focus-visible:ring-2 focus-visible:ring-ring">
          <ChevronDown className="size-4 text-faint transition-transform group-open:rotate-180" aria-hidden />
          <Rich text={p.ignoredGames} values={{ count: <span className="numeric">{ignored.length}</span> }} />
        </summary>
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
      </details>
    </Panel>
  );
}

// ── Unmatched cloud backups ───────────────────────────────────────────────

function UnmatchedPanel() {
  const p = useT().cloud.page;
  const unmatched = useCloud((s) => s.unmatched);
  const [request, setRequest] = useState<RestoreRequest | null>(null);
  if (unmatched.length === 0) return null;
  return (
    <Panel className="mt-3">
      <PanelHeader icon={Unlink} title={p.unmatchedTitle} />
      <p className="max-w-[72ch] px-5 pt-1 text-[13px] leading-relaxed text-muted-foreground">
        {p.unmatchedBody}
      </p>
      <ul className="px-5 pt-2 pb-3">
        {unmatched.map((u) => (
          <UnmatchedRow key={u.gameId} backup={u} onRestore={setRequest} />
        ))}
      </ul>
      <RestoreDialog request={request} onClose={() => setRequest(null)} />
    </Panel>
  );
}

function UnmatchedRow({ backup, onRestore }: { backup: UnmatchedBackup; onRestore: (r: RestoreRequest) => void }) {
  const p = useT().cloud.page;
  const games = useLibrary((s) => s.games);
  const [target, setTarget] = useState(backup.suggestedGameId ?? "");
  const targetGame = games.find((g) => g.id === target);
  const selectId = `unmatched-${backup.gameId}`;
  return (
    <li className="flex flex-wrap items-center gap-3 border-b border-hairline py-3 last:border-b-0">
      <div className="min-w-0 flex-1">
        <p className="truncate text-[13px] font-medium text-foreground">{backup.title}</p>
        <p className="mt-0.5 text-[12px] text-muted-foreground">
          <Rich
            text={p.unmatchedMeta(backup.snapshotCount)}
            values={{
              count: <span className="numeric">{backup.snapshotCount}</span>,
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
      <Button
        size="sm"
        disabled={!targetGame}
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
    </li>
  );
}
