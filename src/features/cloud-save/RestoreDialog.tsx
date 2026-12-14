import { History } from "lucide-react";
import { useState } from "react";
import { formatDateTime, restoreSnapshot } from "@/app/cloud";
import { formatBytes } from "@/app/library";
import { VantaLoader } from "@/components/brand/VantaLoader";
import { Button } from "@/components/ui/button";
import { Dialog, DialogBody, DialogContent, DialogFooter } from "@/components/ui/dialog";

export interface RestoreRequest {
  /** The library game the files are written for. */
  gameId: string;
  title: string;
  snapshotId: string;
  createdAt: number;
  sizeBytes: number;
  fileCount: number | null;
  /** Where the files go (resolved save folders), if known. */
  targets: readonly string[];
  /** Restoring a backup that belonged to another (reinstalled) game record. */
  fromOtherRecord?: string | undefined;
}

/** Confirmation before overwriting local saves. Closing is blocked while it runs. */
export function RestoreDialog({ request, onClose }: { request: RestoreRequest | null; onClose: () => void }) {
  const [running, setRunning] = useState(false);

  const run = async () => {
    if (!request) return;
    setRunning(true);
    const ok = await restoreSnapshot({ gameId: request.gameId, title: request.title }, request.snapshotId);
    setRunning(false);
    if (ok) onClose();
  };

  return (
    <Dialog open={request !== null} onOpenChange={(open) => !open && !running && onClose()}>
      {request ? (
        <DialogContent
          size="sm"
          title={`${request.title} bu sürüme geri dönsün mü?`}
          description="Yedekteki dosyalar kayıt klasörlerine yazılır. Üzerine yazılacak her dosya önce bu bilgisayarda yedeklenir; hiçbir dosya silinmez."
        >
          <DialogBody className="flex flex-col gap-4 pb-2">
            <dl className="grid grid-cols-3 gap-3 rounded-xl border border-hairline bg-canvas px-4 py-3">
              <div className="min-w-0">
                <dt className="text-[12px] text-faint">Tarih</dt>
                <dd className="numeric mt-1 truncate text-[13px] text-foreground">{formatDateTime(request.createdAt)}</dd>
              </div>
              <div>
                <dt className="text-[12px] text-faint">Boyut</dt>
                <dd className="numeric mt-1 text-[13px] text-foreground">{formatBytes(request.sizeBytes)}</dd>
              </div>
              <div>
                <dt className="text-[12px] text-faint">Dosya</dt>
                <dd className="numeric mt-1 text-[13px] text-foreground">{request.fileCount ?? "—"}</dd>
              </div>
            </dl>
            {request.fromOtherRecord ? (
              <p className="text-[13px] leading-relaxed text-muted-foreground">
                Bu yedek "{request.fromOtherRecord}" kaydına ait. Geri yükleyince Drive'daki klasörü bu oyuna bağlanır ve sonraki
                yedekler oraya gider.
              </p>
            ) : null}
            <div>
              <p className="text-[12px] text-faint">Yazılacak konumlar</p>
              {request.targets.length > 0 ? (
                <ul className="mt-1.5 flex flex-col gap-1">
                  {request.targets.map((t) => (
                    <li key={t} className="numeric truncate text-[12px] text-muted-foreground" title={t}>
                      {t}
                    </li>
                  ))}
                </ul>
              ) : (
                <p className="mt-1.5 text-[13px] text-muted-foreground">Yedeğin içindeki konumlar, bu bilgisayardaki karşılıklarına çevrilir.</p>
              )}
            </div>
          </DialogBody>
          <DialogFooter className="justify-end">
            <Button onClick={onClose} disabled={running}>
              Vazgeç
            </Button>
            <Button variant="primary" onClick={() => void run()} disabled={running}>
              {running ? <VantaLoader tone="mono" /> : <History />}
              Geri yükle
            </Button>
          </DialogFooter>
        </DialogContent>
      ) : null}
    </Dialog>
  );
}
