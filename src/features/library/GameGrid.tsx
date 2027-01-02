import { Play, Star } from "lucide-react";
import { memo } from "react";
import { formatPlaytime, launchGame, mutateGame, useLibrary } from "@/app/library";
import { getT, useT } from "@/i18n";
import { cardSource } from "@/lib/copies";
import { flyToPage } from "@/lib/cover-flight";
import { gridTopOnce } from "@/app/page-scroll";
import { useUiStore } from "@/app/ui-store";
import { GameCover } from "@/components/game/GameCover";
import { PlayingBadge } from "@/components/game/PlayingBadge";
import { CoverStateBadge } from "@/components/game/PlayStateMark";
import { StoreMark } from "@/components/game/StoreMark";
import { Figure } from "@/components/ui/figure";
import { type Game, ipc } from "@/lib/tauri";
import { useVirtualGrid } from "@/lib/use-virtual-grid";
import { cn } from "@/lib/utils";

const GAP = 16;
/** Title and playtime under a cover. */
const BODY_HEIGHT = 50;
const minCardWidth = (gridWidth: number) => Math.min(Math.max(gridWidth / 9, 156), 210);

/** Virtualized 2:3 cover grid. Memo: a keystroke in the search redraws it only once the (deferred) list changes. */
export const GameGrid = memo(function GameGrid({ games }: { games: readonly Game[] }) {
  const t = useT();
  const menuCollapsed = useUiStore((s) => s.sidebarCollapsed);
  const grid = useVirtualGrid({
    count: games.length,
    minColumnWidth: minCardWidth,
    gap: GAP,
    ratio: 1.5,
    bodyHeight: BODY_HEIGHT,
    widthKey: menuCollapsed,
    startAt: gridTopOnce,
  });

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
            columnGap: GAP,
            gridTemplateColumns: `repeat(${grid.columns}, minmax(0, 1fr))`,
          }}
        >
          {games.slice(row * grid.columns, (row + 1) * grid.columns).map((game) => (
            <GameCard key={game.id} game={game} />
          ))}
        </div>
      ))}
    </div>
  );
});

function GameCard({ game }: { game: Game }) {
  const openGame = useUiStore((s) => s.openGame);
  // Per-card boolean: a status change re-renders only the card it concerns.
  const running = useLibrary((s) => game.id in s.running);
  const l = useT().library;
  const playtime = formatPlaytime(game.totalPlaytimeSecs);
  const source = cardSource(game);

  const toggleFavorite = () =>
    void mutateGame(getT().library.notices.favoriteFailed, () => ipc.library.setFavorite(game.id, !game.isFavorite));

  return (
    <article role="listitem" className="group min-w-0">
      {/* Lifted on hover and on keyboard focus only: a clicked star keeps (mouse) focus, and the card stayed up. */}
      <div className="relative transition-[translate] duration-200 ease-out group-hover:-translate-y-1 group-has-[:focus-visible]:-translate-y-1">
        <button
          type="button"
          data-cover-id={game.id}
          onClick={(e) => {
            flyToPage(game.id, e.currentTarget);
            openGame(game.id);
          }}
          aria-label={l.details(game.title)}
          className={cn(
            "block w-full overflow-hidden rounded-lg border border-hairline outline-none",
            "group-hover:border-hairline-strong",
            "focus-visible:ring-2 focus-visible:ring-ring focus-visible:ring-offset-2 focus-visible:ring-offset-canvas",
          )}
        >
          <GameCover game={game} />
          {/* Legibility for the overlays on bright covers. */}
          <span
            aria-hidden
            className="pointer-events-none absolute inset-x-px bottom-px h-1/3 rounded-b-[7px] bg-gradient-to-t from-scrim to-transparent opacity-0 transition-opacity duration-200 group-hover:opacity-100 group-has-[:focus-visible]:opacity-100"
          />
        </button>

        {/* Never as far as the star. */}
        {running ? <PlayingBadge game={game} onImage className="absolute top-2 left-2 max-w-[calc(100%-2.75rem)]" /> : null}
        <CoverStateBadge state={game.playState} className="absolute right-2 bottom-2" />

        <button
          type="button"
          onClick={toggleFavorite}
          aria-pressed={game.isFavorite}
          aria-label={game.isFavorite ? l.favoriteRemoveTitle(game.title) : l.favoriteAddTitle(game.title)}
          className={cn(
            "absolute top-2 right-2 grid size-7 place-items-center rounded-lg border outline-none transition-opacity duration-150",
            "focus-visible:opacity-100 focus-visible:ring-2 focus-visible:ring-ring",
            // On a cover, whose colours no theme knows: dark glass and white in every theme (as `PlayingBadge onImage`).
            "border-white/20 bg-black/60 backdrop-blur-sm",
            game.isFavorite ? "text-white opacity-100" : "text-white/90 opacity-0 group-hover:opacity-100 hover:text-white",
          )}
        >
          {/* 16 px with a 1.5 px line: at 14 px the outline thins to about 1 px and breaks up on light covers. */}
          <Star className="size-4" strokeWidth={2.25} fill={game.isFavorite ? "currentColor" : "none"} aria-hidden />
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

      <div className="px-0.5 pt-2.5" style={{ height: BODY_HEIGHT }}>
        <h3 className="truncate text-[13px] font-medium text-foreground" title={game.title}>
          {game.title}
        </h3>
        <p className="mt-0.5 flex items-baseline gap-2 text-[12px] text-faint">
          <span className="min-w-0 flex-1 truncate" title={playtime ?? undefined}>{playtime ? <span className="numeric"><Figure>{playtime}</Figure></span> : l.neverPlayed}</span>
          {game.playState === "playing" ? <span className="shrink-0 text-muted-foreground">{l.playState.playing}</span> : null}
          {source ? <StoreMark source={source} /> : null}
        </p>
      </div>
    </article>
  );
}
