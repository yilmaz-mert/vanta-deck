import { X } from "lucide-react";
import type { ReactNode } from "react";
import { formatBytes } from "@/app/library";
import { BusyButton } from "@/components/ui/busy-button";
import { DialogBody, DialogFooter } from "@/components/ui/dialog";
import { ProgressBar } from "@/components/ui/progress-bar";
import { ScanBeam } from "@/components/ui/scan-beam";
import { formatCount, useT } from "@/i18n";
import { canCancelMove, moveRatio } from "@/lib/folder-move";
import { formatPercent, formatSpeed } from "@/lib/format";
import type { GameMoveProgress } from "@/lib/tauri";
import { cn } from "@/lib/utils";

/** A term and its value: measured in mono, a `count` of things in the interface face. */
export function Fact({ term, count = false, className, children }: { term: string; count?: boolean; className?: string; children: ReactNode }) {
  return (
    <div className={cn("min-w-0", className)}>
      <dt className="text-[12px] text-faint">{term}</dt>
      <dd className={cn("mt-1 text-[13px] text-foreground", count ? "tabular-nums" : "numeric")}>{children}</dd>
    </div>
  );
}

const WAITING: GameMoveProgress = {
  gameId: "",
  phase: "scanning",
  copiedBytes: 0,
  totalBytes: 0,
  copiedFiles: 0,
  totalFiles: 0,
  bytesPerSec: null,
};

/** The body and footer of a dialog while a folder is being moved. `progress` is `null` until the first event. */
export function MoveProgress({ progress, cancelling, onCancel }: { progress: GameMoveProgress | null; cancelling: boolean; onCancel: () => void }) {
  const t = useT();
  const m = t.library.move;
  const p = progress ?? WAITING;
  const ratio = moveRatio(p);
  const cancellable = canCancelMove(p.phase);
  const listed = p.phase !== "scanning";

  return (
    <>
      <DialogBody>
        <div className="relative rounded-xl border border-card-border px-5 py-4">
          <ScanBeam active={!cancelling} />
          <div className="flex items-end justify-between gap-4">
            <p className="numeric text-[28px] leading-none font-medium text-foreground">{listed ? formatPercent(ratio) : "—"}</p>
            <p className="min-w-0 text-right text-[13px] font-medium text-foreground" aria-live="polite">
              {cancelling ? m.cancelling : m.phases[p.phase]}
            </p>
          </div>
          <ProgressBar
            className="mt-3"
            label={m.progressLabel}
            value={listed ? ratio : null}
            state={cancelling ? "muted" : p.phase === "verifying" ? "neutral" : "normal"}
          />
          <dl className="mt-4 grid grid-cols-[minmax(0,2fr)_minmax(0,1fr)_minmax(0,1fr)] gap-4">
            <Fact term={m.copied}>{listed ? `${formatBytes(p.copiedBytes)} / ${formatBytes(p.totalBytes)}` : "—"}</Fact>
            <Fact term={m.files} count>{listed ? `${formatCount(p.copiedFiles)} / ${formatCount(p.totalFiles)}` : "—"}</Fact>
            <Fact term={m.speed}>{p.bytesPerSec === null || cancelling ? "—" : formatSpeed(p.bytesPerSec)}</Fact>
          </dl>
          <p className="mt-4 text-[12px] leading-relaxed text-faint">{cancellable ? m.cancelHint : m.noCancel}</p>
        </div>
      </DialogBody>
      <DialogFooter className="justify-end">
        <BusyButton busy={cancelling} icon={<X aria-hidden />} onClick={onCancel} disabled={cancelling || !cancellable}>
          {m.cancel}
        </BusyButton>
      </DialogFooter>
    </>
  );
}
