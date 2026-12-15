import { CircleAlert, FolderOpen, PackageOpen, Trash2, Unlock } from "lucide-react";
import { useState } from "react";
import { notify } from "@/app/notices";
import { formatSize, useTorrents } from "@/app/torrents";
import { VantaLoader } from "@/components/brand/VantaLoader";
import { Button } from "@/components/ui/button";
import { Dialog, DialogBody, DialogContent, DialogFooter } from "@/components/ui/dialog";
import { ScanBeam } from "@/components/ui/scan-beam";
import { type CompletedDownload, errorMessage, ipc } from "@/lib/tauri";
import { cn } from "@/lib/utils";

const fail = (title: string) => (e: unknown) => notify({ tone: "error", title, message: errorMessage(e) });

const DATE = new Intl.DateTimeFormat("tr-TR", { day: "numeric", month: "short", hour: "2-digit", minute: "2-digit" });

/**
 * Finished downloads that left the torrent engine: their files are no longer
 * held open, so they can be installed, moved or deleted. Nothing in them runs
 * unless the user starts the installer from its dialog.
 */
export function CompletedDownloads({ items, onInstall }: { items: CompletedDownload[]; onInstall: (item: CompletedDownload) => void }) {
  const [removing, setRemoving] = useState<CompletedDownload | null>(null);
  if (items.length === 0) return null;
  return (
    <section className="mt-6" aria-labelledby="completed-heading">
      <h2 id="completed-heading" className="flex items-baseline gap-2 text-[13px] font-medium text-foreground">
        Tamamlananlar
        <span className="numeric text-[12px] font-normal text-faint">{items.length}</span>
        <span className="ml-auto flex items-center gap-1.5 text-[12px] font-normal text-faint">
          <Unlock className="size-3.5" aria-hidden />
          Dosyalar serbest — torrent motoru bırakıldı
        </span>
      </h2>
      <ul className="mt-3 grid grid-cols-1 items-stretch gap-3 @4xl:grid-cols-2" aria-label="Tamamlanan indirmeler">
        {items.map((item) => (
          <CompletedCard key={item.id} item={item} onInstall={() => onInstall(item)} onRemove={() => setRemoving(item)} />
        ))}
      </ul>
      <RemoveCompletedDialog item={removing} onClose={() => setRemoving(null)} />
    </section>
  );
}

function CompletedCard({ item, onInstall, onRemove }: { item: CompletedDownload; onInstall: () => void; onRemove: () => void }) {
  const install = useTorrents((s) => (s.install?.completedId === item.id ? s.install : null));
  const verifying = useTorrents((s) => s.verify?.completedId === item.id && s.verify.filesDone < s.verify.filesTotal);
  const running = install?.phase === "running";
  const busy = running || verifying;

  return (
    <li className="card-edge relative flex h-full min-w-0 flex-col rounded-[14px] border border-card-border bg-surface px-5 py-4">
      <ScanBeam active={busy} />
      <div className="flex items-start gap-3">
        <div className="min-w-0 flex-1">
          <h3 className="truncate text-[14px] font-medium text-foreground select-text" title={item.name}>
            {item.name}
          </h3>
          <p className="numeric mt-1.5 flex min-w-0 items-center gap-2 text-[12px] whitespace-nowrap text-muted-foreground">
            <span className="inline-flex h-[22px] shrink-0 items-center rounded-md border border-brand-alt/35 bg-brand-alt/10 px-1.5 font-sans font-medium text-foreground">
              Tamamlandı
            </span>
            <span className="truncate">
              {formatSize(item.totalBytes)} · {item.fileCount} dosya · {DATE.format(new Date(item.completedAt * 1000))}
            </span>
          </p>
        </div>
        <div className="flex shrink-0 items-center gap-1">
          <Button
            size="icon"
            variant="ghost"
            aria-label="Klasörü aç"
            title="Klasörü aç"
            disabled={!item.present}
            onClick={() => void ipc.torrents.openCompletedFolder(item.id).catch(fail("Klasör açılamadı"))}
          >
            <FolderOpen />
          </Button>
          <Button size="icon" variant="ghost" aria-label="Listeden kaldır" title="Listeden kaldır" disabled={busy} onClick={onRemove}>
            <Trash2 />
          </Button>
        </div>
      </div>

      <div className="mt-auto flex min-w-0 items-center gap-3 pt-3 text-[12px]">
        {!item.present ? (
          <span className="flex min-w-0 items-center gap-1.5 text-warning">
            <CircleAlert className="size-3.5 shrink-0" aria-hidden />
            <span className="truncate">İndirme klasörü bulunamadı (taşınmış ya da silinmiş)</span>
          </span>
        ) : running && install ? (
          <span className="numeric flex min-w-0 items-center gap-2 text-muted-foreground">
            <VantaLoader size={14} />
            <span className="truncate">Kuruluyor · {formatSize(install.writtenBytes)} yazıldı</span>
          </span>
        ) : item.setup ? (
          <span className="flex min-w-0 items-center gap-1.5 text-muted-foreground" title={item.setup.relativePath}>
            <PackageOpen className="size-3.5 shrink-0 text-brand" aria-hidden />
            <span className="truncate">
              Kurulum bulundu{item.setup.hasMd5 ? " · MD5 doğrulaması var" : ""}
            </span>
          </span>
        ) : (
          <span className="text-faint">Kurulum dosyası (setup.exe) yok</span>
        )}
        {item.present && item.setup ? (
          <Button size="sm" variant={running || install ? "secondary" : "primary"} className={cn("ml-auto shrink-0")} onClick={onInstall}>
            <PackageOpen />
            {running ? "Kurulumu izle" : install?.phase === "finished" ? "Kurulum sonucu" : "Kurulumu Başlat"}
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
          ? { tone: "success", title: `Dosyalar silindi · ${formatSize(freed)} yer açıldı`, message: item.name }
          : { tone: "success", title: "Listeden kaldırıldı; dosyalar diskte duruyor", message: item.name },
      );
      close();
    } catch (e) {
      notify({ tone: "error", title: "Kaldırılamadı", message: errorMessage(e) });
    } finally {
      setBusy(false);
    }
  };

  return (
    <Dialog open={item !== null} onOpenChange={(open) => (open ? undefined : close())}>
      {item ? (
        <DialogContent title={confirming ? "Dosyalar kalıcı olarak silinsin mi?" : "Listeden kaldırılsın mı?"} description={item.name} size="sm">
          <DialogBody>
            {confirming ? (
              <p className="text-[13px] leading-relaxed text-foreground">
                Bu indirmenin kendi <span className="numeric">{item.fileCount}</span> dosyası (
                <span className="numeric">{formatSize(item.totalBytes)}</span>) silinecek. Klasöre senin eklediğin dosyalar ve kurulu oyunlar
                yerinde kalır. Geri alınamaz.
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
                  Dosyaları da sil
                  <span className="block text-[12px] text-muted-foreground">Kapalıysa dosyalar diskte kalır, yalnızca listeden çıkar.</span>
                </span>
              </label>
            )}
          </DialogBody>
          <DialogFooter className="justify-end">
            <Button variant="ghost" onClick={confirming ? () => setConfirming(false) : close} disabled={busy}>
              {confirming ? "Geri" : "Vazgeç"}
            </Button>
            <Button variant={deleteFiles ? "primary" : "secondary"} onClick={() => void remove()} disabled={busy}>
              {busy ? <VantaLoader size={16} tone="mono" /> : <Trash2 />}
              {confirming ? "Evet, dosyaları sil" : deleteFiles ? "Kaldır ve dosyaları sil…" : "Listeden kaldır"}
            </Button>
          </DialogFooter>
        </DialogContent>
      ) : null}
    </Dialog>
  );
}
