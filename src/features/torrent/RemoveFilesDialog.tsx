import { HardDriveDownload, Info, ListX, Trash2 } from "lucide-react";
import { type ReactNode, useEffect, useRef, useState } from "react";
import { VantaLoader } from "@/components/brand/VantaLoader";
import { Button } from "@/components/ui/button";
import { DeleteLabel, DeleteList, DeleteRow, KeepFiles, KeptLine } from "@/components/ui/delete-parts";
import { Dialog, DialogBody, DialogContent, DialogFooter } from "@/components/ui/dialog";
import { useT } from "@/i18n";
import { formatSize } from "@/lib/format";
import { cn } from "@/lib/utils";

/** The download to delete, running or finished. */
export interface RemoveSubject {
  name: string;
  /** The cover of the game it belongs to, when the library knows it. */
  art?: ReactNode;
  /** `null`: its files are never deleted from here, and `note` says why. `bytes: null`: nobody knows how much is there. */
  files: { bytes: number | null; path?: string; open?: () => void } | null;
  note?: ReactNode;
  /**
   * The setup files of an installed game: they are the question itself, no
   * box, and `note` says what stays. Else the files are a ticked box.
   */
  setup?: boolean;
  /** `setup`: a quiet way to forget the row and keep the files. */
  canKeep?: boolean;
  /** A download still on its way: its files are no use on their own, one question is enough. Else hours of downloading go: asked twice. */
  unfinished?: boolean;
  /** Does it and reports the outcome; `true` closes the dialog. */
  remove: (deleteFiles: boolean) => Promise<boolean>;
}

/** A press this soon after the dialog opened is the second half of a double click. */
const TOO_SOON_MS = 500;

/**
 * One question: what is on the disk, how much, and a button that says it.
 * Unticked, the button turns into "Listeden çıkar" in the same place. Asked
 * twice, "Vazgeç" covers the place of the first click.
 */
export function RemoveFilesDialog({ subject, onClose }: { subject: RemoveSubject | null; onClose: () => void }) {
  const t = useT();
  const r = t.remove;
  const [deleteFiles, setDeleteFiles] = useState(true);
  const [sure, setSure] = useState(false);
  const [busy, setBusy] = useState(false);
  const openedAt = useRef(0);
  const open = subject !== null;
  useEffect(() => {
    if (open) openedAt.current = performance.now();
  }, [open]);

  const close = () => {
    setDeleteFiles(true);
    setSure(false);
    onClose();
  };
  const run = async (files: boolean) => {
    if (!subject || busy) return;
    setBusy(true);
    const done = await subject.remove(files);
    setBusy(false);
    if (done) close();
  };

  if (!subject) return <Dialog open={false} />;
  const { files, setup = false, unfinished = false } = subject;
  const twice = !setup && !unfinished;
  const goes = files !== null && (setup || deleteFiles);
  const ticks = !setup && !sure;
  const size = files !== null && files.bytes !== null ? formatSize(files.bytes) : null;
  const trash = busy ? <VantaLoader size={16} tone="mono" /> : <Trash2 />;
  const first = () => {
    if (goes && performance.now() - openedAt.current < TOO_SOON_MS) return;
    if (goes && twice) setSure(true);
    else void run(goes);
  };

  return (
    <Dialog open onOpenChange={(next) => (next || busy ? undefined : close())}>
      <DialogContent
        art={subject.art}
        title={sure ? r.sure.title : !goes ? r.download.listTitle : setup ? r.setupDialog.title : r.download.title}
        description={subject.name}
        size={files?.path ? "md" : "sm"}
      >
        <DialogBody className="space-y-3">
          {files ? (
            <DeleteList ticks={ticks} label={r.whatLabel}>
              <DeleteRow
                icon={HardDriveDownload}
                title={r.download.row}
                {...(files.path ? { path: files.path } : {})}
                size={size ?? undefined}
                {...(ticks ? { checked: deleteFiles, disabled: busy, onChange: setDeleteFiles } : {})}
                {...(files.open ? { open: { label: r.setupDialog.openFolder, run: files.open } } : {})}
              />
            </DeleteList>
          ) : null}
          <div className="pt-1">
            {setup && files ? (
              <>
                <KeptLine>{subject.note}</KeptLine>
                {subject.canKeep ? (
                  <KeepFiles disabled={busy} onClick={() => void run(false)}>
                    {r.listOnly}
                  </KeepFiles>
                ) : null}
              </>
            ) : files === null ? (
              <KeptLine icon={Info}>{subject.note}</KeptLine>
            ) : (
              // Both lie on one another: ticking moves nothing.
              <div className="grid *:[grid-area:1/1]">
                <div className={cn(!goes && "invisible")}>
                  <KeptLine icon={Info}>
                    {unfinished ? r.download.goes : r.download.again} {r.download.own}
                  </KeptLine>
                </div>
                <div className={cn(goes && "invisible")}>
                  <KeptLine icon={Info}>{r.download.stays}</KeptLine>
                </div>
              </div>
            )}
          </div>
        </DialogBody>
        {sure ? (
          <DialogFooter key="sure">
            <Button variant="danger" disabled={busy} onClick={() => void run(true)}>
              <DeleteLabel icon={trash} text={size === null ? r.del : r.sure.yes(size)} />
            </Button>
            <Button className="flex-1" autoFocus disabled={busy} onClick={() => setSure(false)}>
              {t.common.cancel}
            </Button>
          </DialogFooter>
        ) : (
          <DialogFooter key="ask" className="justify-end">
            <Button variant="ghost" onClick={close} disabled={busy}>
              {t.common.cancel}
            </Button>
            <Button variant={goes ? "danger" : "secondary"} disabled={busy} onClick={first}>
              <DeleteLabel
                icon={goes || busy ? trash : <ListX />}
                text={!goes ? r.download.drop : size === null ? r.del : (twice ? r.delAsk : r.delSize)(size)}
                widest={files && !setup ? [r.download.drop, size === null ? r.del : r.delAsk(size)] : []}
              />
            </Button>
          </DialogFooter>
        )}
      </DialogContent>
    </Dialog>
  );
}
