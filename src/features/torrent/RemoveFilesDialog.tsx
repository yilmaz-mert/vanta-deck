import { Trash2 } from "lucide-react";
import { type ReactNode, useEffect, useRef, useState } from "react";
import { VantaLoader } from "@/components/brand/VantaLoader";
import { Button } from "@/components/ui/button";
import { Dialog, DialogBody, DialogContent, DialogFooter } from "@/components/ui/dialog";
import { useT } from "@/i18n";

/** The download to take off the list, running or finished. */
export interface RemoveSubject {
  name: string;
  title: string;
  /** What deleting takes with it; `null`: its files are never deleted, and `note` says why. */
  warning: ReactNode | null;
  note?: string;
  /** Set where the files themselves are what goes: one question without the box, and this is its button. */
  deleteLabel?: string;
  /** Does it and reports the outcome; `true` closes the dialog. */
  remove: (deleteFiles: boolean) => Promise<boolean>;
}

/** A press this soon after the dialog opened is the second half of a double click. */
const TOO_SOON_MS = 500;

/**
 * Taking a download off the list keeps its files unless the box is ticked, and
 * deleting asks once more. In that second step "Vazgeç" covers the place of the
 * first click, so a double click (or a second Enter) deletes nothing. With
 * `deleteLabel` that second step is the whole dialog; there the opening click
 * is the first one, so a press right after it does nothing.
 */
export function RemoveFilesDialog({ subject, onClose }: { subject: RemoveSubject | null; onClose: () => void }) {
  const t = useT();
  const c = t.torrent.completed;
  const [deleteFiles, setDeleteFiles] = useState(false);
  const [confirming, setConfirming] = useState(false);
  const [busy, setBusy] = useState(false);
  const deleteLabel = subject?.warning == null ? undefined : subject.deleteLabel;
  const asking = confirming || deleteLabel !== undefined;
  const openedAt = useRef(0);
  useEffect(() => {
    if (deleteLabel !== undefined) openedAt.current = performance.now();
  }, [deleteLabel]);

  const close = () => {
    setDeleteFiles(false);
    setConfirming(false);
    onClose();
  };

  const remove = async () => {
    if (!subject || busy || (deleteLabel !== undefined && performance.now() - openedAt.current < TOO_SOON_MS)) return;
    setBusy(true);
    const done = await subject.remove(deleteFiles || deleteLabel !== undefined);
    setBusy(false);
    if (done) close();
  };

  return (
    <Dialog open={subject !== null} onOpenChange={(open) => (open || busy ? undefined : close())}>
      {subject ? (
        <DialogContent title={confirming ? c.confirmDeleteTitle : subject.title} description={subject.name} size="sm">
          <DialogBody>
            {asking || subject.warning === null ? (
              <p className="text-[13px] leading-relaxed text-foreground">{asking ? subject.warning : subject.note}</p>
            ) : (
              <label className="flex cursor-pointer items-start gap-3 text-[13px] leading-relaxed text-foreground">
                <input
                  type="checkbox"
                  checked={deleteFiles}
                  onChange={(e) => setDeleteFiles(e.target.checked)}
                  className="mt-0.5 size-4 shrink-0 accent-destructive"
                />
                <span>
                  {c.alsoDelete}
                  <span className="block text-[12px] text-muted-foreground">{c.keepOnDisk}</span>
                </span>
              </label>
            )}
          </DialogBody>
          {asking ? (
            <DialogFooter key="confirm">
              <Button variant="danger" onClick={() => void remove()} disabled={busy}>
                {busy ? <VantaLoader size={16} tone="mono" /> : <Trash2 />}
                {deleteLabel ?? c.yesDelete}
              </Button>
              <Button className="flex-1" autoFocus onClick={close} disabled={busy}>
                {t.common.cancel}
              </Button>
            </DialogFooter>
          ) : (
            <DialogFooter key="ask" className="justify-end">
              <Button variant="ghost" onClick={close} disabled={busy}>
                {t.common.cancel}
              </Button>
              <Button variant={deleteFiles ? "danger" : "secondary"} onClick={() => (deleteFiles ? setConfirming(true) : void remove())} disabled={busy}>
                {busy ? <VantaLoader size={16} tone="mono" /> : <Trash2 />}
                {deleteFiles ? c.removeAndDelete : c.removeFromList}
              </Button>
            </DialogFooter>
          )}
        </DialogContent>
      ) : null}
    </Dialog>
  );
}
