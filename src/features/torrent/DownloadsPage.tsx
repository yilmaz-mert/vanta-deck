import { ArrowDown, ArrowRight, ArrowUp, Download, FileDown, FolderOpen, Gauge, Magnet, Pause, Play, ShieldCheck, Trash2 } from "lucide-react";
import { type FormEvent, useEffect, useState } from "react";
import { notify } from "@/app/notices";
import { formatEta, formatLimit, formatSize, loadTorrentSettings, previewTorrent, updateTorrentSettings, useTorrents } from "@/app/torrents";
import { useUiStore } from "@/app/ui-store";
import { Button } from "@/components/ui/button";
import { Dialog, DialogBody, DialogContent, DialogFooter } from "@/components/ui/dialog";
import { EmptyState } from "@/components/ui/empty-state";
import { Field, Input } from "@/components/ui/input";
import { PageHeader } from "@/components/ui/page-header";
import { Panel } from "@/components/ui/panel";
import { Select } from "@/components/ui/select";
import { dialogs, errorMessage, events, ipc, type TorrentRow, type TorrentStatus } from "@/lib/tauri";
import { formatSpeed } from "@/lib/format";
import { cn } from "@/lib/utils";
import { classifyDrop, rejectionMessage } from "./drop";
import { DiskStrip } from "./DiskStrip";
import { SpeedChart } from "./SpeedChart";

const STATUS_LABELS: Record<TorrentStatus, string> = {
  checking: "Denetleniyor",
  downloading: "İniyor",
  seeding: "Paylaşılıyor",
  paused: "Duraklatıldı",
  completed: "Tamamlandı",
  error: "Hata",
};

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
            notify({ tone: "error", title: "Yalnızca .torrent dosyaları bırakılabilir", message: rejectionMessage(rejected) });
          }
          if (extra > 0) notify({ tone: "info", title: "Birden fazla .torrent bırakıldı", message: "İlki önizleniyor; diğerlerini sırayla bırakabilirsin." });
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
  const rows = useTorrents((s) => s.rows);
  const session = useTorrents((s) => s.session);
  const [removing, setRemoving] = useState<TorrentRow | null>(null);
  const dragging = useTorrentDrop();
  const navigate = useUiStore((s) => s.navigate);
  const hasRows = (rows?.length ?? 0) > 0;
  const idle = !(rows ?? []).some((r) => r.status === "downloading" || r.status === "checking" || r.status === "seeding");

  return (
    <div className="relative w-full">
      {dragging ? (
        <div
          aria-live="polite"
          className="pointer-events-none fixed inset-4 z-40 grid place-items-center rounded-2xl border-2 border-dashed border-brand/70 bg-canvas/80 backdrop-blur-sm"
        >
          <p className="flex items-center gap-3 text-[15px] font-medium text-foreground">
            <FileDown className="size-5 text-brand" aria-hidden />
            .torrent dosyasını bırak — önizleme açılır, onaylamadan indirme başlamaz
          </p>
        </div>
      ) : null}
      <PageHeader
        title="İndirmeler"
        description="Magnet bağlantıları ve .torrent dosyaları. Dosya listesini ve hedef klasörü onaylamadan hiçbir indirme başlamaz."
      />

      <AddPanel />
      {/* Without downloads the speed limit sits in the disk strip: no lone toolbar row. */}
      <DiskStrip aside={hasRows ? undefined : <LimitControl />} />
      {hasRows ? <SpeedChart paused={idle} /> : null}
      {hasRows ? <Toolbar rows={rows} /> : null}
      {rows !== null && rows.length === 0 ? (
        <EmptyState
          className="mt-5"
          icon={Download}
          title="Henüz indirme yok"
          description="Bir magnet bağlantısı yapıştır, bir .torrent dosyası seç, dosyayı buraya sürükle ya da Repack Oyunlar'da bir sürümün Torrent'e gönder düğmesine bas."
        >
          <Button className="mt-5" variant="primary" onClick={() => navigate("feeds")}>
            Repack Oyunlar'a Göz At
            <ArrowRight aria-hidden />
          </Button>
          <p className="numeric mt-4 text-[12px] text-muted-foreground">
            {session.bytes > 0 || session.completed > 0 ? (
              <>
                Bu oturumda <span className="text-foreground">{formatSize(session.bytes)}</span> indirildi ·{" "}
                <span className="text-foreground">{session.completed}</span> indirme tamamlandı
              </>
            ) : (
              "Bu oturumda henüz bir şey indirilmedi."
            )}
          </p>
        </EmptyState>
      ) : (
        <ul className={cn("mt-5 grid grid-cols-1 items-start gap-3", rows !== null && rows.length > 1 && "@4xl:grid-cols-2")} aria-label="İndirmeler">
          {rows?.map((row) => (
            <DownloadRow key={row.id} row={row} onRemove={() => setRemoving(row)} />
          ))}
        </ul>
      )}

      <p className="mt-6 flex items-start gap-2 text-[12px] leading-relaxed text-faint">
        <ShieldCheck className="mt-px size-4 shrink-0" aria-hidden />
        İlk indirmede Windows Güvenlik Duvarı izin sorabilir; gelen bağlantı açılmaz, reddetmek indirmeyi durdurmaz.
      </p>

      <RemoveDialog row={removing} onClose={() => setRemoving(null)} />
    </div>
  );
}

/** The quick download limit: a label and a select (also used compactly inside the disk strip). */
function LimitControl() {
  const settings = useTorrents((s) => s.settings);
  useEffect(() => loadTorrentSettings(), []);

  const limit = settings?.downloadLimitKbps ?? null;
  const presets = QUICK_LIMITS.includes(limit) ? QUICK_LIMITS : [...QUICK_LIMITS, limit].sort(byLimit);
  const upload = settings?.uploadLimitKbps ?? null;

  return (
    <div className="flex items-center gap-2">
      <label htmlFor="torrent-quick-limit" className="inline-flex items-center gap-1.5 text-[12px] text-muted-foreground">
        <Gauge className="size-4" aria-hidden />
        İndirme sınırı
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
        <span className="numeric text-[12px] text-faint" title="Gönderme sınırı, Ayarlar > İndirmeler'den değişir">
          Gönderme: {formatLimit(upload)}
        </span>
      ) : null}
    </div>
  );
}

/** Quick download limit and the pause/resume-everything buttons. */
function Toolbar({ rows }: { rows: TorrentRow[] | null }) {
  const running = rows?.some((r) => r.status === "downloading" || r.status === "checking" || r.status === "seeding") ?? false;
  const paused = rows?.some((r) => r.status === "paused") ?? false;
  const fail = (title: string) => (e: unknown) => notify({ tone: "error", title, message: errorMessage(e) });

  return (
    <div className="mt-4 flex flex-wrap items-center gap-x-4 gap-y-2">
      <LimitControl />
      <div className="ml-auto flex items-center gap-2">
        {running ? (
          <Button size="sm" onClick={() => void ipc.torrents.pauseAll().catch(fail("İndirmeler duraklatılamadı"))}>
            <Pause />
            Tümünü duraklat
          </Button>
        ) : null}
        {paused ? (
          <Button size="sm" onClick={() => void ipc.torrents.resumeAll().catch(fail("İndirmeler sürdürülemedi"))}>
            <Play />
            Tümünü sürdür
          </Button>
        ) : null}
      </div>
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
  const [link, setLink] = useState("");
  const [busy, setBusy] = useState(false);

  const submit = async (e: FormEvent) => {
    e.preventDefault();
    if (busy || link.trim() === "") return;
    setBusy(true);
    if (await previewTorrent({ kind: "magnet", value: link.trim() })) setLink("");
    setBusy(false);
  };

  const pickFile = async () => {
    const path = await dialogs.pickTorrent(".torrent dosyası seç");
    if (path) await previewTorrent({ kind: "file", path });
  };

  return (
    <Panel className="mt-6 px-5 py-4">
      <form onSubmit={(e) => void submit(e)} className="flex flex-wrap items-end gap-2">
        <Field id="torrent-magnet" label="Magnet bağlantısı" className="min-w-[260px] flex-1">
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
          <Magnet />
          Önizle
        </Button>
        <Button onClick={() => void pickFile()}>
          <FileDown />
          .torrent dosyası seç
        </Button>
      </form>
    </Panel>
  );
}

function DownloadRow({ row, onRemove }: { row: TorrentRow; onRemove: () => void }) {
  const ratio = row.totalBytes > 0 ? Math.min(1, row.progressBytes / row.totalBytes) : 0;
  const percent = Math.floor(ratio * 1000) / 10;
  const paused = row.status === "paused" || row.status === "completed";
  const fail = (title: string) => (e: unknown) => notify({ tone: "error", title, message: errorMessage(e) });

  const toggle = () => {
    if (paused) ipc.torrents.resume(row.id).catch(fail("İndirme sürdürülemedi"));
    else ipc.torrents.pause(row.id).catch(fail("İndirme duraklatılamadı"));
  };

  return (
    <li className="rounded-[14px] border border-hairline bg-surface px-5 py-4">
      <div className="flex items-start gap-4">
        <div className="min-w-0 flex-1">
          <h2 className="truncate text-[14px] font-medium text-foreground select-text" title={row.name}>
            {row.name}
          </h2>
          <p className="mt-1 flex flex-wrap items-center gap-x-3 gap-y-1 text-[12px] text-muted-foreground">
            <span className={cn(row.status === "error" ? "text-destructive" : row.status === "downloading" ? "text-foreground" : undefined)}>
              {STATUS_LABELS[row.status]}
            </span>
            <span className="numeric">
              {formatSize(row.progressBytes)} / {formatSize(row.totalBytes)}
            </span>
            {row.status === "downloading" || row.status === "seeding" ? (
              <>
                <span className="numeric inline-flex items-center gap-1" title="İndirme hızı">
                  <ArrowDown className="size-3.5" aria-label="İndirme" />
                  {formatSpeed(row.downloadSpeed)}
                </span>
                <span className="numeric inline-flex items-center gap-1" title="Gönderme hızı">
                  <ArrowUp className="size-3.5" aria-label="Gönderme" />
                  {formatSpeed(row.uploadSpeed)}
                </span>
              </>
            ) : null}
            {row.etaSecs !== null ? <span className="numeric">{formatEta(row.etaSecs)} kaldı</span> : null}
          </p>
        </div>
        <div className="flex shrink-0 items-center gap-1">
          {row.status !== "checking" ? (
            <Button size="icon" variant="ghost" aria-label={paused ? "Sürdür" : "Duraklat"} title={paused ? "Sürdür" : "Duraklat"} onClick={toggle}>
              {paused ? <Play /> : <Pause />}
            </Button>
          ) : null}
          <Button
            size="icon"
            variant="ghost"
            aria-label="Klasörü aç"
            title="Klasörü aç"
            onClick={() => void ipc.torrents.openFolder(row.id).catch(fail("Klasör açılamadı"))}
          >
            <FolderOpen />
          </Button>
          <Button size="icon" variant="ghost" aria-label="Kaldır" title="Kaldır" onClick={onRemove}>
            <Trash2 />
          </Button>
        </div>
      </div>
      <div
        role="progressbar"
        aria-label={`${row.name} ilerlemesi`}
        aria-valuemin={0}
        aria-valuemax={100}
        aria-valuenow={percent}
        className="mt-3 h-2 overflow-hidden rounded-full bg-canvas ring-1 ring-inset ring-hairline"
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
      {row.error ? <p className="mt-2 text-[12px] text-destructive select-text">{row.error}</p> : null}
    </li>
  );
}

function RemoveDialog({ row, onClose }: { row: TorrentRow | null; onClose: () => void }) {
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
      notify({ tone: "success", title: deleteFiles ? "İndirme ve dosyaları silindi" : "İndirme listeden kaldırıldı", message: row.name });
      close();
    } catch (e) {
      notify({ tone: "error", title: "İndirme kaldırılamadı", message: errorMessage(e) });
    } finally {
      setBusy(false);
    }
  };

  return (
    <Dialog open={row !== null} onOpenChange={(open) => (open ? undefined : close())}>
      {row ? (
        <DialogContent title="İndirme kaldırılsın mı?" description={row.name} size="sm">
          <DialogBody>
            <label className="flex cursor-pointer items-start gap-3 text-[13px] leading-relaxed text-foreground">
              <input
                type="checkbox"
                checked={deleteFiles}
                onChange={(e) => setDeleteFiles(e.target.checked)}
                className="mt-0.5 size-4 shrink-0 accent-destructive"
              />
              <span>
                İndirilen dosyaları da sil
                <span className="block text-[12px] text-muted-foreground">
                  Kapalıysa dosyalar diskte kalır, yalnızca listeden çıkar.
                </span>
              </span>
            </label>
          </DialogBody>
          <DialogFooter className="justify-end">
            <Button variant="ghost" onClick={close} disabled={busy}>
              Vazgeç
            </Button>
            <Button variant={deleteFiles ? "primary" : "secondary"} onClick={() => void remove()} disabled={busy}>
              <Trash2 />
              {deleteFiles ? "Kaldır ve dosyaları sil" : "Listeden kaldır"}
            </Button>
          </DialogFooter>
        </DialogContent>
      ) : null}
    </Dialog>
  );
}
