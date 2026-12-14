import { File, FolderInput, LoaderCircle, TriangleAlert } from "lucide-react";
import { useState } from "react";
import { closeConfirm, confirmDownload, formatSize, useTorrents } from "@/app/torrents";
import { Button } from "@/components/ui/button";
import { Dialog, DialogBody, DialogContent, DialogFooter } from "@/components/ui/dialog";
import { dialogs, type TorrentInspectUpdate, type TorrentPreview } from "@/lib/tauri";

/**
 * The one place a download can start: shows what a torrent holds and where it
 * goes, and adds it only when the user presses İndir. Mounted once by the shell.
 */
export function ConfirmDialog() {
  const confirm = useTorrents((s) => s.confirm);
  return (
    <Dialog open={confirm !== null} onOpenChange={(open) => (open ? undefined : closeConfirm())}>
      {confirm ? <ConfirmContent key={confirm.id} update={confirm} /> : null}
    </Dialog>
  );
}

function ConfirmContent({ update }: { update: TorrentInspectUpdate }) {
  switch (update.state) {
    case "resolving":
      return (
        <DialogContent title="Torrent önizleniyor" description={update.title} size="sm">
          <DialogBody>
            <p className="flex items-start gap-3 text-[13px] leading-relaxed text-muted-foreground" role="status">
              <LoaderCircle className="mt-0.5 size-4 shrink-0 animate-spin text-brand" aria-hidden />
              Meta veri alınıyor… Henüz hiçbir şey indirilmiyor; magnet bağlantılarında bu 25 saniyeye kadar
              sürebilir.
            </p>
          </DialogBody>
          <DialogFooter className="justify-end">
            <Button onClick={closeConfirm}>İptal</Button>
          </DialogFooter>
        </DialogContent>
      );
    case "failed":
      return (
        <DialogContent title="Torrent önizlenemedi" description={update.title} size="sm">
          <DialogBody>
            <p className="flex items-start gap-3 text-[13px] leading-relaxed text-foreground" role="alert">
              <TriangleAlert className="mt-0.5 size-4 shrink-0 text-destructive" aria-hidden />
              {update.message}
            </p>
          </DialogBody>
          <DialogFooter className="justify-end">
            <Button onClick={closeConfirm}>Kapat</Button>
          </DialogFooter>
        </DialogContent>
      );
    case "ready":
      return <ReadyContent preview={update.preview} />;
  }
}

function ReadyContent({ preview }: { preview: TorrentPreview }) {
  const adding = useTorrents((s) => s.adding);
  const [destination, setDestination] = useState<string | null>(null);
  const more = preview.fileCount - preview.files.length;
  // Only a fully listed torrent can be picked from; a longer one downloads whole.
  const selectable = more <= 0;
  const [selected, setSelected] = useState<ReadonlySet<number>>(() => new Set(preview.files.keys()));
  const selectedBytes = preview.files.reduce((sum, f, i) => (selected.has(i) ? sum + f.bytes : sum), 0);
  const selectedCount = selectable ? selected.size : preview.fileCount;
  const allSelected = selected.size === preview.files.length;

  const toggle = (index: number) =>
    setSelected((prev) => {
      const next = new Set(prev);
      if (!next.delete(index)) next.add(index);
      return next;
    });
  const toggleAll = () => setSelected(allSelected ? new Set() : new Set(preview.files.keys()));

  const pick = async () => {
    const picked = await dialogs.pickFolder("İndirme klasörünü seç");
    if (picked) setDestination(picked);
  };

  return (
    <DialogContent
      title={preview.name}
      description={
        <span className="numeric">
          {preview.fileCount} dosya, toplam {formatSize(preview.totalBytes)}
        </span>
      }
      size="md"
    >
      <DialogBody className="flex flex-col gap-4">
        <div className="flex items-center justify-between gap-3">
          <p className="numeric text-[12px] text-muted-foreground" role="status">
            {selectable ? (
              <>
                {selectedCount}/{preview.fileCount} dosya seçili, {formatSize(selectedBytes)}
              </>
            ) : (
              <>Tüm dosyalar indirilecek, {formatSize(preview.totalBytes)}</>
            )}
          </p>
          {selectable ? (
            <Button size="sm" variant="ghost" onClick={toggleAll} disabled={adding}>
              {allSelected ? "Seçimi temizle" : "Tümünü seç"}
            </Button>
          ) : null}
        </div>
        <ul aria-label="Torrentteki dosyalar" className="-mt-2 max-h-[260px] overflow-y-auto rounded-lg border border-hairline bg-canvas">
          {preview.files.map((f, i) => (
            <li key={f.path} className="border-b border-hairline last:border-b-0">
              <label className="flex cursor-pointer items-center gap-3 px-3 py-2 text-[13px]">
                {selectable ? (
                  <input
                    type="checkbox"
                    className="size-4 shrink-0 accent-brand"
                    checked={selected.has(i)}
                    onChange={() => toggle(i)}
                    disabled={adding}
                    aria-label={f.path}
                  />
                ) : (
                  <File className="size-4 shrink-0 text-faint" aria-hidden />
                )}
                <span className="min-w-0 flex-1 truncate text-foreground select-text" title={f.path}>
                  {f.path}
                </span>
                <span className="numeric shrink-0 text-muted-foreground">{formatSize(f.bytes)}</span>
              </label>
            </li>
          ))}
          {more > 0 ? (
            <li className="px-3 py-2 text-[12px] text-faint">
              ve <span className="numeric">{more}</span> dosya daha
            </li>
          ) : null}
        </ul>
        {!selectable ? (
          <p className="-mt-2 text-[12px] leading-relaxed text-faint">
            Çok dosyalı torrentte dosya seçimi yapılamaz; hepsi indirilir.
          </p>
        ) : null}

        <div>
          <p className="text-[12px] font-medium text-muted-foreground">Hedef klasör</p>
          <div className="mt-1.5 flex items-center gap-2">
            <span className="numeric min-w-0 flex-1 truncate text-[13px] text-foreground select-text" title={destination ?? preview.destination}>
              {destination ?? preview.destination}
            </span>
            <Button size="sm" variant="ghost" onClick={() => void pick()} disabled={adding}>
              <FolderInput />
              Değiştir
            </Button>
          </div>
          <p className="mt-1 text-[12px] leading-relaxed text-faint">
            Dosyalar bu klasörün içinde torrentin adını taşıyan yeni bir klasöre iner; indirilen hiçbir dosya
            çalıştırılmaz.
          </p>
        </div>
      </DialogBody>
      <DialogFooter className="justify-end">
        <Button variant="ghost" onClick={closeConfirm} disabled={adding}>
          Vazgeç
        </Button>
        <Button
          variant="primary"
          onClick={() => void confirmDownload(destination, selectable ? [...selected].sort((a, b) => a - b) : null)}
          disabled={adding || selectedCount === 0}
        >
          {adding ? <LoaderCircle className="animate-spin" aria-hidden /> : null}
          İndir
        </Button>
      </DialogFooter>
    </DialogContent>
  );
}
