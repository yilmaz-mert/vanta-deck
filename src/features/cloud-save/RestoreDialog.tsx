import { CircleAlert, History, TriangleAlert } from "lucide-react";
import { useEffect, useRef, useState } from "react";
import { formatDateTime, restoreSnapshot } from "@/app/cloud";
import { formatBytes } from "@/app/library";
import { VantaLoader } from "@/components/brand/VantaLoader";
import { Button } from "@/components/ui/button";
import { Dialog, DialogBody, DialogContent, DialogFooter } from "@/components/ui/dialog";
import { Figure } from "@/components/ui/figure";
import { useT } from "@/i18n";
import type { StoreSave } from "@/lib/stores";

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
  /** The files go back into a store's own save folder, which that store syncs itself. */
  storeSave?: StoreSave | null | undefined;
}

/** How long the tick is seen before the dialog goes. */
const DONE_MS = 900;

/** Confirmation before overwriting local saves. Closing is blocked while it runs. */
export function RestoreDialog({ request, onClose }: { request: RestoreRequest | null; onClose: () => void }) {
  const t = useT();
  const r = t.cloud.restore;
  const [running, setRunning] = useState(false);
  const [failure, setFailure] = useState<string | null>(null);
  const [done, setDone] = useState(false);

  const close = () => {
    setFailure(null);
    setDone(false);
    onClose();
  };
  const latestClose = useRef(close);
  useEffect(() => {
    latestClose.current = close;
  });
  useEffect(() => {
    if (!done) return;
    const timer = window.setTimeout(() => latestClose.current(), DONE_MS);
    return () => window.clearTimeout(timer);
  }, [done]);

  const run = async () => {
    if (!request) return;
    setRunning(true);
    setFailure(null);
    const failed = await restoreSnapshot({ gameId: request.gameId, title: request.title }, request.snapshotId);
    setRunning(false);
    if (failed === null) setDone(true);
    else setFailure(failed);
  };

  return (
    <Dialog open={request !== null} onOpenChange={(open) => !open && !running && close()}>
      {request ? (
        <DialogContent
          size="sm"
          title={r.title(request.title)}
          description={r.body}
        >
          <DialogBody className="flex flex-col gap-4 pb-2">
            <dl className="grid grid-cols-3 gap-3 rounded-xl border border-hairline bg-canvas px-4 py-3">
              <div className="min-w-0">
                <dt className="text-[12px] text-faint">{r.date}</dt>
                <dd className="tabular-nums mt-1 truncate text-[13px] text-foreground">{formatDateTime(request.createdAt)}</dd>
              </div>
              <div>
                <dt className="text-[12px] text-faint">{r.size}</dt>
                <dd className="numeric mt-1 text-[13px] text-foreground"><Figure>{formatBytes(request.sizeBytes)}</Figure></dd>
              </div>
              <div>
                <dt className="text-[12px] text-faint">{r.files}</dt>
                <dd className="tabular-nums mt-1 text-[13px] text-foreground">{request.fileCount ?? "—"}</dd>
              </div>
            </dl>
            {request.fromOtherRecord ? (
              <p className="text-[13px] leading-relaxed text-muted-foreground">
                {r.otherRecord(request.fromOtherRecord)}
              </p>
            ) : null}
            {/* Always shown: a store's cloud sync can undo the restore, and amber is for exactly that. */}
            {request.storeSave ? (
              <div role="note" className="flex items-start gap-2.5 rounded-xl border border-warning/40 bg-warning/10 px-4 py-3">
                <TriangleAlert className="mt-0.5 size-4 shrink-0 text-warning" aria-hidden />
                <p className="min-w-0 text-[13px] leading-relaxed text-foreground">{r.syncWarning[request.storeSave]}</p>
              </div>
            ) : null}
            <div>
              <p className="text-[12px] text-faint">{r.targets}</p>
              {request.targets.length > 0 ? (
                <ul className="mt-1.5 flex flex-col gap-1">
                  {request.targets.map((t) => (
                    <li key={t} className="numeric truncate text-[12px] text-muted-foreground" title={t}>
                      {t}
                    </li>
                  ))}
                </ul>
              ) : (
                <p className="mt-1.5 text-[13px] text-muted-foreground">{r.mapped}</p>
              )}
            </div>
            {failure !== null ? (
              <div role="alert" className="flex items-start gap-2.5 rounded-xl border border-destructive/40 bg-destructive/10 px-4 py-3">
                <CircleAlert className="mt-0.5 size-4 shrink-0 text-destructive" aria-hidden />
                <div className="min-w-0 text-[13px] leading-relaxed text-foreground">
                  <p className="font-medium">{t.cloud.notices.restoreFailed(request.title)}</p>
                  <p className="mt-0.5 break-words select-text">{failure}</p>
                </div>
              </div>
            ) : null}
          </DialogBody>
          <DialogFooter className="justify-end">
            <Button variant="ghost" onClick={close} disabled={running}>
              {failure !== null || done ? t.common.close : t.common.cancel}
            </Button>
            <Button variant="primary" onClick={() => void run()} disabled={running || done}>
              {running || done ? <VantaLoader tone="mono" done={done} /> : <History />}
              {failure !== null ? t.common.retry : r.restore}
            </Button>
          </DialogFooter>
        </DialogContent>
      ) : null}
    </Dialog>
  );
}
