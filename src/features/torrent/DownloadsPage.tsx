import { ArrowDown, ArrowRight, ArrowUp, Download, FileDown, FolderOpen, Gauge, Magnet, Pause, Play, RotateCcw, ShieldCheck, Trash2, Unlock } from "lucide-react";
import { type FormEvent, type ReactNode, useEffect, useState } from "react";
import { notify } from "@/app/notices";
import { formatEta, formatLimit, formatSize, loadTorrentSettings, previewTorrent, releaseTorrent, updateTorrentSettings, useTorrents } from "@/app/torrents";
import { useUiStore } from "@/app/ui-store";
import { VantaLoader } from "@/components/brand/VantaLoader";
import { Button } from "@/components/ui/button";
import { Dialog, DialogBody, DialogContent, DialogFooter } from "@/components/ui/dialog";
import { Field, Input } from "@/components/ui/input";
import { KeyCombo } from "@/components/ui/kbd";
import { PageHeader } from "@/components/ui/page-header";
import { Panel } from "@/components/ui/panel";
import { Select } from "@/components/ui/select";
import { SpeedSparkline } from "@/components/ui/speed-sparkline";
import { getT, useT } from "@/i18n";
import { dialogs, errorMessage, events, ipc, type TorrentRow, type TorrentStatus } from "@/lib/tauri";
import { formatSpeed } from "@/lib/format";
import { HISTORY_SECONDS, peaks } from "@/lib/speed-history";
import { cn } from "@/lib/utils";
import { CompletedDownloads } from "./CompletedDownloads";
import { classifyDrop, rejectionMessage } from "./drop";
import { DiskStrip } from "./DiskStrip";
import { InstallDialog } from "./InstallDialog";
import { PieceMapBar } from "./PieceMapBar";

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
  const rows = useTorrents((s) => s.rows);
  const completed = useTorrents((s) => s.completed);
  const [removing, setRemoving] = useState<TorrentRow | null>(null);
  // By id: the dialog follows the list (and closes once the download is cleaned up).
  const [installFor, setInstallFor] = useState<number | null>(null);
  const installing = completed?.find((c) => c.id === installFor) ?? null;
  const dragging = useTorrentDrop();
  useDownloadShortcuts();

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
      <PageHeader
        title={t.title}
        description={t.description}
      />

      <AddPanel />
      <DiskStrip aside={<LimitControl />} />

      {rows === null ? null : rows.length === 0 ? (
        completed === null || completed.length === 0 ? <EmptyDownloads /> : null
      ) : rows.length === 1 && rows[0] ? (
        <FocusedDownload row={rows[0]} onRemove={() => rows[0] && setRemoving(rows[0])} />
      ) : (
        <>
          <AggregateCard rows={rows} />
          <ul className="mt-3 grid grid-cols-1 items-stretch gap-3 @4xl:grid-cols-2" aria-label={t.page.listLabel}>
            {rows.map((row) => (
              <DownloadRow key={row.id} row={row} onRemove={() => setRemoving(row)} />
            ))}
          </ul>
        </>
      )}

      <CompletedDownloads items={completed ?? []} onInstall={(item) => setInstallFor(item.id)} />

      <p className="mt-6 flex items-start gap-2 text-[12px] leading-relaxed text-faint">
        <ShieldCheck className="mt-px size-4 shrink-0" aria-hidden />
        {t.page.firewall}
      </p>

      <RemoveDialog row={removing} onClose={() => setRemoving(null)} />
      <InstallDialog item={installing} onClose={() => setInstallFor(null)} />
    </div>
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
    <div className="flex items-center gap-2">
      <label htmlFor="torrent-quick-limit" className="inline-flex items-center gap-1.5 text-[12px] text-muted-foreground">
        <Gauge className="size-4" aria-hidden />
        {t.downloadLimit}
      </label>
      <Select
        id="torrent-quick-limit"
        className="numeric h-8 w-[140px]"
        value={String(limit ?? 0)}
        disabled={!settings}
        onValueChange={(v) => void updateTorrentSettings({ downloadLimitKbps: Number(v) || null })}
        options={presets.map((p) => ({ value: String(p ?? 0), label: formatLimit(p) }))}
      />
      {upload !== null ? (
        <span className="numeric text-[12px] text-faint" title={t.uploadLimitHint}>
          {t.uploadValue(formatLimit(upload))}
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

function AddPanel() {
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
    <Panel className="mt-6 px-5 py-4">
      <form onSubmit={(e) => void submit(e)} className="flex flex-wrap items-end gap-2">
        <Field id="torrent-magnet" label={t.magnet} className="min-w-[260px] flex-1">
          <Input
            id="torrent-magnet"
            value={link}
            onChange={(e) => setLink(e.target.value)}
            placeholder="magnet:?xt=urn:btih:…"
            spellCheck={false}
            autoComplete="off"
          />
        </Field>
        <Button type="submit" variant="primary" disabled={busy || link.trim() === ""}>
          {busy ? <VantaLoader size={16} tone="mono" /> : <Magnet />}
          {t.preview}
        </Button>
        <Button onClick={() => void pickTorrentFile()} title="Ctrl+O">
          <FileDown />
          {t.pickTorrent}
        </Button>
      </form>
    </Panel>
  );
}

// ── Shared bits ───────────────────────────────────────────────────────────

const ACTIVE: readonly TorrentStatus[] = ["downloading", "checking", "seeding"];
const fail = (title: string) => (e: unknown) => notify({ tone: "error", title, message: errorMessage(e) });

/** `0` when nobody knows how far a failed download got. */
function ratioOf(row: TorrentRow): number {
  return row.progressKnown && row.totalBytes > 0 ? Math.min(1, row.progressBytes / row.totalBytes) : 0;
}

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

function StatusChip({ status }: { status: TorrentStatus }) {
  const t = useT().torrent;
  return (
    <span
      className={cn(
        "inline-flex h-[22px] shrink-0 items-center gap-1.5 rounded-md border px-1.5 text-[12px] font-medium",
        status === "error"
          ? "border-destructive/40 bg-destructive/10 text-destructive"
          : status === "downloading" || status === "checking"
            ? "border-brand/35 bg-brand/10 text-foreground"
            : status === "seeding" || status === "completed"
              ? "border-brand-alt/35 bg-brand-alt/10 text-foreground"
              : "border-card-border bg-elevated text-muted-foreground",
      )}
    >
      {status === "checking" ? <VantaLoader size={14} /> : null}
      {t.status[status]}
    </span>
  );
}

function RowActions({ row, onRemove }: { row: TorrentRow; onRemove: () => void }) {
  const t = useT();
  const p = t.torrent.page;
  const n = t.torrent.notices;
  const [busy, setBusy] = useState(false);
  const finished = row.status === "seeding" || row.status === "completed";
  const failed = row.status === "error";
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
    // The same three buttons in the same places in every state (checking only
    // disables the first); a failed download spells its first one out.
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
      <Button size="icon" variant="ghost" aria-label={p.openFolder} title={p.openFolder} onClick={() => void ipc.torrents.openFolder(row.id).catch(fail(n.folderOpenFailed))}>
        <FolderOpen />
      </Button>
      <Button size="icon" variant="ghost" aria-label={p.remove} title={p.remove} onClick={onRemove}>
        <Trash2 />
      </Button>
    </div>
  );
}

function ProgressBar({ row, className }: { row: TorrentRow; className?: string }) {
  const t = useT().torrent.page;
  const ratio = ratioOf(row);
  const paused = row.status === "paused" || row.status === "completed";
  return (
    <div
      role="progressbar"
      aria-label={t.progressOf(row.name)}
      aria-valuemin={0}
      aria-valuemax={100}
      aria-valuenow={row.progressKnown ? Math.floor(ratio * 1000) / 10 : undefined}
      className={cn("h-1.5 overflow-hidden rounded-full bg-elevated", className)}
    >
      <div
        className={cn(
          "h-full origin-left rounded-full transition-transform duration-700 ease-out",
          row.status === "error"
            ? "bg-destructive"
            : row.status === "completed" || row.status === "seeding"
              ? "bg-brand-alt"
              : paused
                ? "bg-muted-foreground/60"
                : "bg-brand",
        )}
        style={{ transform: `scaleX(${ratio})` }}
      />
    </div>
  );
}

/** The 96-bin piece map while one is known, else the plain progress bar. */
function RowProgress({ row, className }: { row: TorrentRow; className: string }) {
  if (row.pieces.length === 0) return <ProgressBar row={row} className={className} />;
  return <PieceMapBar bins={row.pieces} pieceCount={row.pieceCount} muted={row.status === "paused" || row.status === "error"} className={className} />;
}

function Stat({ label, children, className }: { label: string; children: ReactNode; className?: string }) {
  return (
    <div className={cn("min-w-0", className)}>
      <p className="text-[12px] text-faint">{label}</p>
      <p className="numeric mt-1 truncate text-[15px] leading-none font-medium text-foreground">{children}</p>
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
      <span>{filling ? t.seconds(HISTORY_SECONDS) : t.now}</span>
    </div>
  );
}

function chartLabel(down: number, up: number, peak: number): string {
  return getT().torrent.page.chart(HISTORY_SECONDS, formatSpeed(down), formatSpeed(up), formatSpeed(peak));
}

// ── One download: header, numbers, live chart and progress in one card ──

function FocusedDownload({ row, onRemove }: { row: TorrentRow; onRemove: () => void }) {
  const t = useT();
  const p = t.torrent.page;
  const history = useTorrents((s) => s.history);
  const session = useTorrents((s) => s.session);
  const peak = peaks(history);
  const live = row.status === "downloading" || row.status === "seeding";
  const ratio = ratioOf(row);

  return (
    <Panel className="mt-5 px-5 pt-4 pb-5" aria-label={p.download}>
      <header className="flex items-start gap-3">
        <div className="min-w-0 flex-1">
          <div className="flex items-center gap-2.5">
            <StatusChip status={row.status} />
            <h2 className="min-w-0 truncate text-[15px] font-semibold text-foreground select-text" title={row.name}>
              {row.name}
            </h2>
          </div>
          <p className="mt-1.5 text-[12px] text-muted-foreground">
            <Sizes row={row} />
            {row.etaSecs !== null ? <span className="numeric"> · {t.torrent.eta.left(formatEta(row.etaSecs))}</span> : null}
          </p>
        </div>
        <RowActions row={row} onRemove={onRemove} />
      </header>

      <div className="mt-4 grid grid-cols-2 gap-x-6 gap-y-3 @2xl:grid-cols-[minmax(0,1.3fr)_repeat(4,minmax(0,1fr))]">
        <div className="min-w-0">
          <p className="flex items-center gap-1.5 text-[12px] text-faint">
            <ArrowDown className="size-3.5 text-brand" aria-hidden />
            {p.download}
          </p>
          <p className="numeric mt-1 text-[26px] leading-none font-semibold tracking-[-0.025em] whitespace-nowrap text-foreground">{formatSpeed(live ? row.downloadSpeed : 0)}</p>
        </div>
        <Stat label={p.upload}>
          <span className="inline-flex items-center gap-1">
            <ArrowUp className="size-3.5 text-brand-alt" aria-hidden />
            {formatSpeed(live ? row.uploadSpeed : 0)}
          </span>
        </Stat>
        <Stat label={p.peak}>{formatSpeed(peak.down)}</Stat>
        <Stat label={p.progress}>{row.progressKnown ? t.common.percent((Math.floor(ratio * 1000) / 10).toFixed(1)) : "—"}</Stat>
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
    </Panel>
  );
}

// ── Several downloads: the total on top, compact cards below ──────────────

/**
 * The total for 2+ downloads in three bands: counts + actions, the numbers
 * (never split between value and unit), then the chart at full width.
 */
function AggregateCard({ rows }: { rows: TorrentRow[] }) {
  const t = useT().torrent;
  const history = useTorrents((s) => s.history);
  const session = useTorrents((s) => s.session);
  const now = history[history.length - 1] ?? { down: 0, up: 0 };
  const peak = peaks(history);
  const running = rows.filter((r) => ACTIVE.includes(r.status)).length;
  const paused = rows.filter((r) => r.status === "paused").length;
  const failed = rows.filter((r) => r.status === "error").length;

  return (
    <Panel className="mt-5 px-5 pt-4 pb-5" aria-label={t.page.totalSpeed}>
      <div className="flex items-center justify-between gap-3">
        <p className="numeric min-w-0 truncate text-[13px] whitespace-nowrap text-muted-foreground">
          <span className="font-medium text-foreground">{t.title}</span>
          {t.page.summary(running, paused, failed)}
        </p>
        {/* Always both, side by side: the group never changes width; what cannot apply is disabled. */}
        <div className="flex shrink-0 items-center gap-2">
          <Button size="sm" disabled={running === 0} onClick={() => void ipc.torrents.pauseAll().catch(fail(t.notices.pauseAllFailed))}>
            <Pause />
            {t.page.pauseAll}
          </Button>
          <Button
            size="sm"
            disabled={paused + failed === 0}
            title={failed > 0 ? t.page.resumeAllHint : undefined}
            onClick={() => void ipc.torrents.resumeAll().catch(fail(t.notices.resumeAllFailed))}
          >
            <Play />
            {t.page.resumeAll}
          </Button>
        </div>
      </div>

      <div className="mt-3.5 flex flex-wrap items-baseline justify-between gap-x-6 gap-y-2">
        <div className="flex flex-wrap items-baseline gap-x-6 gap-y-2">
          <span className="numeric inline-flex items-center gap-1.5 text-[22px] leading-none font-semibold tracking-[-0.02em] whitespace-nowrap text-foreground">
            <ArrowDown className="size-4 text-brand" aria-label={t.page.download} />
            {formatSpeed(now.down)}
          </span>
          <span className="numeric inline-flex items-center gap-1 text-[13px] whitespace-nowrap text-foreground">
            <ArrowUp className="size-3.5 text-brand-alt" aria-label={t.page.upload} />
            {formatSpeed(now.up)}
          </span>
          <span className="numeric text-[13px] whitespace-nowrap text-muted-foreground">
            {t.page.peakInline} <span className="text-foreground">{formatSpeed(peak.down)}</span>
          </span>
        </div>
        <span className="numeric text-[13px] whitespace-nowrap text-muted-foreground">
          {t.page.sessionInline} <span className="text-foreground">{formatSize(session.bytes)}</span>
        </span>
      </div>

      <SpeedSparkline className="mt-4" samples={history} height={64} paused={running === 0} label={chartLabel(now.down, now.up, peak.down)} />
    </Panel>
  );
}

/**
 * A compact card for the 2-column grid. Same skeleton in every state (title
 * + status, progress, a footer line), so an active and a paused card stand
 * exactly as tall side by side.
 */
function DownloadRow({ row, onRemove }: { row: TorrentRow; onRemove: () => void }) {
  const t = useT();
  const p = t.torrent.page;
  const live = row.status === "downloading" || row.status === "seeding";
  return (
    <li className="card-edge flex h-full min-w-0 flex-col rounded-[14px] border border-card-border bg-surface px-5 py-4">
      <div className="flex items-start gap-3">
        <div className="min-w-0 flex-1">
          <h2 className="truncate text-[14px] font-medium text-foreground select-text" title={row.name}>
            {row.name}
          </h2>
          <p className="mt-1.5 flex min-w-0 items-center gap-3 text-[12px] text-muted-foreground">
            <StatusChip status={row.status} />
            <span className="truncate whitespace-nowrap">
              <Sizes row={row} />
            </span>
          </p>
        </div>
        <RowActions row={row} onRemove={onRemove} />
      </div>
      <div className="mt-3 flex items-center gap-3">
        <RowProgress row={row} className="flex-1" />
        <span className="numeric w-11 shrink-0 text-right text-[12px] whitespace-nowrap text-muted-foreground">
          {row.progressKnown ? t.common.percent(Math.floor(ratioOf(row) * 100)) : "—"}
        </span>
      </div>
      <p className="numeric mt-auto flex min-w-0 items-center gap-4 pt-2.5 text-[12px] whitespace-nowrap text-muted-foreground">
        {live ? (
          <>
            <span className="inline-flex items-center gap-1" title={p.downloadSpeed}>
              <ArrowDown className="size-3.5 text-brand" aria-label={p.download} />
              {formatSpeed(row.downloadSpeed)}
            </span>
            <span className="inline-flex items-center gap-1" title={p.uploadSpeed}>
              <ArrowUp className="size-3.5 text-brand-alt" aria-label={p.upload} />
              {formatSpeed(row.uploadSpeed)}
            </span>
          </>
        ) : (
          <span className="text-faint">{t.torrent.footerIdle[row.status]}</span>
        )}
        {row.etaSecs !== null && live ? <span className="ml-auto">{t.torrent.eta.left(formatEta(row.etaSecs))}</span> : null}
      </p>
      <Failure row={row} className="mt-2" />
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
      <div className="flex items-start gap-4 p-6">
        <span className="grid size-11 shrink-0 place-items-center rounded-xl border border-card-border bg-elevated">
          <Download className="size-5 text-brand" aria-hidden />
        </span>
        <div className="min-w-0">
          <h2 className="text-[15px] font-semibold text-foreground">{t.emptyTitle}</h2>
          <p className="mt-1.5 max-w-[56ch] text-[13px] leading-relaxed text-muted-foreground">
            {t.emptyBody}
          </p>
          <div className="mt-4 flex flex-wrap gap-2">
            <Button variant="primary" onClick={() => navigate("catalog")}>
              {t.browseRepacks}
              <ArrowRight aria-hidden />
            </Button>
            <Button onClick={() => void pickTorrentFile()}>
              <FileDown />
              {t.pickTorrent}
            </Button>
          </div>
        </div>
      </div>
      <dl className="grid grid-cols-1 content-center gap-3 border-t border-card-border p-6 text-[13px] @3xl:border-t-0 @3xl:border-l">
        <div className="flex items-center justify-between gap-3">
          <dt className="text-muted-foreground">{t.downloadedThisSession}</dt>
          <dd className="numeric font-medium text-foreground">{session.bytes > 0 ? formatSize(session.bytes) : "—"}</dd>
        </div>
        <div className="flex items-center justify-between gap-3">
          <dt className="text-muted-foreground">{t.completedCount}</dt>
          <dd className="numeric font-medium text-foreground">{session.completed}</dd>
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

function RemoveDialog({ row, onClose }: { row: TorrentRow | null; onClose: () => void }) {
  const t = useT();
  const p = t.torrent.page;
  const [deleteFiles, setDeleteFiles] = useState(false);
  const [busy, setBusy] = useState(false);

  const close = () => {
    setDeleteFiles(false);
    onClose();
  };

  const remove = async () => {
    if (!row || busy) return;
    setBusy(true);
    try {
      await ipc.torrents.remove(row.id, deleteFiles);
      notify({ tone: "success", title: deleteFiles ? getT().torrent.notices.removedWithFiles : getT().torrent.notices.removed, message: row.name });
      close();
    } catch (e) {
      notify({ tone: "error", title: getT().torrent.notices.removeFailed, message: errorMessage(e) });
    } finally {
      setBusy(false);
    }
  };

  return (
    <Dialog open={row !== null} onOpenChange={(open) => (open ? undefined : close())}>
      {row ? (
        <DialogContent title={p.removeTitle} description={row.name} size="sm">
          <DialogBody>
            <label className="flex cursor-pointer items-start gap-3 text-[13px] leading-relaxed text-foreground">
              <input
                type="checkbox"
                checked={deleteFiles}
                onChange={(e) => setDeleteFiles(e.target.checked)}
                className="mt-0.5 size-4 shrink-0 accent-destructive"
              />
              <span>
                {p.deleteDownloaded}
                <span className="block text-[12px] text-muted-foreground">{p.keepOnDisk}</span>
              </span>
            </label>
          </DialogBody>
          <DialogFooter className="justify-end">
            <Button variant="ghost" onClick={close} disabled={busy}>
              {t.common.cancel}
            </Button>
            <Button variant={deleteFiles ? "primary" : "secondary"} onClick={() => void remove()} disabled={busy}>
              <Trash2 />
              {deleteFiles ? p.removeAndDelete : p.removeFromList}
            </Button>
          </DialogFooter>
        </DialogContent>
      ) : null}
    </Dialog>
  );
}
