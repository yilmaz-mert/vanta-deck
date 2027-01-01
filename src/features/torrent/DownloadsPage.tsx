import { ArrowDown, ArrowRight, ArrowUp, Check, FileDown, FolderOpen, Gauge, Magnet, Pause, Play, RotateCcw, ShieldCheck, Trash2, Unlock } from "lucide-react";
import { type FormEvent, type ReactNode, useEffect, useRef, useState } from "react";
import { useLibrary } from "@/app/library";
import { notify } from "@/app/notices";
import { openVideos, useCanWatch } from "@/app/player";
import { formatEta, formatLimit, formatSize, loadTorrentSettings, previewTorrent, refreshCompleted, releaseTorrent, updateTorrentSettings, useDownloadSummary, useTorrents } from "@/app/torrents";
import { useUiStore } from "@/app/ui-store";
import { InkArt } from "@/components/brand/InkArt";
import { VantaLoader } from "@/components/brand/VantaLoader";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { KeyCombo } from "@/components/ui/kbd";
import { PageHeader } from "@/components/ui/page-header";
import { CARD, Panel } from "@/components/ui/panel";
import { ProgressBar } from "@/components/ui/progress-bar";
import { Select } from "@/components/ui/select";
import { SpeedSparkline } from "@/components/ui/speed-sparkline";
import { EpisodesDialog, VideosIcon } from "@/features/player";
import { getT, useT } from "@/i18n";
import { Dot, Dotted, Rich } from "@/i18n/rich";
import { type CompletedDownload, dialogs, errorMessage, events, ipc, IpcCallError, type TorrentRow } from "@/lib/tauri";
import { formatPercent, formatSpeed } from "@/lib/format";
import { wayOn } from "@/lib/auto-install-notice";
import { HISTORY_SECONDS, peaks } from "@/lib/speed-history";
import { neverLoaded, rowBarState, rowRatio } from "@/lib/torrent-summary";
import { cn } from "@/lib/utils";
import { PlanMark, PlanToggle } from "./AutoInstallParts";
import { CompletedDownloads } from "./CompletedDownloads";
import { classifyDrop, rejectionMessage } from "./drop";
import { DiskStrip } from "./DiskStrip";
import { InstallDialog } from "./InstallDialog";
import { holdsLibraryGame, sharesFolder } from "./library-game";
import { PieceMapBar } from "./PieceMapBar";
import { ReadyGameDialog } from "./ReadyGameDialog";
import { RemoveFilesDialog } from "./RemoveFilesDialog";
import { RunningFilmFoot } from "./RunningFilmFoot";

const isUnfinished = (row: TorrentRow) => row.status === "downloading" || row.status === "paused";

/** Takes a running download off the list, with or without its files. */
async function removeTorrent(row: TorrentRow, deleteFiles: boolean): Promise<boolean> {
  const { remove: r, torrent } = getT();
  const n = torrent.notices;
  try {
    await ipc.torrents.remove(row.id, deleteFiles);
    notify({ tone: "success", title: deleteFiles ? n.removedWithFiles : n.removed, message: row.name });
    return true;
  } catch (e) {
    // It is not a running download any more, only some of its files are still there.
    const left = e instanceof IpcCallError && (e.coded?.code === "torrent.filesLeft" || e.coded?.code === "torrent.filesKept");
    notify({ tone: "error", title: left ? n.filesLeft : deleteFiles ? r.download.failed : r.list.failed, message: errorMessage(e) });
    return left;
  }
}

/**
 * A `.torrent` file dropped on the page opens the same confirmation dialog as
 * "pick a file" (Rust re-checks the path and extension; nothing ever starts
 * without the user's confirmation). Anything else is refused politely.
 */
function useTorrentDrop(): boolean {
  const [dragging, setDragging] = useState(false);
  useEffect(() => {
    let off: (() => void) | undefined;
    let gone = false;
    void events
      .onFileDrop((e) => {
        if (e.kind === "hover") setDragging(true);
        else if (e.kind === "leave") setDragging(false);
        else {
          setDragging(false);
          const { torrent, rejected, extra } = classifyDrop(e.paths);
          if (rejected.length > 0) {
            notify({ tone: "error", title: getT().torrent.notices.onlyTorrents, message: rejectionMessage(rejected) });
          }
          if (extra > 0) notify({ tone: "info", title: getT().torrent.notices.manyDropped, message: getT().torrent.notices.manyDroppedHint });
          if (torrent) void previewTorrent({ kind: "file", path: torrent });
        }
      })
      .then((unlisten) => {
        if (gone) unlisten();
        else off = unlisten;
      });
    return () => {
      gone = true;
      off?.();
    };
  }, []);
  return dragging;
}

export function DownloadsPage() {
  const t = useT().torrent;
  const completed = useTorrents((s) => s.completed);
  // Only somebody who has never finished a download still has the firewall's question ahead.
  const firstAhead = useTorrents((s) => s.completed?.length === 0 && s.session.completed === 0);
  const [removing, setRemoving] = useState<TorrentRow | null>(null);
  const played = useLibrary((s) => removing !== null && holdsLibraryGame(s.games, removing.folder));
  const unfinished = removing !== null && isUnfinished(removing);
  // Its files are going: the row leaves the list before the last of them is gone.
  const deleting = useRef(false);
  const cameThrough = useTorrents((s) => {
    const row = s.rows?.find((r) => r.id === removing?.id);
    return unfinished && (row === undefined || row.status === "seeding" || row.status === "completed");
  });
  // It finished while the question was open: size and words are not true any more, and it may be another list's by now.
  useEffect(() => {
    if (cameThrough && !deleting.current) setRemoving(null);
  }, [cameThrough]);
  const shared = useTorrents((s) => removing !== null && sharesFolder(removing.folder, s.rows ?? [], s.completed ?? []));
  // The install window stays until it is closed, also once its row has left the list.
  const [installFor, setInstallFor] = useState<CompletedDownload | null>(null);
  const listed = completed?.find((c) => c.id === installFor?.id) ?? null;
  const dragging = useTorrentDrop();
  useDownloadShortcuts();

  // A notice's "Kur". It may be pressed long after: a download seen to since then only has its card shown.
  const asked = useTorrents((s) => s.installAsked);
  useEffect(() => {
    if (asked === null || completed === null) return;
    useTorrents.setState({ installAsked: null });
    const item = completed.find((c) => c.id === asked);
    if (item && wayOn(item) !== "look") setInstallFor(item);
  }, [asked, completed]);

  // What is in the folders may have changed outside (an archive unpacked, a game deleted).
  useEffect(() => {
    refreshCompleted();
    window.addEventListener("focus", refreshCompleted);
    return () => window.removeEventListener("focus", refreshCompleted);
  }, []);

  return (
    <div className="relative w-full">
      {dragging ? (
        <div
          aria-live="polite"
          className="pointer-events-none fixed inset-4 z-40 grid place-items-center rounded-2xl border-2 border-dashed border-brand/70 bg-canvas/80 backdrop-blur-sm"
        >
          <p className="flex items-center gap-3 text-[15px] font-medium text-foreground">
            <FileDown className="size-5 text-brand" aria-hidden />
            {t.page.dropHere}
          </p>
        </div>
      ) : null}
      <PageHeader title={t.title} />

      <Panel className="mt-6">
        <AddForm />
        <DiskStrip aside={<LimitControl />} />
      </Panel>

      <ActiveDownloads noCompleted={completed === null || completed.length === 0} onRemove={setRemoving} />

      <CompletedDownloads items={completed ?? []} onInstall={setInstallFor} />

      {firstAhead ? (
        <p className="mt-6 flex items-start gap-2 text-[12px] leading-relaxed text-faint">
          <ShieldCheck className="mt-px size-4 shrink-0" aria-hidden />
          {t.page.firewall}
        </p>
      ) : null}

      <RemoveFilesDialog
        key={removing?.id}
        subject={
          removing && {
            name: removing.name,
            // While it is checked the figure counts what was looked at, not what is there.
            files: neverLoaded(removing) || played || shared ? null : { bytes: removing.progressKnown && removing.status !== "checking" ? removing.progressBytes : null, path: removing.folder },
            unfinished,
            note: neverLoaded(removing) ? t.page.removeNotLoaded : played ? t.completed.playedRemove : t.completed.sharedRemove,
            remove: async (deleteFiles) => {
              deleting.current = true;
              const done = await removeTorrent(removing, deleteFiles);
              deleting.current = false;
              return done;
            },
          }
        }
        onClose={() => setRemoving(null)}
      />
      <EpisodesDialog />
      <InstallDialog item={installFor?.kind === "ready" ? null : installFor} onClose={() => setInstallFor(null)} />
      <ReadyGameDialog item={installFor?.kind === "ready" && listed?.kind === "ready" ? listed : null} onClose={() => setInstallFor(null)} />
    </div>
  );
}

/**
 * The running downloads, apart from the page: `rows` changes every second, and
 * only this part (the focused card, the aggregate card and the list) follows it.
 */
function ActiveDownloads({ noCompleted, onRemove }: { noCompleted: boolean; onRemove: (row: TorrentRow) => void }) {
  const t = useT().torrent;
  const rows = useTorrents((s) => s.rows);

  return rows === null ? null : rows.length === 0 ? (
    noCompleted ? <EmptyDownloads /> : null
  ) : rows.length === 1 && rows[0] ? (
    <FocusedDownload row={rows[0]} onRemove={() => rows[0] && onRemove(rows[0])} />
  ) : (
    <>
      <AggregateCard />
      <ul className="mt-3 grid grid-cols-1 items-stretch gap-3 @4xl:grid-cols-2" aria-label={t.page.listLabel}>
        {rows.map((row) => (
          <DownloadRow key={row.id} row={row} onRemove={() => onRemove(row)} />
        ))}
      </ul>
    </>
  );
}

// ── Shortcuts ─────────────────────────────────────────────────────────────

const MAGNET = /^magnet:\?/i;

/** Typing somewhere (a field, a select, an open dialog or the palette): page shortcuts stay out of the way. */
function typing(target: EventTarget | null): boolean {
  const el = target instanceof Element ? target : document.activeElement;
  if (el?.closest("input, textarea, select, [contenteditable=''], [contenteditable='true'], [role='combobox'], [role='listbox']")) return true;
  return document.querySelector("[role='dialog'], [role='alertdialog']") !== null;
}

async function pickTorrentFile(): Promise<void> {
  const path = await dialogs.pickTorrent(getT().torrent.page.pickTorrent);
  if (path) await previewTorrent({ kind: "file", path });
}

/**
 * Ctrl+V with nothing focused previews a magnet link from the clipboard
 * (the same confirmation dialog as the field — nothing starts without it);
 * Ctrl+O opens the `.torrent` picker. Both stay quiet while a field or a
 * dialog has the keyboard.
 */
function useDownloadShortcuts(): void {
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (!e.ctrlKey || e.altKey || e.shiftKey || e.metaKey || e.repeat || e.key.toLowerCase() !== "o") return;
      if (typing(e.target)) return;
      e.preventDefault();
      void pickTorrentFile();
    };
    const onPaste = (e: ClipboardEvent) => {
      if (typing(e.target)) return;
      const text = e.clipboardData?.getData("text/plain").trim() ?? "";
      if (text === "") return;
      e.preventDefault();
      if (MAGNET.test(text)) void previewTorrent({ kind: "magnet", value: text });
      else notify({ tone: "info", title: getT().torrent.notices.noMagnet, message: getT().torrent.notices.noMagnetHint });
    };
    window.addEventListener("keydown", onKey);
    document.addEventListener("paste", onPaste);
    return () => {
      window.removeEventListener("keydown", onKey);
      document.removeEventListener("paste", onPaste);
    };
  }, []);
}

/** The quick download limit: a label and a select (also used compactly inside the disk strip). */
function LimitControl() {
  const t = useT().torrent.page;
  const settings = useTorrents((s) => s.settings);
  useEffect(() => loadTorrentSettings(), []);

  const limit = settings?.downloadLimitKbps ?? null;
  const presets = QUICK_LIMITS.includes(limit) ? QUICK_LIMITS : [...QUICK_LIMITS, limit].sort(byLimit);
  const upload = settings?.uploadLimitKbps ?? null;

  return (
    <div className="flex items-center gap-2 @max-xl:justify-between">
      <label htmlFor="torrent-quick-limit" title={t.downloadLimit} className="inline-flex items-center gap-1.5 text-[12px] whitespace-nowrap text-muted-foreground">
        <Gauge className="size-4" aria-hidden />
        <span className="@xl:@max-2xl:hidden">{t.downloadLimit}</span>
      </label>
      <Select
        id="torrent-quick-limit"
        aria-label={t.downloadLimit}
        className={cn("h-8 w-[140px]", limit !== null && "numeric")}
        value={String(limit ?? 0)}
        disabled={!settings}
        onValueChange={(v) => void updateTorrentSettings({ downloadLimitKbps: Number(v) || null })}
        options={presets.map((p) => ({ value: String(p ?? 0), label: formatLimit(p) }))}
      />
      {upload !== null ? (
        <span className="text-[12px] whitespace-nowrap text-faint @max-6xl:hidden" title={t.uploadLimitHint}>
          <Rich text={t.uploadValue("{limit}")} values={{ limit: <span className="numeric">{formatLimit(upload)}</span> }} />
        </span>
      ) : null}
    </div>
  );
}

/** Quick picks in KiB/s; `null` = unlimited. */
const QUICK_LIMITS: (number | null)[] = [null, 2 * 1024, 5 * 1024, 10 * 1024];

/** Unlimited first, then ascending. */
function byLimit(a: number | null, b: number | null): number {
  return (a ?? 0) === 0 ? -1 : (b ?? 0) === 0 ? 1 : (a ?? 0) - (b ?? 0);
}

function AddForm() {
  const t = useT().torrent.page;
  const [link, setLink] = useState("");
  const [busy, setBusy] = useState(false);

  const submit = async (e: FormEvent) => {
    e.preventDefault();
    if (busy || link.trim() === "") return;
    setBusy(true);
    if (await previewTorrent({ kind: "magnet", value: link.trim() })) setLink("");
    setBusy(false);
  };

  return (
    <form onSubmit={(e) => void submit(e)} className="flex flex-wrap items-center gap-2 px-5 py-3.5">
      <Input
        id="torrent-magnet"
        aria-label={t.magnet}
        className="w-auto min-w-[260px] flex-1"
        value={link}
        onChange={(e) => setLink(e.target.value)}
        placeholder={t.magnetPlaceholder}
        spellCheck={false}
        autoComplete="off"
      />
      <Button type="submit" disabled={busy || link.trim() === ""}>
        {busy ? <VantaLoader size={16} tone="mono" /> : <Magnet />}
        {t.preview}
      </Button>
      <Button onClick={() => void pickTorrentFile()} title="Ctrl+O">
        <FileDown />
        {t.pickTorrent}
      </Button>
    </form>
  );
}

// ── Shared bits ───────────────────────────────────────────────────────────

/** Room for the longest value, so a number growing or shrinking moves nothing beside it. */
const SPEED = "numeric inline-block min-w-[12ch] whitespace-nowrap";
/** The same for a word and its value: equal columns. */
const TOTAL = "numeric min-w-[17ch] shrink-0";
const fail = (title: string) => (e: unknown) => notify({ tone: "error", title, message: errorMessage(e) });

/** `12 GB / 50 GB` — or, for a download that failed unseen, that nobody knows. */
function Sizes({ row }: { row: TorrentRow }) {
  const t = useT().torrent.page;
  if (!row.progressKnown) return t.progressUnknown;
  return (
    <span className="numeric">
      {formatSize(row.progressBytes)} / {formatSize(row.totalBytes)}
    </span>
  );
}

/** Why a download stopped and the way on (the engine's own text never leaves Rust). */
function Failure({ row, className }: { row: TorrentRow; className?: string }) {
  const t = useT().torrent;
  return row.error ? <p className={cn("text-[12px] leading-relaxed text-destructive select-text", className)}>{t.failure[row.error]}</p> : null;
}

function StatusChip({ row: { status, waiting } }: { row: TorrentRow }) {
  const t = useT().torrent;
  return (
    <Badge tone={status === "error" ? "error" : status === "paused" || waiting ? "neutral" : "strong"}>
      {status === "checking" ? <VantaLoader size={14} /> : status === "completed" ? <Check aria-hidden /> : null}
      {status === "downloading" ? (
        // Both words lie on one another, so going from one to the other moves nothing.
        <span className="grid justify-items-center *:[grid-area:1/1]">
          <span className={cn(waiting && "invisible")}>{t.status.downloading}</span>
          <span className={cn(!waiting && "invisible")}>{t.waiting}</span>
        </span>
      ) : (
        t.status[status]
      )}
    </Badge>
  );
}

/** Where the time left stands: that, or why nothing comes. */
function TimeLeft({ row, className }: { row: TorrentRow; className?: string }) {
  const t = useT().torrent;
  if (row.waiting) {
    return (
      <span className={className} title={t.waitingHint[row.waiting]}>
        {t.waitingFor[row.waiting]}
      </span>
    );
  }
  return row.etaSecs !== null ? (
    <span className={className}>
      <Rich text={t.eta.left("{eta}")} values={{ eta: <span className="numeric">{formatEta(row.etaSecs)}</span> }} />
    </span>
  ) : null;
}

function RowActions({ row, onRemove }: { row: TorrentRow; onRemove: () => void }) {
  const t = useT();
  const p = t.torrent.page;
  const n = t.torrent.notices;
  const [busy, setBusy] = useState(false);
  const finished = row.status === "seeding" || row.status === "completed";
  const failed = row.status === "error";
  const canWatch = useCanWatch();
  const paused = row.status === "paused";

  const act = (): Promise<unknown> => {
    // Seeding keeps every file open; leaving the engine frees them (files kept).
    if (finished) return releaseTorrent(row.id);
    // The engine cannot pause a failed download, only start it again.
    if (failed) return ipc.torrents.resume(row.id).catch(fail(n.retryFailed));
    return paused ? ipc.torrents.resume(row.id).catch(fail(n.resumeFailed)) : ipc.torrents.pause(row.id).catch(fail(n.pauseFailed));
  };
  const first = () => {
    setBusy(true);
    void act().finally(() => setBusy(false));
  };
  const label = finished ? p.releaseOrStop : paused ? p.resume : p.pause;

  return (
    // The same four buttons in the same places in every state (checking only
    // disables the first, a finished one "Bitince kur"; a film has the list of
    // its videos there); a failed download spells its first one out.
    <div className="flex shrink-0 items-center gap-1">
      {failed ? (
        <Button size="sm" className="mr-1" disabled={busy} title={p.retryHint} onClick={first}>
          {busy ? <VantaLoader size={14} /> : <RotateCcw />}
          {t.common.retry}
        </Button>
      ) : (
        <Button size="icon" variant="ghost" disabled={row.status === "checking" || busy} aria-label={label} title={label} onClick={first}>
          {finished ? busy ? <VantaLoader size={14} /> : <Unlock /> : paused ? <Play /> : <Pause />}
        </Button>
      )}
      <Button size="icon" variant="ghost" aria-label={p.openFolder} title={p.openFolder} disabled={row.error === "driveMissing"} onClick={() => void ipc.torrents.openFolder(row.id).catch(fail(n.folderOpenFailed))}>
        <FolderOpen />
      </Button>
      {/* A film has nothing to install; a plan it still has can be taken back. */}
      {row.content === null || row.installPlan !== null ? (
        <PlanToggle row={row} />
      ) : row.content === "video" && canWatch ? (
        <Button size="icon" variant="ghost" aria-label={t.player.watchList} title={t.player.watchList} onClick={() => openVideos({ download: { kind: "engine", id: row.id }, name: row.name })}>
          <VideosIcon />
        </Button>
      ) : null}
      <Button size="icon" variant="ghost" aria-label={p.remove} title={p.remove} onClick={onRemove}>
        <Trash2 />
      </Button>
    </div>
  );
}

/**
 * How far a download is: always the same bar, and under it a thin map of
 * where its pieces are. The map keeps its place while there is none, so a
 * card is as tall checking, running, paused and done.
 */
function RowProgress({ row, className }: { row: TorrentRow; className?: string }) {
  const t = useT().torrent.page;
  return (
    <div className={cn("min-w-0", className)}>
      <ProgressBar label={t.progressOf(row.name)} value={rowRatio(row)} state={rowBarState(row)} work="download" />
      <div className="mt-1 flow-root h-[3px]">
        <PieceMapBar bins={row.pieces} pieceCount={row.pieceCount} muted={row.status !== "downloading"} />
      </div>
    </div>
  );
}

/** `%42,3`, or a dash when nobody knows. */
function percentOf(row: TorrentRow): string {
  const ratio = rowRatio(row);
  return ratio === null ? "—" : formatPercent(ratio);
}

function Stat({ label, children, className }: { label: string; children: ReactNode; className?: string }) {
  return (
    <div className={cn("min-w-0", className)}>
      <p className="text-[12px] text-faint">{label}</p>
      <p className="numeric -mb-1 mt-1 truncate pb-1 text-[15px] leading-none font-medium text-foreground">{children}</p>
    </div>
  );
}

function Axis() {
  const t = useT().torrent.page;
  const history = useTorrents((s) => s.history);
  const filling = history.length < HISTORY_SECONDS;
  return (
    <div aria-hidden className="numeric mt-1.5 flex justify-between text-[11px] text-faint">
      <span>{filling ? t.seconds(0) : `−${t.seconds(HISTORY_SECONDS)}`}</span>
      <span className={filling ? undefined : "font-sans"}>{filling ? t.seconds(HISTORY_SECONDS) : t.now}</span>
    </div>
  );
}

function chartLabel(down: number, up: number, peak: number): string {
  return getT().torrent.page.chart(HISTORY_SECONDS, formatSpeed(down), formatSpeed(up), formatSpeed(peak));
}

// ── One download: header, numbers, live chart and progress in one card ──

function FocusedDownload({ row, onRemove }: { row: TorrentRow; onRemove: () => void }) {
  const canWatch = useCanWatch();
  const t = useT();
  const p = t.torrent.page;
  const history = useTorrents((s) => s.history);
  const session = useTorrents((s) => s.session);
  const peak = peaks(history);
  const live = row.status === "downloading" || row.status === "seeding";

  return (
    <Panel className="mt-5 px-5 pt-4 pb-5" aria-label={p.download}>
      <header className="flex items-start gap-3">
        <div className="min-w-0 flex-1">
          <div className="flex items-center gap-2.5">
            <StatusChip row={row} />
            <h2 className="min-w-0 truncate text-[15px] font-semibold text-foreground select-text" title={row.name}>
              {row.name}
            </h2>
          </div>
          <p className="mt-1.5 truncate text-[12px] text-muted-foreground">
            <Sizes row={row} />
            {row.waiting || row.etaSecs !== null ? <Dot /> : null}
            <TimeLeft row={row} />
          </p>
        </div>
        <RowActions row={row} onRemove={onRemove} />
      </header>

      <div className="mt-4 grid grid-cols-2 gap-x-6 gap-y-3 @2xl:grid-cols-[minmax(0,1.3fr)_repeat(4,minmax(0,1fr))]">
        <div className="min-w-0">
          <p className="flex items-center gap-1.5 text-[12px] text-faint">
            <ArrowDown className="size-3.5 text-work-download" aria-hidden />
            {p.download}
          </p>
          <p className="numeric mt-1 text-[28px] leading-none font-semibold tracking-[-0.025em] whitespace-nowrap text-foreground">{formatSpeed(live ? row.downloadSpeed : 0)}</p>
        </div>
        <Stat label={p.upload}>
          <span className="inline-flex items-center gap-1">
            <ArrowUp className="size-3.5 text-muted-foreground" aria-hidden />
            {formatSpeed(live ? row.uploadSpeed : 0)}
          </span>
        </Stat>
        <Stat label={p.peak}>{formatSpeed(peak.down)}</Stat>
        <Stat label={p.progress}>{percentOf(row)}</Stat>
        <Stat label={p.thisSession}>{formatSize(session.bytes)}</Stat>
      </div>

      <SpeedSparkline
        className="mt-5"
        samples={history}
        height={116}
        grid
        scale
        paused={!live}
        label={chartLabel(live ? row.downloadSpeed : 0, live ? row.uploadSpeed : 0, peak.down)}
      />
      <Axis />
      <RowProgress row={row} className="mt-4" />
      <Failure row={row} className="mt-2.5" />
      {row.installPlan ? <PlanMark plan={row.installPlan} className="mt-2.5" /> : null}
      {row.content === "video" && canWatch ? <RunningFilmFoot row={row} className="mt-3 -mb-1.5" /> : null}
    </Panel>
  );
}

// ── Several downloads: the total on top, compact cards below ──────────────

/**
 * The total for 2+ downloads: the speeds and the two buttons on one row, a
 * small line with the peak, the session and the counts, then the chart at full
 * width. Short, so that the downloads themselves are on the first screen.
 */
function AggregateCard() {
  const t = useT().torrent;
  const history = useTorrents((s) => s.history);
  const session = useTorrents((s) => s.session);
  const now = history[history.length - 1] ?? { down: 0, up: 0 };
  const peak = peaks(history);
  const { active, seeding, paused, failed } = useDownloadSummary();
  const running = active + seeding;

  return (
    <Panel className="mt-5 px-5 pt-3.5 pb-4" aria-label={t.page.totalSpeed}>
      <div className="flex items-center justify-between gap-4">
        <div className="min-w-0">
          <p className="flex items-center gap-x-6">
            <span className="numeric inline-flex items-center gap-1.5 text-[20px] leading-none font-semibold tracking-[-0.02em] whitespace-nowrap text-foreground">
              <ArrowDown className="size-4 text-work-download" aria-label={t.page.download} />
              <span className="inline-block min-w-[12ch]">{formatSpeed(now.down)}</span>
            </span>
            <span className="numeric inline-flex items-center gap-1 text-[13px] whitespace-nowrap text-foreground">
              <ArrowUp className="size-3.5 text-muted-foreground" aria-label={t.page.upload} />
              <span className={SPEED}>{formatSpeed(now.up)}</span>
            </span>
          </p>
          {/* The counts change width, so they come last: nothing stands after them to be pushed. */}
          <p className="mt-2 flex min-w-0 items-baseline gap-x-4 text-[12px] whitespace-nowrap text-muted-foreground">
            <span className={TOTAL}>
              <span className="font-sans">{t.page.peakInline}</span> {formatSpeed(peak.down)}
            </span>
            <span className={TOTAL}>
              <span className="font-sans">{t.page.sessionInline}</span> {formatSize(session.bytes)}
            </span>
            <span className="min-w-0 truncate tabular-nums">
              <Dotted text={t.page.summary(active, paused, failed)} />
            </span>
          </p>
        </div>
        {/* Always both, side by side: the group never changes width; what cannot apply is disabled. */}
        <div className="flex shrink-0 items-center gap-2">
          <Button
            size="sm"
            className="@max-4xl:w-8 @max-4xl:px-0"
            aria-label={t.page.pauseAll}
            title={t.page.pauseAll}
            disabled={running === 0}
            onClick={() => void ipc.torrents.pauseAll().catch(fail(t.notices.pauseAllFailed))}
          >
            <Pause />
            <span className="@max-4xl:hidden">{t.page.pauseAll}</span>
          </Button>
          <Button
            size="sm"
            className="@max-4xl:w-8 @max-4xl:px-0"
            aria-label={t.page.resumeAll}
            title={failed > 0 ? `${t.page.resumeAll}\n${t.page.resumeAllHint}` : t.page.resumeAll}
            disabled={paused + failed === 0}
            onClick={() => void ipc.torrents.resumeAll().catch(fail(t.notices.resumeAllFailed))}
          >
            <Play />
            <span className="@max-4xl:hidden">{t.page.resumeAll}</span>
          </Button>
        </div>
      </div>

      <SpeedSparkline className="mt-3" samples={history} height={48} paused={running === 0} label={chartLabel(now.down, now.up, peak.down)} />
    </Panel>
  );
}

/**
 * A compact card for the 2-column grid. Same skeleton in every state (title
 * + status, progress, a footer line), so an active and a paused card stand
 * exactly as tall side by side; a failed one says why in the footer's place.
 */
function DownloadRow({ row, onRemove }: { row: TorrentRow; onRemove: () => void }) {
  const canWatch = useCanWatch();
  const t = useT();
  const p = t.torrent.page;
  const live = row.status === "downloading" || row.status === "seeding";
  return (
    <li className={cn(CARD, "flex h-full min-w-0 flex-col px-5 py-4")}>
      <div className="flex items-start gap-3">
        <div className="min-w-0 flex-1">
          <h2 className="truncate text-[13px] font-medium text-foreground select-text" title={row.name}>
            {row.name}
          </h2>
          {/* Beside a failed row's labelled Retry the sizes go under the chip rather than being cut. */}
          <p className="mt-1.5 flex min-w-0 flex-wrap items-center gap-x-3 gap-y-1 text-[12px] text-muted-foreground">
            <StatusChip row={row} />
            <span className="truncate whitespace-nowrap">
              <Sizes row={row} />
            </span>
          </p>
        </div>
        <RowActions row={row} onRemove={onRemove} />
      </div>
      <div className="mt-3 flex items-start gap-3">
        {/* Level with the percentage's middle. */}
        <RowProgress row={row} className="flex-1 pt-[6px]" />
        <span className="numeric w-[6ch] shrink-0 text-right text-[12px] leading-[18px] whitespace-nowrap text-muted-foreground">{percentOf(row)}</span>
      </div>
      {row.error ? <Failure row={row} className="mt-auto pt-2" /> : null}
      {row.installPlan ? <PlanMark plan={row.installPlan} className="mt-2" /> : null}
      <p className={cn("tabular-nums mt-auto flex min-w-0 items-center gap-4 pt-2.5 text-[12px] whitespace-nowrap text-muted-foreground", row.error && "hidden")}>
        {live ? (
          <>
            <span className="inline-flex shrink-0 items-center gap-1" title={p.downloadSpeed}>
              <ArrowDown className="size-3.5 text-work-download" aria-label={p.download} />
              <span className={SPEED}>{formatSpeed(row.downloadSpeed)}</span>
            </span>
            <span className="inline-flex shrink-0 items-center gap-1" title={p.uploadSpeed}>
              <ArrowUp className="size-3.5 text-muted-foreground" aria-label={p.upload} />
              <span className={SPEED}>{formatSpeed(row.uploadSpeed)}</span>
            </span>
          </>
        ) : (
          <span className="min-w-0 truncate text-faint" title={row.waiting ? t.torrent.waitingHint[row.waiting] : undefined}>
            {row.waiting ? t.torrent.waitingFor[row.waiting] : t.torrent.footerIdle[row.status]}
          </span>
        )}
        {live ? <TimeLeft row={row} className="ml-auto min-w-0 truncate" /> : null}
      </p>
      {row.content === "video" && canWatch ? <RunningFilmFoot row={row} className="mt-2 -mb-1" /> : null}
    </li>
  );
}

// ── Empty ─────────────────────────────────────────────────────────────────

function EmptyDownloads() {
  const t = useT().torrent.page;
  const session = useTorrents((s) => s.session);
  const navigate = useUiStore((s) => s.navigate);
  return (
    <Panel className="mt-5 grid grid-cols-1 @3xl:grid-cols-[minmax(0,1.5fr)_minmax(0,1fr)]">
      <div className="flex items-center gap-5 p-6">
        {/* Centred on the words and the buttons together, not on the title. */}
        <InkArt name="downloads" settle width={96} className="text-faint" />
        <div className="min-w-0">
          <h2 className="text-[15px] font-semibold text-foreground">{t.emptyTitle}</h2>
          <p className="mt-1.5 max-w-[56ch] text-[13px] leading-relaxed text-muted-foreground">
            {t.emptyBody}
          </p>
          <Button variant="primary" className="mt-4" onClick={() => navigate("catalog")}>
            {t.browseRepacks}
            <ArrowRight aria-hidden />
          </Button>
        </div>
      </div>
      <dl className="grid grid-cols-1 content-center gap-3 border-t border-card-border p-6 text-[13px] @3xl:border-t-0 @3xl:border-l">
        <div className="flex items-center justify-between gap-3">
          <dt className="text-muted-foreground">{t.downloadedThisSession}</dt>
          <dd className="numeric font-medium text-foreground">{session.bytes > 0 ? formatSize(session.bytes) : "—"}</dd>
        </div>
        <div className="flex items-center justify-between gap-3">
          <dt className="text-muted-foreground">{t.completedCount}</dt>
          <dd className="tabular-nums font-medium text-foreground">{session.completed}</dd>
        </div>
        <div className="flex items-center justify-between gap-3 border-t border-hairline pt-3">
          <dt className="text-muted-foreground">{t.previewClipboard}</dt>
          <dd>
            <KeyCombo keys={["Ctrl", "V"]} />
          </dd>
        </div>
        <div className="flex items-center justify-between gap-3">
          <dt className="text-muted-foreground">{t.pickTorrent}</dt>
          <dd>
            <KeyCombo keys={["Ctrl", "O"]} />
          </dd>
        </div>
      </dl>
    </Panel>
  );
}
