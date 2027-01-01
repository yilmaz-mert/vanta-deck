import { ArrowRightLeft, Film, History, Hourglass, type LucideIcon, PackageOpen, Power, Trash2 } from "lucide-react";
import { quitAnyway, stay, useQuit } from "@/app/quit";
import { Button } from "@/components/ui/button";
import { Dialog, DialogBody, DialogContent, DialogFooter } from "@/components/ui/dialog";
import { useT } from "@/i18n";
import type { BusyKind } from "@/lib/tauri";

/** The work that ends with the app (`BusyKind::ends_with_app` in Rust); anything else is not asked about. */
const WORK: Partial<Record<BusyKind, { text: "install" | "gameMove" | "gameRemoval" | "saveRestore" | "watchingDownload"; icon: LucideIcon }>> = {
  install: { text: "install", icon: PackageOpen },
  gameMove: { text: "gameMove", icon: ArrowRightLeft },
  gameRemoval: { text: "gameRemoval", icon: Trash2 },
  saveRestore: { text: "saveRestore", icon: History },
  watchingDownload: { text: "watchingDownload", icon: Film },
};

/** Quitting would cut something short: what, what becomes of it, and the way out. */
export function QuitHost() {
  const q = useT().shell.quit;
  const items = useQuit((s) => s.items);

  return (
    <Dialog open={items !== null} onOpenChange={(open) => (open ? undefined : stay())}>
      {items ? (
        <DialogContent size="sm" title={q.title} description={q.body(items.length)}>
          <DialogBody>
            <ul className="flex flex-col gap-4">
              {items.map((item) => {
                const work = WORK[item.kind];
                const Icon = work?.icon ?? Hourglass;
                const { label, effect } = q.work[work?.text ?? "other"];
                return (
                  <li key={`${item.kind}:${item.title}`} className="flex items-start gap-3">
                    <span aria-hidden className="grid size-9 shrink-0 place-items-center rounded-lg border border-hairline bg-elevated">
                      <Icon className="size-4 text-brand" />
                    </span>
                    <div className="min-w-0 flex-1">
                      <p className="text-[13px] font-medium break-words text-foreground">
                        {label}: {item.title}
                      </p>
                      <p className="mt-0.5 text-[13px] leading-relaxed text-muted-foreground">{effect}</p>
                    </div>
                  </li>
                );
              })}
            </ul>
          </DialogBody>
          <DialogFooter className="justify-end">
            <Button variant="ghost" onClick={() => void quitAnyway()}>
              <Power />
              {q.confirm}
            </Button>
            <Button variant="primary" autoFocus onClick={stay}>
              {q.stay}
            </Button>
          </DialogFooter>
        </DialogContent>
      ) : null}
    </Dialog>
  );
}
