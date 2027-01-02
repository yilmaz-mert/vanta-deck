import { CircleAlert, FolderInput, Info, LibraryBig } from "lucide-react";
import { useEffect } from "react";
import { cancelReadyMove, placeReady, useReadyMove } from "@/app/ready-move";
import { formatSize } from "@/app/torrents";
import { useUiStore } from "@/app/ui-store";
import { VantaLoader } from "@/components/brand/VantaLoader";
import { Fact, MoveProgress } from "@/components/game/MoveProgress";
import { Button } from "@/components/ui/button";
import { Dialog, DialogBody, DialogContent, DialogFooter } from "@/components/ui/dialog";
import { Figure } from "@/components/ui/figure";
import { useT } from "@/i18n";
import { Rich } from "@/i18n/rich";
import { missingSpace } from "@/lib/folder-move";
import type { CompletedDownload } from "@/lib/tauri";
import { cn } from "@/lib/utils";
import { parentFolder } from "./install-options";
import { TargetField, useTargetFolder } from "./InstallTarget";

/**
 * A finished download that is a game already: move it next to the other games
 * or use it where it is, then the library looks at its folder. Closing the
 * dialog does not stop a running move (`app/ready-move` follows it).
 */
export function ReadyGameDialog({ item, onClose }: { item: CompletedDownload | null; onClose: () => void }) {
  const t = useT();
  const moving = useReadyMove((s) => item !== null && s.movingId === item.id);
  // Its record changes just before the move answers: the dialog waits for the answer.
  const open = item !== null && (moving || !item.inPlace);
  return (
    <Dialog open={open} onOpenChange={(o) => (o ? undefined : onClose())}>
      {open ? (
        <DialogContent title={moving ? t.library.move.movingTitle(item.suggestedName) : t.torrent.ready.title} description={moving ? t.library.move.background : t.torrent.ready.intro}>
          <ReadyFlow key={item.id} item={item} moving={moving} onClose={onClose} />
        </DialogContent>
      ) : null}
    </Dialog>
  );
}

function ReadyFlow({ item, moving, onClose }: { item: CompletedDownload; moving: boolean; onClose: () => void }) {
  const t = useT();
  const r = t.torrent.ready;
  const folder = useTargetFolder(item.suggestedName);
  const progress = useReadyMove((s) => s.progress);
  const cancelling = useReadyMove((s) => s.cancelling);
  const busy = useReadyMove((s) => s.movingId !== null);
  const failure = useReadyMove((s) => (s.failure?.id === item.id ? s.failure : null));

  useEffect(() => {
    useReadyMove.setState({ viewing: item.id });
    return () => useReadyMove.setState((s) => (s.viewing === item.id ? { viewing: null, failure: null } : s));
  }, [item.id]);

  // A copy has something to show; a move on the same drive is over before that.
  if (moving && progress !== null) return <MoveProgress progress={progress} cancelling={cancelling} onCancel={() => void cancelReadyMove()} />;

  const checked = folder.check.state === "ok" ? folder.check.target : null;
  const sameDrive = checked !== null && checked.path.slice(0, 2).toLowerCase() === item.folder.slice(0, 2).toLowerCase();
  const needed = checked === null || sameDrive ? null : missingSpace(item.totalBytes, checked.freeBytes);

  const place = async (target: string | null) => {
    if (!(await placeReady(item, target))) return;
    if (target !== null) useUiStore.getState().setInstallRoot(parentFolder(target));
    onClose();
  };

  return (
    <>
      <DialogBody className="space-y-5">
        <dl className="grid grid-cols-[minmax(0,1fr)_auto] gap-x-6 rounded-xl border border-card-border px-4 py-3.5">
          <Fact term={r.from}>
            <span className="block truncate select-text" title={item.folder}>
              {item.folder}
            </span>
          </Fact>
          <Fact term={r.size} className="text-right">
            {formatSize(item.totalBytes)}
          </Fact>
        </dl>

        <TargetField
          folder={folder}
          label={r.target}
          pickTitle={r.pickFolder}
          disabled={busy}
          note={({ freeBytes, exists }) => ({
            warn: needed !== null,
            content: (
              <>
                {sameDrive ? null : (
                  <span>
                    <Rich text={t.torrent.install.freeSpace("{free}")} values={{ free: freeBytes === null ? t.torrent.install.unknown : <span className="numeric"><Figure>{formatSize(freeBytes)}</Figure></span> }} />
                  </span>
                )}
                <span>{needed !== null ? t.library.move.tight(formatSize(needed)) : sameDrive ? r.sameDrive : r.otherDrive}</span>
                {exists ? <span className="text-faint">{r.onlyEmpty}</span> : null}
              </>
            ),
          })}
        />

        <p className="flex items-start gap-2 text-[12px] leading-relaxed text-muted-foreground">
          <Info className="mt-px size-3.5 shrink-0 text-faint" aria-hidden />
          {r.noSharing}
        </p>

        {failure ? (
          <p
            role="alert"
            className={cn("flex items-start gap-2 text-[12px] leading-relaxed tabular-nums", failure.cancelled ? "text-muted-foreground" : "text-destructive")}
          >
            {failure.cancelled ? <Info className="mt-px size-3.5 shrink-0" aria-hidden /> : <CircleAlert className="mt-px size-3.5 shrink-0" aria-hidden />}
            {failure.message}
          </p>
        ) : null}
      </DialogBody>
      <DialogFooter className="justify-end">
        <Button onClick={() => void place(null)} disabled={busy}>
          <LibraryBig />
          {r.keep}
        </Button>
        <Button variant="primary" onClick={() => checked && void place(checked.path)} disabled={busy || checked === null || needed !== null}>
          {moving ? <VantaLoader size={16} tone="mono" /> : <FolderInput />}
          {r.move}
        </Button>
      </DialogFooter>
    </>
  );
}
