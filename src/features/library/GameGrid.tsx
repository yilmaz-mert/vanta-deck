import { Play, Star } from "lucide-react";
import { formatPlaytime, launchGame, mutateGame, useLibrary } from "@/app/library";
import { getT, useT } from "@/i18n";
import { type CardDensity, useUiStore } from "@/app/ui-store";
import { GameCover } from "@/components/game/GameCover";
import { PlayingBadge } from "@/components/game/PlayingBadge";
import { type Game, ipc } from "@/lib/tauri";
import { cn } from "@/lib/utils";
import { useVirtualGrid } from "./useVirtualGrid";

const DENSITY_METRICS: Record<CardDensity, { gap: number; bodyHeight: number; minWidth: (gridWidth: number) => number }> = {
  comfortable: {
    gap: 20,
    bodyHeight: 50,
    minWidth: (gridWidth) => Math.min(Math.max(gridWidth / 9, 156), 210),
  },
  compact: {
    gap: 12,
    bodyHeight: 42,
    minWidth: (gridWidth) => Math.min(Math.max(gridWidth / 11, 128), 168),
  },
};

/** Virtualized 2:3 cover grid. */
export function GameGrid({ games }: { games: readonly Game[] }) {
  const t = useT();
  const density = useUiStore((s) => s.prefs.cardDensity);
  const { gap, bodyHeight, minWidth } = DENSITY_METRICS[density];
  const grid = useVirtualGrid({ count: games.length, minColumnWidth: minWidth, gap, ratio: 1.5, bodyHeight });

  const rows: number[] = [];
  for (let r = grid.firstRow; r <= grid.lastRow; r++) rows.push(r);

  return (
    <div ref={grid.ref} role="list" aria-label={t.library.games} className="relative" style={{ height: grid.totalHeight }}>
      {rows.map((row) => (
        <div
          key={row}
          className="absolute inset-x-0 grid"
          style={{
            top: row * grid.stride,
            height: grid.rowHeight,
            columnGap: gap,
            gridTemplateColumns: `repeat(${grid.columns}, minmax(0, 1fr))`,
          }}
        >
          {games.slice(row * grid.columns, (row + 1) * grid.columns).map((game) => (
            <GameCard key={game.id} game={game} compact={density === "compact"} bodyHeight={bodyHeight} />
          ))}
        </div>
      ))}
    </div>
  );
}

function GameCard({ game, compact, bodyHeight }: { game: Game; compact: boolean; bodyHeight: number }) {
  const openGame = useUiStore((s) => s.openGame);
  // Per-card boolean: a status change re-renders only the card it concerns.
  const running = useLibrary((s) => game.id in s.running);
  const l = useT().library;
  const playtime = formatPlaytime(game.totalPlaytimeSecs);

  const toggleFavorite = () =>
    void mutateGame(getT().library.notices.favoriteFailed, () => ipc.library.setFavorite(game.id, !game.isFavorite));

  return (
    <article role="listitem" className="group min-w-0">
      <div className="relative transition-[translate] duration-200 ease-out group-focus-within:-translate-y-1 group-hover:-translate-y-1">
        <button
          type="button"
          onClick={() => openGame(game.id)}
          aria-label={l.details(game.title)}
          className={cn(
            "block w-full overflow-hidden rounded-[12px] border border-hairline outline-none",
            "group-hover:border-hairline-strong",
            "focus-visible:ring-2 focus-visible:ring-ring focus-visible:ring-offset-2 focus-visible:ring-offset-canvas",
          )}
        >
          <GameCover game={game} />
          {/* Legibility for the overlays on bright covers. */}
          <span
            aria-hidden
            className="pointer-events-none absolute inset-x-px bottom-px h-1/3 rounded-b-[11px] bg-gradient-to-t from-scrim to-transparent opacity-0 transition-opacity duration-200 group-focus-within:opacity-100 group-hover:opacity-100"
          />
        </button>

        {running ? <PlayingBadge className="absolute top-2 left-2" /> : null}

        <button
          type="button"
          onClick={toggleFavorite}
          aria-pressed={game.isFavorite}
          aria-label={game.isFavorite ? l.favoriteRemoveTitle(game.title) : l.favoriteAddTitle(game.title)}
          className={cn(
            "absolute top-2 right-2 grid size-7 place-items-center rounded-lg border outline-none transition-opacity duration-150",
            "focus-visible:opacity-100 focus-visible:ring-2 focus-visible:ring-ring",
            game.isFavorite
              ? "border-hairline-strong bg-scrim text-brand-alt opacity-100"
              : "border-hairline bg-scrim text-muted-foreground opacity-0 group-hover:opacity-100 hover:text-foreground",
          )}
        >
          <Star className="size-3.5" fill={game.isFavorite ? "currentColor" : "none"} aria-hidden />
        </button>

        {running ? null : (
          <button
            type="button"
            onClick={() => void launchGame(game)}
            aria-label={l.playTitle(game.title)}
            className={cn(
              "absolute bottom-2.5 left-2.5 inline-flex h-8 items-center gap-1.5 rounded-lg bg-brand-strong px-3 text-[12px] font-medium text-primary-foreground outline-none",
              "opacity-0 transition-opacity duration-150 group-hover:opacity-100 focus-visible:opacity-100 focus-visible:ring-2 focus-visible:ring-ring focus-visible:ring-offset-2 focus-visible:ring-offset-canvas",
              "hover:bg-brand-strong-hover",
            )}
          >
            <Play className="size-3.5" fill="currentColor" aria-hidden />
            {l.play}
          </button>
        )}
      </div>

      <div className={cn("px-0.5", compact ? "pt-1.5" : "pt-2.5")} style={{ height: bodyHeight }}>
        <h3 className={cn("truncate font-medium text-foreground", compact ? "text-[12.5px]" : "text-[13px]")} title={game.title}>
          {game.title}
        </h3>
        <p className={cn("truncate text-faint", compact ? "text-[11px]" : "mt-0.5 text-[12px]")}>
          {playtime ? <span className="numeric">{playtime}</span> : l.neverPlayed}
        </p>
      </div>
    </article>
  );
}
