import { AppWindow, ArrowDownToLine, ArrowRightLeft, CloudUpload, Eraser, ExternalLink, Film, Gamepad2, History, type LucideIcon, PackageOpen, RotateCw, Trash2 } from "lucide-react";
import { Button } from "@/components/ui/button";
import { Dialog, DialogBody, DialogContent, DialogFooter } from "@/components/ui/dialog";
import { useT } from "@/i18n";
import type { BusyKind } from "@/lib/tauri";
import { closeUpdateQuestion, confirmUpdate, openUpdateNotes, useUpdate } from "./store";

const ICONS: Record<BusyKind, LucideIcon> = {
  game: Gamepad2,
  install: PackageOpen,
  setupWizard: AppWindow,
  gameMove: ArrowRightLeft,
  gameRemoval: Trash2,
  uninstaller: Eraser,
  saveRestore: History,
  saveBackup: CloudUpload,
  download: ArrowDownToLine,
  watching: Film,
  watchingDownload: Film,
};

/**
 * The question before the app closes for an update (0.2.2): in the middle of
 * the window, not a corner notice, since the answer closes the app. It names
 * what is going on and what the restart does to it; with nothing going on,
 * restarting is the first button, else staying is.
 */
export function UpdateQuestion() {
  const t = useT().shell.update;
  const asking = useUpdate((s) => s.asking);
  const phase = useUpdate((s) => s.status?.phase);
  const ready = asking && phase?.state === "ready" ? phase : null;

  return (
    <Dialog open={ready !== null} onOpenChange={(open) => (open ? undefined : closeUpdateQuestion())}>
      {ready ? (
        <DialogContent title={t.ask.title(ready.version)} description={t.ask.body}>
          {ready.waiting.length > 0 ? (
            <DialogBody>
              <p className="mb-3 text-[13px] text-muted-foreground">{t.ask.busy(ready.waiting.length)}</p>
              <ul className="flex flex-col gap-4">
                {ready.waiting.map((item) => {
                  const Icon = ICONS[item.kind];
                  return (
                    <li key={`${item.kind}:${item.title}`} className="flex items-start gap-3">
                      <span aria-hidden className="grid size-9 shrink-0 place-items-center rounded-lg border border-hairline bg-elevated">
                        <Icon className="size-4 text-brand" />
                      </span>
                      <div className="min-w-0 flex-1">
                        <p className="text-[13px] font-medium break-words text-foreground">
                          {t.kinds[item.kind]}: {item.title}
                        </p>
                        <p className="mt-0.5 text-[13px] leading-relaxed text-muted-foreground">{t.ask.effects[item.kind]}</p>
                      </div>
                    </li>
                  );
                })}
              </ul>
            </DialogBody>
          ) : null}
          <DialogFooter>
            <Button variant="ghost" className="mr-auto" onClick={openUpdateNotes}>
              <ExternalLink />
              {t.ask.notes}
            </Button>
            <Button variant="ghost" autoFocus={ready.waiting.length > 0} onClick={closeUpdateQuestion}>
              {t.ask.later}
            </Button>
            <Button variant="primary" autoFocus={ready.waiting.length === 0} onClick={() => void confirmUpdate()}>
              <RotateCw />
              {ready.waiting.length > 0 ? t.ask.confirmAnyway : t.ask.confirm}
            </Button>
          </DialogFooter>
        </DialogContent>
      ) : null}
    </Dialog>
  );
}
