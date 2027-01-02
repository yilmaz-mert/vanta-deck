import { CircleAlert, Trash2 } from "lucide-react";
import { useState } from "react";
import { deleteBackup } from "@/app/cloud";
import { formatBytes } from "@/app/library";
import { VantaLoader } from "@/components/brand/VantaLoader";
import { Button } from "@/components/ui/button";
import { Dialog, DialogBody, DialogContent, DialogFooter } from "@/components/ui/dialog";
import { Figure } from "@/components/ui/figure";
import { useT } from "@/i18n";

export interface DeleteRequest {
  /** An orphan's id or an uninstalled-save entry's (`sa-…`); Rust refuses a library game. */
  gameId: string;
  title: string;
  versions: number;
  /** All versions together. */
  bytes: number;
}

/**
 * The second question before a backup leaves Drive: what goes (versions, size), where it goes (the Drive
 * trash, 30 days) and what stays (the saves on this PC). "Vazgeç" has the focus and the wide place, as in
 * the uninstall dialog; the row's button never lies under "Drive'dan sil".
 */
export function DeleteBackupDialog({ request, onClose }: { request: DeleteRequest | null; onClose: () => void }) {
  const t = useT();
  const d = t.cloud.remove;
  const [running, setRunning] = useState(false);
  const [failure, setFailure] = useState<string | null>(null);

  const close = () => {
    setFailure(null);
    onClose();
  };
  const run = async () => {
    if (!request) return;
    setRunning(true);
    setFailure(null);
    const failed = await deleteBackup(request);
    setRunning(false);
    if (failed === null) close();
    else setFailure(failed);
  };

  return (
    <Dialog open={request !== null} onOpenChange={(open) => !open && !running && close()}>
      {request ? (
        <DialogContent size="sm" title={d.title(request.title)} description={d.body}>
          <DialogBody className="flex flex-col gap-4 pb-2">
            <dl className="grid grid-cols-2 gap-3 rounded-xl border border-hairline bg-canvas px-4 py-3">
              <div>
                <dt className="text-[12px] text-faint">{d.versions}</dt>
                <dd className="tabular-nums mt-1 text-[13px] text-foreground">{request.versions}</dd>
              </div>
              <div>
                <dt className="text-[12px] text-faint">{d.size}</dt>
                <dd className="numeric mt-1 text-[13px] text-foreground"><Figure>{formatBytes(request.bytes)}</Figure></dd>
              </div>
            </dl>
            <p className="text-[13px] leading-relaxed text-muted-foreground">{d.local}</p>
            {failure !== null ? (
              <div role="alert" className="flex items-start gap-2.5 rounded-xl border border-destructive/40 bg-destructive/10 px-4 py-3">
                <CircleAlert className="mt-0.5 size-4 shrink-0 text-destructive" aria-hidden />
                <div className="min-w-0 text-[13px] leading-relaxed text-foreground">
                  <p className="font-medium">{d.failed(request.title)}</p>
                  <p className="mt-0.5 break-words select-text">{failure}</p>
                </div>
              </div>
            ) : null}
          </DialogBody>
          <DialogFooter>
            <Button variant="danger" onClick={() => void run()} disabled={running}>
              {running ? <VantaLoader tone="mono" /> : <Trash2 />}
              {d.confirm}
            </Button>
            <Button className="flex-1" autoFocus onClick={close} disabled={running}>
              {failure !== null ? t.common.close : t.common.cancel}
            </Button>
          </DialogFooter>
        </DialogContent>
      ) : null}
    </Dialog>
  );
}
