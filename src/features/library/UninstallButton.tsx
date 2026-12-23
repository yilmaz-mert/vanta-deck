import { Trash2 } from "lucide-react";
import { useGameMove } from "@/app/game-move";
import { useLibrary } from "@/app/library";
import { openUninstall, useUninstall } from "@/app/uninstall";
import { VantaLoader } from "@/components/brand/VantaLoader";
import { Button } from "@/components/ui/button";
import { BusyButton } from "@/components/ui/busy-button";
import { useT } from "@/i18n";
import type { Game } from "@/lib/tauri";
import { uninstallBlock } from "@/lib/uninstall-rules";

/** Whether (and why not) a game can be removed from the disk. */
function useRemoval(gameId: string) {
  const u = useT().library.uninstall;
  const running = useLibrary((s) => s.running[gameId] !== undefined);
  const movingId = useGameMove((s) => s.movingId);
  const removingId = useUninstall((s) => s.working?.gameId ?? null);
  const block = uninstallBlock(gameId, { running, movingId, removingId });
  return { removing: removingId === gameId, reason: block === null ? null : u.blocked[block] };
}

/** "Oyunu kaldır" as an icon (table rows, the top of the game's page); a disabled one says why on hover. */
export function UninstallIconButton({ gameId, className }: { gameId: string; className?: string }) {
  const u = useT().library.uninstall;
  const game = useLibrary((s) => s.games.find((g) => g.id === gameId));
  const { removing, reason } = useRemoval(gameId);
  if (!game) return null;
  const status = removing ? u.working : null;
  return (
    <Button
      size="icon"
      variant="ghost"
      className={className}
      disabled={reason !== null}
      title={reason ?? status ?? u.action}
      aria-label={reason === null ? (status ?? u.actionOf(game.title)) : `${u.actionOf(game.title)}. ${reason}`}
      onClick={() => openUninstall(game)}
    >
      {removing ? <VantaLoader size={16} tone="mono" /> : <Trash2 aria-hidden />}
    </Button>
  );
}

/** The game page's row: what removing does, or why it is not possible now. */
export function UninstallRow({ game }: { game: Game }) {
  const u = useT().library.uninstall;
  const { removing, reason } = useRemoval(game.id);
  return (
    <div className="flex items-center gap-6 border-t border-hairline px-5 py-4">
      <div className="min-w-0 flex-1">
        <p className="text-[13px] font-medium text-foreground">{u.action}</p>
        <p id="uninstall-game-desc" className="mt-0.5 max-w-[72ch] text-[12px] leading-relaxed text-faint">
          {reason ?? u.hint}
        </p>
      </div>
      <BusyButton busy={removing} icon={<Trash2 />} size="sm" disabled={reason !== null} title={reason ?? undefined} aria-label={u.actionOf(game.title)} aria-describedby="uninstall-game-desc" onClick={() => openUninstall(game)}>
        {u.short}
      </BusyButton>
    </div>
  );
}
