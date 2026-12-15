import { HardDriveUpload } from "lucide-react";
import { lazy, Suspense, useState } from "react";
import { useGameMove } from "@/app/game-move";
import { useLibrary } from "@/app/library";
import { VantaLoader } from "@/components/brand/VantaLoader";
import { Button } from "@/components/ui/button";
import { useT } from "@/i18n";
import type { Game } from "@/lib/tauri";
import { moveBlock, moveRatio } from "./move-rules";

const MoveGameDialog = lazy(() => import("./MoveGameDialog").then((m) => ({ default: m.MoveGameDialog })));

/** Whether (and why not) a game can be moved, and how far its own move is. */
function useMove(game: Pick<Game, "id" | "installDir" | "steamAppId">, folderMissing: boolean) {
  const m = useT().library.move;
  const percent = useT().common.percent;
  const running = useLibrary((s) => s.running[game.id] !== undefined);
  const movingId = useGameMove((s) => s.movingId);
  const ratio = useGameMove((s) => (s.movingId === game.id && s.progress ? moveRatio(s.progress) : 0));
  const block = moveBlock(game, { running, movingId, folderMissing });
  const moving = movingId === game.id;
  return {
    block,
    moving,
    reason: block === null ? null : m.blocked[block],
    status: moving ? m.inProgress(String(percent(Math.floor(ratio * 100)))) : null,
  };
}

/** "Başka Diske Taşı" in a table row: an icon; a disabled one says why on hover. */
export function MoveGameIconButton({ gameId, folderMissing }: { gameId: string; folderMissing: boolean }) {
  const game = useLibrary((s) => s.games.find((g) => g.id === gameId));
  return game ? <IconButton game={game} folderMissing={folderMissing} /> : null;
}

function IconButton({ game, folderMissing }: { game: Game; folderMissing: boolean }) {
  const m = useT().library.move;
  const [open, setOpen] = useState(false);
  const { block, moving, reason, status } = useMove(game, folderMissing);
  const text = reason ?? status ?? m.action;
  return (
    <>
      <Button
        size="icon"
        variant="ghost"
        disabled={block !== null}
        title={text}
        aria-label={reason === null ? (status ?? m.actionOf(game.title)) : `${m.actionOf(game.title)}. ${reason}`}
        onClick={() => setOpen(true)}
      >
        {moving ? <VantaLoader size={16} tone="mono" /> : <HardDriveUpload aria-hidden />}
      </Button>
      <Suspense fallback={null}>{open ? <MoveGameDialog game={game} onClose={() => setOpen(false)} /> : null}</Suspense>
    </>
  );
}

/** The game page's row: what moving does, or why it is not possible now. */
export function MoveGameRow({ game }: { game: Game }) {
  const m = useT().library.move;
  const [open, setOpen] = useState(false);
  const { block, moving, reason, status } = useMove(game, false);
  return (
    <div className="flex items-center gap-6 border-t border-hairline px-5 py-4">
      <div className="min-w-0 flex-1">
        <p className="text-[13px] font-medium text-foreground">{m.action}</p>
        <p id="move-game-desc" className="mt-0.5 max-w-[72ch] text-[12px] leading-relaxed text-faint">
          {reason ?? m.hint}
        </p>
      </div>
      <Button size="sm" disabled={block !== null} title={reason ?? undefined} aria-describedby="move-game-desc" onClick={() => setOpen(true)}>
        {moving ? <VantaLoader size={16} tone="mono" /> : <HardDriveUpload />}
        <span className="tabular-nums">{status ?? m.action}</span>
      </Button>
      <Suspense fallback={null}>{open ? <MoveGameDialog game={game} onClose={() => setOpen(false)} /> : null}</Suspense>
    </div>
  );
}
