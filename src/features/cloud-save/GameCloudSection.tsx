import { CloudUpload, EyeOff, FilePlus2, FolderPlus, FolderSearch, HardDriveDownload, Search, Trash2 } from "lucide-react";
import { type FormEvent, type ReactNode, useEffect, useRef, useState } from "react";
import { backupGame, formatAgo, formatDateTime, mutateCloudGame, saveErrorText, useCloud } from "@/app/cloud";
import { formatBytes } from "@/app/library";
import { notify } from "@/app/notices";
import { useUiStore } from "@/app/ui-store";
import { VantaLoader } from "@/components/brand/VantaLoader";
import { Button } from "@/components/ui/button";
import { ColophonGroup, ColophonLine } from "@/components/ui/colophon";
import { Dialog, DialogBody, DialogContent } from "@/components/ui/dialog";
import { Figure } from "@/components/ui/figure";
import { Input } from "@/components/ui/input";
import { Panel, PanelHeader } from "@/components/ui/panel";
import { StatusDot } from "@/components/ui/status-dot";
import { Switch } from "@/components/ui/switch";
import { getT, useT } from "@/i18n";
import { Rich } from "@/i18n/rich";
import { isActivePhase } from "@/lib/cloud-sync";
import { shortSavePath, storeSaveOfPaths } from "@/lib/stores";
import { type CloudGame, type CloudGameDetail, dialogs, errorMessage, ipc, type Snapshot } from "@/lib/tauri";
import { useSteady } from "@/lib/use-steady";
import { cn } from "@/lib/utils";
import { lostText } from "./connect-view";
import { BackupButton, Glow, JobBar, SaveStateLabel, SnapshotSlots, useAskedFor } from "./parts";
import { type RestoreRequest, RestoreDialog } from "./RestoreDialog";

/**
 * The last detail seen per game, for this session: a game opened again shows
 * it at once and refreshes it in place, instead of a placeholder that grows
 * into two panels and pushes the page below it down.
 */
const lastDetail = new Map<string, CloudGameDetail>();

/** Live detail of one game; refetches whenever Rust reports a cloud change. */
function useCloudDetail(gameId: string) {
  const revision = useCloud((s) => s.revision);
  const [detail, setDetail] = useState<CloudGameDetail | null>(() => lastDetail.get(gameId) ?? null);
  const [failed, setFailed] = useState(false);

  useEffect(() => {
    let cancelled = false;
    ipc.cloud
      .gameDetail(gameId)
      .then((d) => {
        lastDetail.set(gameId, d);
        if (!cancelled) {
          setDetail(d);
          setFailed(false);
        }
      })
      .catch(() => !cancelled && setFailed(true));
    return () => {
      cancelled = true;
    };
  }, [gameId, revision]);

  const apply = (game: CloudGame) =>
    setDetail((d) => {
      if (!d) return d;
      const next = { ...d, game };
      lastDetail.set(gameId, next);
      return next;
    });
  return { detail, failed, apply };
}

/**
 * The game detail's Cloud Save: a summary panel (beside "Oynama") and, for
 * the page's colophon below it, the lines about save locations and versions
 * (`null` without them). Rendered inside the detail view's 12-column grid.
 * `children` are always in the same place, so they stay mounted and still
 * while the answer loads.
 */
export function GameCloudSection({ gameId, running, children }: { gameId: string; running: boolean; children: (saves: ReactNode) => ReactNode }) {
  const t = useT().cloud;
  const status = useCloud((s) => s.status);
  const { detail, failed, apply } = useCloudDetail(gameId);
  // "Yükleniyor" only when it lasts: a quick answer shows no text that is gone a moment later.
  const slow = useSteady(!detail || !status);

  const full = detail && status?.connected && !detail.game.ignored ? { detail, status } : null;

  return (
    <>
      {full ? (
        <SummaryPanel game={full.detail.game} snapshots={full.detail.snapshots} keep={full.status.settings.keepCount} onChange={apply} />
      ) : detail?.game.ignored ? (
        // An excluded (online) game shows one quiet line, connected or not.
        <IgnoredRow gameId={gameId} onChange={apply} />
      ) : status && !status.connected && (detail || failed) ? (
        <NotConnectedPanel game={detail?.game} onChange={apply} />
      ) : (
        // As tall as the summary that replaces it: what stands below it does not move.
        <Panel className={cn("col-span-12 @3xl:col-span-5", !failed && "min-h-48")}>
          <PanelHeader title={t.title} />
          <p className={cn("px-5 pt-2 pb-5 text-[13px] text-muted-foreground", !failed && !slow && "invisible")}>
            {failed ? t.game.unreadable : t.game.loading}
          </p>
        </Panel>
      )}
      {children(full ? <SaveLines game={full.detail.game} snapshots={full.detail.snapshots} running={running} onChange={apply} /> : null)}
    </>
  );
}

function IgnoredRow({ gameId, onChange }: { gameId: string; onChange: (g: CloudGame) => void }) {
  const g = useT().cloud.game;
  const [busy, setBusy] = useState(false);
  const enable = async () => {
    setBusy(true);
    const updated = await mutateCloudGame(getT().cloud.game.enableFailed, () => ipc.cloud.setGameIgnored(gameId, false));
    setBusy(false);
    if (updated) onChange(updated);
  };

  return (
    <Panel data-cloud-ignored className="col-span-12">
      <div className="flex flex-wrap items-center gap-x-3 gap-y-2 px-5 py-3">
        <StatusDot tone="idle" />
        <p className="min-w-0 flex-1 text-[13px] text-muted-foreground">{g.ignoredLine}</p>
        <Button size="sm" variant="ghost" disabled={busy} onClick={() => void enable()}>
          {g.enable}
        </Button>
      </div>
    </Panel>
  );
}

/** For online games: no save to back up, so leave the lists in one click. */
function IgnoreButton({ gameId, onChange }: { gameId: string; onChange: (g: CloudGame) => void }) {
  const g = useT().cloud.game;
  const [busy, setBusy] = useState(false);
  const ignore = async () => {
    setBusy(true);
    const updated = await mutateCloudGame(getT().cloud.game.ignoreFailed, () => ipc.cloud.setGameIgnored(gameId, true));
    setBusy(false);
    if (updated) onChange(updated);
  };

  return (
    <Button
      size="sm"
      variant="ghost"
      disabled={busy}
      title={g.ignoreTitle}
      onClick={() => void ignore()}
    >
      <EyeOff />
      {g.ignore}
    </Button>
  );
}

function NotConnectedPanel({ game, onChange }: { game: CloudGame | undefined; onChange: (g: CloudGame) => void }) {
  const t = useT().cloud;
  const lost = useCloud((s) => (s.status?.connectionLost ? lostText(s.status.settings) : null));
  const navigate = useUiStore((s) => s.navigate);
  return (
    <Panel className="col-span-12 @3xl:col-span-5">
      <PanelHeader
        title={t.title}
        aside={
          <span className="flex items-center gap-2 text-[12px] text-muted-foreground">
            <StatusDot tone="idle" />
            {lost ? t.game.connectionLost : t.game.notConnected}
          </span>
        }
      />
      <div className="flex flex-1 flex-col px-5 pt-2 pb-5">
        <p className="text-[13px] leading-relaxed text-muted-foreground">
          {lost ? t.connect[lost] : t.game.notConnectedBody}
        </p>
        <div className="mt-auto flex flex-wrap gap-2 pt-4">
          <Button size="sm" onClick={() => navigate("cloud-save")}>
            <CloudUpload />
            {lost ? t.connect.reconnect : t.game.connect}
          </Button>
          {game && game.paths.length === 0 ? <IgnoreButton gameId={game.gameId} onChange={onChange} /> : null}
        </div>
      </div>
    </Panel>
  );
}

function SummaryPanel({
  game,
  snapshots,
  keep,
  onChange,
}: {
  game: CloudGame;
  snapshots: Snapshot[];
  keep: number;
  onChange: (g: CloudGame) => void;
}) {
  const m = useT();
  const t = m.cloud;
  const job = useCloud((s) => s.jobs[game.gameId]);
  const active = job ? isActivePhase(job.phase) : game.busy;
  const steady = useSteady(active);
  const latest = snapshots[0];
  const error = saveErrorText(game, m);

  const toggleAuto = async (enabled: boolean) => {
    const updated = await mutateCloudGame(getT().cloud.notices.settingFailed, () => ipc.cloud.setGameAuto(game.gameId, enabled));
    if (updated) onChange(updated);
  };

  return (
    <Panel className="col-span-12 @3xl:col-span-5">
      <PanelHeader title={t.title} aside={<SaveStateLabel game={game} job={steady || !active ? job : undefined} />} />
      <div className="flex flex-1 flex-col gap-4 px-5 pt-3 pb-5">
        <div className="flex items-end gap-4">
          <SnapshotSlots count={snapshots.length} keep={keep} size="lg" />
          <p className="pb-0.5 text-[12px] text-muted-foreground">
            <Rich
              text={t.game.onDrive(Math.min(snapshots.length, keep))}
              values={{
                count: <span className="tabular-nums text-[15px] text-foreground">{Math.min(snapshots.length, keep)}</span>,
                keep: <span className="tabular-nums">{keep}</span>,
              }}
            />
          </p>
        </div>
        {/* The bar lies in the text's place and an old error keeps its own: starting a backup moves nothing. */}
        <div className="grid items-center">
          {steady ? <JobBar job={job} className="col-start-1 row-start-1" /> : null}
          <p className={cn("col-start-1 row-start-1 text-[12px] text-muted-foreground", steady && "invisible")}>
            {latest ? (
              <Rich
                text={t.game.lastBackup}
                values={{
                  ago: <span className="tabular-nums text-foreground">{formatAgo(latest.createdAt)}</span>,
                  size: <span className="numeric"><Figure>{formatBytes(latest.sizeBytes)}</Figure></span>,
                }}
              />
            ) : (
              t.game.noBackupYet
            )}
          </p>
        </div>
        {error !== null ? (
          <p role="alert" className={cn("text-[12px] leading-relaxed break-words text-destructive", steady && "invisible")}>
            {error}
          </p>
        ) : null}
        <div className="mt-auto flex flex-wrap items-center gap-x-5 gap-y-3">
          <BackupButton
            gameId={game.gameId}
            title={game.title}
            job={job}
            active={active}
            size="sm"
            disabled={game.paths.length === 0}
            onBackup={() => void backupGame({ gameId: game.gameId, title: game.title })}
          >
            {t.game.backupNow}
          </BackupButton>
          <label className="flex items-center gap-2.5 text-[12px] text-muted-foreground">
            <Switch checked={game.autoBackup} onCheckedChange={(v) => void toggleAuto(v)} aria-label={t.game.autoLabel} />
            {t.game.auto}
          </label>
          {game.paths.length === 0 ? <IgnoreButton gameId={game.gameId} onChange={onChange} /> : null}
        </div>
      </div>
    </Panel>
  );
}

/** Where the saves are and the versions on Drive: two facts of the colophon, with what can be done to them. */
function SaveLines({
  game,
  snapshots,
  running,
  onChange,
}: {
  game: CloudGame;
  snapshots: Snapshot[];
  running: boolean;
  onChange: (g: CloudGame) => void;
}) {
  const t = useT();
  const g = t.cloud.game;
  const [busy, setBusy] = useState<string | null>(null);
  const [searching, setSearching] = useState(false);
  const [restore, setRestore] = useState<RestoreRequest | null>(null);
  const versions = useRef<HTMLElement>(null);
  const focus = useAskedFor(game.gameId, versions);

  const mutate = async (key: string, failure: string, action: () => Promise<CloudGame>) => {
    setBusy(key);
    const updated = await mutateCloudGame(failure, action);
    setBusy(null);
    if (updated) onChange(updated);
    return updated;
  };

  const detect = async () => {
    const n = getT().cloud.game;
    const updated = await mutate("detect", n.notFound, () => ipc.cloud.detectPaths(game.gameId, null));
    if (updated?.ignored) notify({ tone: "info", title: n.onlineIgnored });
    else if (updated?.manifestName) notify({ tone: "success", title: n.recordUsed(updated.manifestName) });
  };

  const add = async (kind: "folder" | "file") => {
    const path =
      kind === "folder" ? await dialogs.pickFolder(g.pickFolder) : await dialogs.pickFile(g.pickFile);
    if (path) await mutate("add", g.addFailed, () => ipc.cloud.addPath(game.gameId, path));
  };

  // The dates carry no year: which end is the newest is said.
  const versionsTerm = snapshots.length > 1 ? g.driveVersionsHeading : g.driveVersions;
  const targets = game.paths.flatMap((p) => (p.resolved ? [p.resolved] : []));

  return (
    <>
      <ColophonGroup>
        {game.manifestName ? <ColophonLine term={g.record}>{game.manifestName}</ColophonLine> : null}
        <ColophonLine term={g.locations}>
          {game.paths.length === 0 ? (
            <p className="max-w-[72ch] text-muted-foreground">{g.unknown}</p>
          ) : (
            <ul className="flex flex-col gap-2">
              {game.paths.map((p) => (
                <li key={p.template} className="group flex items-center gap-3">
                  {/* Its state at the end of the line; where the line is short, under it. */}
                  <div className="flex min-w-0 flex-1 items-center gap-x-6 @max-3xl:flex-col @max-3xl:items-stretch">
                    <p className="numeric min-w-0 truncate text-[12px] text-foreground select-text @max-3xl:wrap-anywhere @max-3xl:whitespace-normal" title={p.resolved ?? p.template}>
                      {shortSavePath(p.template) ?? p.template}
                    </p>
                    <p className="flex shrink-0 items-center gap-2 text-[12px] text-muted-foreground @3xl:ml-auto @max-3xl:leading-5">
                      <StatusDot tone={p.found ? "ok" : "idle"} />
                      <span>
                        {p.found ? g.found : g.missing}
                        {p.source === "manual" ? g.manual : null}
                      </span>
                    </p>
                  </div>
                  <Button
                    size="icon"
                    variant="ghost"
                    aria-label={g.removeOf(p.template)}
                    title={g.removeTitle}
                    disabled={busy !== null}
                    onClick={() => void mutate("remove", g.removeFailed, () => ipc.cloud.removePath(game.gameId, p.template))}
                    className="-my-1 opacity-60 group-hover:opacity-100 focus-visible:opacity-100"
                  >
                    <Trash2 />
                  </Button>
                </li>
              ))}
            </ul>
          )}
          {/* Two by two where they do not fit in one row, so no button is left alone on a second one. */}
          <div className="mt-2 flex flex-wrap gap-2 @max-4xl:grid @max-4xl:grid-cols-[auto_auto] @max-4xl:justify-start @max-4xl:justify-items-start">
            <Button size="sm" onClick={() => void detect()} disabled={busy !== null}>
              {busy === "detect" ? <VantaLoader tone="mono" /> : <FolderSearch />}
              {g.detect}
            </Button>
            <Button size="sm" variant="ghost" onClick={() => setSearching(true)} disabled={busy !== null}>
              <Search />
              {g.searchManifest}
            </Button>
            <Button size="sm" variant="ghost" onClick={() => void add("folder")} disabled={busy !== null}>
              <FolderPlus />
              {g.addFolder}
            </Button>
            <Button size="sm" variant="ghost" onClick={() => void add("file")} disabled={busy !== null}>
              <FilePlus2 />
              {g.addFile}
            </Button>
          </div>
        </ColophonLine>
      </ColophonGroup>

      <ColophonGroup>
        <ColophonLine term={versionsTerm}>
          <section ref={versions} aria-label={versionsTerm} className="relative">
            <Glow focus={focus} className="-inset-x-3 -inset-y-2" />
            {snapshots.length === 0 ? (
              <p className="max-w-[72ch] text-muted-foreground">{g.noVersions}</p>
            ) : (
              <ul className="flex flex-col gap-2">
                {snapshots.map((s, i) => (
                  <li key={s.id} className="flex items-center gap-3">
                    <span className={cn("w-[136px] shrink-0 truncate tabular-nums", i > 0 && "text-muted-foreground")}>{formatDateTime(s.createdAt)}</span>
                    <span className="numeric w-[72px] shrink-0 text-right text-[12px]"><Figure>{formatBytes(s.sizeBytes)}</Figure></span>
                    <span className="min-w-0 flex-1 truncate pl-3 text-[12px] text-faint tabular-nums">{g.files(s.fileCount)}</span>
                    <Button
                      size="sm"
                      variant="ghost"
                      className="-my-1"
                      disabled={running}
                      title={running ? g.runningNoRestore : undefined}
                      onClick={() =>
                        setRestore({
                          gameId: game.gameId,
                          title: game.title,
                          snapshotId: s.id,
                          createdAt: s.createdAt,
                          sizeBytes: s.sizeBytes,
                          fileCount: s.fileCount,
                          targets,
                          storeSave: storeSaveOfPaths(game.paths),
                        })
                      }
                    >
                      <HardDriveDownload />
                      {g.restore}
                    </Button>
                  </li>
                ))}
              </ul>
            )}
          </section>
        </ColophonLine>
      </ColophonGroup>
      <RestoreDialog request={restore} onClose={() => setRestore(null)} />
      <ManifestSearchDialog
        open={searching}
        initialQuery={game.manifestName ?? game.title}
        onClose={() => setSearching(false)}
        onPick={async (name) => {
          const updated = await mutate("detect", g.applyFailed, () => ipc.cloud.detectPaths(game.gameId, name));
          if (updated) setSearching(false);
        }}
      />
    </>
  );
}

/** Pick the right Ludusavi entry when the automatic match is wrong or missing. */
function ManifestSearchDialog({
  open,
  initialQuery,
  onClose,
  onPick,
}: {
  open: boolean;
  initialQuery: string;
  onClose: () => void;
  onPick: (name: string) => Promise<void>;
}) {
  const g = useT().cloud.game;
  const [query, setQuery] = useState(initialQuery);
  const [results, setResults] = useState<string[] | null>(null);
  const [searching, setSearching] = useState(false);
  const [error, setError] = useState<string | null>(null);

  const search = async (e: FormEvent) => {
    e.preventDefault();
    setSearching(true);
    setError(null);
    try {
      setResults(await ipc.cloud.searchManifest(query));
    } catch (err) {
      setError(errorMessage(err));
    } finally {
      setSearching(false);
    }
  };

  return (
    <Dialog open={open} onOpenChange={(next) => !next && onClose()}>
      <DialogContent
        size="sm"
        title={g.pickRecord}
        description={g.pickRecordHint}
      >
        <DialogBody className="flex flex-col gap-3">
          <form onSubmit={(e) => void search(e)} className="flex gap-2">
            <label htmlFor="manifest-query" className="sr-only">
              {g.gameName}
            </label>
            <Input id="manifest-query" value={query} onChange={(e) => setQuery(e.target.value)} autoComplete="off" />
            <Button type="submit" disabled={searching || query.trim() === ""}>
              {searching ? <VantaLoader tone="mono" /> : <Search />}
              {g.search}
            </Button>
          </form>
          {error ? (
            <p role="alert" className="text-[12px] text-destructive">
              {error}
            </p>
          ) : null}
          {results === null ? null : results.length === 0 ? (
            <p className="text-[13px] text-muted-foreground">{g.noMatch}</p>
          ) : (
            <ul className="flex flex-col">
              {results.map((name) => (
                <li key={name}>
                  <button
                    type="button"
                    onClick={() => void onPick(name)}
                    className="w-full rounded-lg px-3 py-2 text-left text-[13px] text-foreground outline-none hover:bg-elevated focus-visible:ring-2 focus-visible:ring-ring"
                  >
                    {name}
                  </button>
                </li>
              ))}
            </ul>
          )}
        </DialogBody>
      </DialogContent>
    </Dialog>
  );
}
