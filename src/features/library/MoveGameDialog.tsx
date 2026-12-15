import { CircleAlert, CircleCheck, FolderOpen, FolderSearch, HardDriveUpload, Info } from "lucide-react";
import { type ReactNode, useEffect, useState } from "react";
import { cancelGameMove, clearGameMove, startGameMove, useGameMove } from "@/app/game-move";
import { attempt, formatBytes } from "@/app/library";
import { VantaLoader } from "@/components/brand/VantaLoader";
import { Button } from "@/components/ui/button";
import { Dialog, DialogBody, DialogContent, DialogFooter } from "@/components/ui/dialog";
import { ScanBeam } from "@/components/ui/scan-beam";
import { formatCount, getT, useT } from "@/i18n";
import { formatSpeed } from "@/lib/format";
import { dialogs, type Drive, type Game, type GameMoveProgress, type GameMoveReport, ipc } from "@/lib/tauri";
import { cn } from "@/lib/utils";
import { canCancelMove, destinationOf, driveFor, missingSpace, moveRatio } from "./move-rules";

type MovableGame = Pick<Game, "id" | "title" | "installDir">;

/**
 * Moves a game to another folder: pick → live progress → summary. Closing it
 * does not stop a running move (`app/game-move` follows it); opening it again
 * shows where it is.
 */
export function MoveGameDialog({ game, onClose }: { game: MovableGame; onClose: () => void }) {
  const t = useT().library.move;
  const moving = useGameMove((s) => s.movingId === game.id);
  const report = useGameMove((s) => (s.report?.game.id === game.id ? s.report : null));
  // Kept here: a cancelled or failed move comes back to the same choice.
  const [target, setTarget] = useState<string | null>(null);

  useEffect(() => {
    useGameMove.setState({ viewing: game.id });
    return () => {
      useGameMove.setState((s) => (s.viewing === game.id ? { viewing: null } : s));
      clearGameMove(game.id);
    };
  }, [game.id]);

  return (
    <Dialog open onOpenChange={(open) => (open ? undefined : onClose())}>
      <DialogContent
        title={moving ? t.movingTitle(game.title) : report ? t.doneTitle(game.title) : t.title(game.title)}
        description={moving ? t.background : report ? undefined : t.intro}
      >
        {moving ? <MovingView /> : report ? <DoneView report={report} onClose={onClose} /> : <PickView game={game} target={target} onTarget={setTarget} onClose={onClose} />}
      </DialogContent>
    </Dialog>
  );
}

// ── Before: where to ──────────────────────────────────────────────────────

function PickView({
  game,
  target,
  onTarget,
  onClose,
}: {
  game: MovableGame;
  target: string | null;
  onTarget: (target: string) => void;
  onClose: () => void;
}) {
  const t = useT();
  const m = t.library.move;
  const failure = useGameMove((s) => (s.failure?.gameId === game.id ? s.failure : null));
  /** `undefined` while measuring, `null` when it could not be. */
  const [size, setSize] = useState<number | null | undefined>(undefined);
  const [drives, setDrives] = useState<Drive[]>([]);

  // Sizes are cached in Rust for half an hour; the first read measures the library.
  useEffect(() => {
    let gone = false;
    ipc.storage
      .games()
      .then((games) => !gone && setSize(games.find((g) => g.gameId === game.id)?.sizeBytes ?? null))
      .catch(() => !gone && setSize(null));
    return () => {
      gone = true;
    };
  }, [game.id]);

  // Free space as of now: at the start, for every picked folder and after a failed try.
  // biome-ignore lint/correctness/useExhaustiveDependencies: they are the reasons to read again
  useEffect(() => {
    let gone = false;
    ipc.storage
      .drives(false)
      .then((d) => !gone && setDrives(d))
      .catch(() => {});
    return () => {
      gone = true;
    };
  }, [target, failure]);

  const pick = async () => {
    const picked = await dialogs.pickFolder(getT().library.move.pickTitle);
    if (!picked) return;
    clearGameMove(game.id);
    onTarget(picked);
  };

  const drive = target === null ? null : driveFor(target, drives);
  const needed = missingSpace(size ?? null, drive?.freeBytes ?? null);

  return (
    <>
      <DialogBody className="space-y-4">
        <dl className="grid grid-cols-[minmax(0,1fr)_auto] gap-x-6 rounded-xl border border-card-border px-4 py-3.5">
          <Fact term={m.from}>
            <span className="block truncate select-text" title={game.installDir}>
              {game.installDir}
            </span>
          </Fact>
          <Fact term={m.size} className="text-right">
            {size === undefined ? <span className="text-muted-foreground">{m.measuring}</span> : size === null ? "—" : formatBytes(size)}
          </Fact>
        </dl>

        <div className={cn("rounded-xl border px-4 py-3.5", needed !== null ? "border-warning/40" : "border-card-border")}>
          <div className="flex items-center gap-4">
            <div className="min-w-0 flex-1">
              <p className="text-[12px] text-faint">{target === null ? m.target : m.destination}</p>
              <p
                className={cn("numeric mt-1 truncate text-[13px] select-text", target === null ? "text-muted-foreground" : "text-foreground")}
                title={target === null ? undefined : destinationOf(target, game.installDir)}
              >
                {target === null ? <span className="font-sans">{m.noTarget}</span> : destinationOf(target, game.installDir)}
              </p>
            </div>
            <Button onClick={() => void pick()}>
              <FolderSearch />
              {target === null ? m.pick : m.change}
            </Button>
          </div>
          {target !== null ? (
            <p className={cn("mt-3 flex flex-wrap items-baseline gap-x-2 border-t border-hairline pt-3 text-[12px]", needed !== null ? "text-warning" : "text-muted-foreground")}>
              <span>{m.free(drive ? drive.mount.slice(0, 2) : target.slice(0, 2))}</span>
              <span className={cn("numeric", needed === null && "text-foreground")}>{drive ? formatBytes(drive.freeBytes) : <span className="font-sans">{m.freeUnknown}</span>}</span>
              {needed !== null ? <span className="tabular-nums">{m.tight(formatBytes(needed))}</span> : null}
            </p>
          ) : null}
        </div>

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
        <Button variant="ghost" onClick={onClose}>
          {t.common.cancel}
        </Button>
        <Button variant="primary" disabled={target === null || needed !== null} onClick={() => target !== null && void startGameMove(game, target)}>
          <HardDriveUpload />
          {m.start}
        </Button>
      </DialogFooter>
    </>
  );
}

function Fact({ term, className, children }: { term: string; className?: string; children: ReactNode }) {
  return (
    <div className={cn("min-w-0", className)}>
      <dt className="text-[12px] text-faint">{term}</dt>
      <dd className="numeric mt-1 text-[13px] text-foreground">{children}</dd>
    </div>
  );
}

// ── While it runs ─────────────────────────────────────────────────────────

const WAITING: GameMoveProgress = {
  gameId: "",
  phase: "scanning",
  copiedBytes: 0,
  totalBytes: 0,
  copiedFiles: 0,
  totalFiles: 0,
  bytesPerSec: null,
};

function MovingView() {
  const t = useT();
  const m = t.library.move;
  const p = useGameMove((s) => s.progress) ?? WAITING;
  const cancelling = useGameMove((s) => s.cancelling);
  const ratio = moveRatio(p);
  const percent = Math.floor(ratio * 100);
  const cancellable = canCancelMove(p.phase);
  const listed = p.phase !== "scanning";

  return (
    <>
      <DialogBody>
        <div className="relative rounded-xl border border-card-border px-5 py-4">
          <ScanBeam active={!cancelling} />
          <div className="flex items-end justify-between gap-4">
            <p className="numeric text-[34px] leading-none font-medium text-foreground">{listed ? t.common.percent(percent) : "—"}</p>
            <p className="min-w-0 text-right text-[13px] font-medium text-foreground" aria-live="polite">
              {cancelling ? m.cancelling : m.phases[p.phase]}
            </p>
          </div>
          <div
            role="progressbar"
            aria-label={m.progressLabel}
            aria-valuemin={0}
            aria-valuemax={100}
            aria-valuenow={listed ? percent : undefined}
            className="mt-3 h-1.5 overflow-hidden rounded-full bg-elevated"
          >
            <div className="h-full w-full origin-left rounded-full bg-brand-strong transition-transform duration-300 ease-out" style={{ transform: `scaleX(${ratio})` }} />
          </div>
          <dl className="mt-4 grid grid-cols-[minmax(0,2fr)_minmax(0,1fr)_minmax(0,1fr)] gap-4">
            <Fact term={m.copied}>{listed ? `${formatBytes(p.copiedBytes)} / ${formatBytes(p.totalBytes)}` : "—"}</Fact>
            <Fact term={m.files}>{listed ? `${formatCount(p.copiedFiles)} / ${formatCount(p.totalFiles)}` : "—"}</Fact>
            <Fact term={m.speed}>{p.bytesPerSec === null ? "—" : formatSpeed(p.bytesPerSec)}</Fact>
          </dl>
          <p className="mt-4 text-[12px] leading-relaxed text-faint">{cancellable ? m.cancelHint : m.noCancel}</p>
        </div>
      </DialogBody>
      <DialogFooter className="justify-end">
        <Button onClick={() => void cancelGameMove()} disabled={cancelling || !cancellable}>
          {cancelling ? <VantaLoader size={16} tone="mono" /> : null}
          {cancelling ? m.cancelling : m.cancel}
        </Button>
      </DialogFooter>
    </>
  );
}

// ── After ─────────────────────────────────────────────────────────────────

function DoneView({ report, onClose }: { report: GameMoveReport; onClose: () => void }) {
  const t = useT();
  const m = t.library.move;
  const old = report.sourceCleanupWarning;
  return (
    <>
      <DialogBody className="space-y-4">
        <div className="rounded-xl border border-card-border px-5 py-4">
          <p className="flex items-center gap-2 text-[13px] text-foreground tabular-nums">
            <CircleCheck className="size-4 shrink-0 text-brand" aria-hidden />
            {m.done(formatBytes(report.movedBytes), formatCount(report.movedFiles))}
          </p>
          <p className="numeric mt-2 truncate text-[12px] text-muted-foreground select-text" title={report.game.installDir}>
            {report.game.installDir}
          </p>
        </div>
        {old !== null ? (
          <div className="rounded-xl border border-warning/40 bg-warning/10 px-5 py-4 text-[12px] leading-relaxed text-foreground">
            {report.skippedLinks > 0 ? <p className="tabular-nums">{m.links(report.skippedLinks)}</p> : <p>{m.leftover}</p>}
            <p className="numeric mt-2 break-all select-text">{old}</p>
          </div>
        ) : null}
      </DialogBody>
      <DialogFooter className="justify-end">
        {old !== null ? (
          <Button className="mr-auto" onClick={() => void attempt(getT().library.notices.folderOpenFailed, () => ipc.storage.openFolder(old))}>
            <FolderOpen />
            {m.openOld}
          </Button>
        ) : null}
        <Button variant="primary" onClick={onClose}>
          {t.common.close}
        </Button>
      </DialogFooter>
    </>
  );
}
