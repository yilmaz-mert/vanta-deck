import { Gamepad2 } from "lucide-react";
import { setGameMode, useGameMode } from "@/app/game-mode";
import { hasFailure, onFor } from "@/app/game-mode-view";
import { useT } from "@/i18n";
import { cn } from "@/lib/utils";
import { OnFor } from "./OnFor";

/**
 * The tray widget's game mode switch (variant A), at the right of Quick
 * Launch's heading. Off: a quiet "Oyun modu"; on: a brand tint and how long
 * it has been on; an amber dot when a part failed. Two layers in one grid
 * cell cross-fade (opacity only), so the pill keeps the wider one's width.
 */
export function GameModePill({ className }: { className?: string }) {
  const m = useT();
  const t = m.gameMode;
  const view = useGameMode((s) => s.view);
  const switching = useGameMode((s) => s.switching);
  const on = view?.on === true;
  const failed = hasFailure(view);
  const label = on ? t.onFor(onFor(view, Date.now() / 1000, m.library.time)) + (failed ? t.stepFailed : "") : t.turnOn;
  return (
    <button
      type="button"
      aria-pressed={on}
      aria-label={label}
      aria-busy={switching}
      title={label}
      disabled={view === null}
      onClick={() => void setGameMode(!on)}
      className={cn(
        "relative grid h-6 shrink-0 rounded-md border border-hairline text-[12px] font-medium whitespace-nowrap outline-none",
        "transition-colors duration-150 focus-visible:ring-2 focus-visible:ring-ring disabled:opacity-60",
        on ? "text-foreground" : "text-muted-foreground hover:border-hairline-strong hover:bg-elevated hover:text-foreground",
        switching && "cursor-progress",
        className,
      )}
    >
      <span
        aria-hidden
        className={cn("absolute -inset-px rounded-md border border-brand/35 bg-brand/10 transition-opacity duration-200", on ? "opacity-100" : "opacity-0")}
      />
      <span aria-hidden className={cn("relative col-start-1 row-start-1 flex items-center justify-center gap-1.5 px-2 transition-opacity duration-200", on && "opacity-0")}>
        <Gamepad2 className="size-3.5" />
        {t.title}
      </span>
      <span aria-hidden className={cn("relative col-start-1 row-start-1 flex items-center justify-center gap-1.5 px-2 transition-opacity duration-200", !on && "opacity-0")}>
        {failed ? <span className="size-1.5 rounded-full bg-warning" /> : <Gamepad2 className="size-3.5 text-brand" />}
        {t.on}
        <span className="text-faint">·</span>
        <span className="numeric">{on ? <OnFor since={view.since} /> : m.library.time.minutes(0)}</span>
      </span>
    </button>
  );
}
