import { Play } from "lucide-react";
import { memo, useEffect } from "react";
import { watchTitle } from "@/app/media";
import { gridTopOnce } from "@/app/page-scroll";
import { useCanWatch } from "@/app/player";
import { useUiStore } from "@/app/ui-store";
import { GameCover } from "@/components/game/GameCover";
import { useT } from "@/i18n";
import { Dotted } from "@/i18n/rich";
import { flyToPage } from "@/lib/cover-flight";
import type { TitleCard } from "@/lib/tauri";
import { useVirtualGrid } from "@/lib/use-virtual-grid";
import { cn } from "@/lib/utils";
import { cardLine } from "./media-view";

const GAP = 16;
/** Name and line under a poster. */
const BODY_HEIGHT = 50;
const minCardWidth = (gridWidth: number) => Math.min(Math.max(gridWidth / 9, 156), 210);

let leftTitle: string | null = null;
/** Its page was left for the grid. */
export const backFrom = (id: string): void => void (leftTitle = id);

/** The library's grid, with films. `now`: a time was picked, so each says when it would end. */
export const MediaGrid = memo(function MediaGrid({ titles, now }: { titles: readonly TitleCard[]; now: number | null }) {
  const t = useT().media;
  const menuCollapsed = useUiStore((s) => s.sidebarCollapsed);
  const grid = useVirtualGrid({ count: titles.length, minColumnWidth: minCardWidth, gap: GAP, ratio: 1.5, bodyHeight: BODY_HEIGHT, widthKey: menuCollapsed, startAt: gridTopOnce });
  // Back from a title's page, the keyboard goes on from its poster: there are no rows before the grid was measured.
  const measured = grid.rowHeight > 0;
  useEffect(() => {
    if (!measured) return;
    const id = leftTitle;
    leftTitle = null;
    if (id !== null) document.querySelector<HTMLElement>(`[data-cover-id="${CSS.escape(id)}"]`)?.focus({ preventScroll: true });
  }, [measured]);
  const rows: number[] = [];
  for (let r = grid.firstRow; r <= grid.lastRow; r++) rows.push(r);
  return (
    <div ref={grid.ref} role="list" aria-label={t.list} className="relative" style={{ height: grid.totalHeight }}>
      {rows.map((row) => (
        <div key={row} className="absolute inset-x-0 grid" style={{ top: row * grid.stride, height: grid.rowHeight, columnGap: GAP, gridTemplateColumns: `repeat(${grid.columns}, minmax(0, 1fr))` }}>
          {titles.slice(row * grid.columns, (row + 1) * grid.columns).map((title, i) => (
            <MediaCard key={title.id} title={title} now={now} at={row * grid.columns + i + 1} of={titles.length} />
          ))}
        </div>
      ))}
    </div>
  );
});

function MediaCard({ title, now, at, of }: { title: TitleCard; now: number | null; at: number; of: number }) {
  const m = useT();
  const c = m.media.card;
  const openTitle = useUiStore((s) => s.openTitle);
  const canWatch = useCanWatch();
  const line = cardLine(title, now, m);
  return (
    <article role="listitem" aria-posinset={at} aria-setsize={of} className="group min-w-0">
      <div className="relative transition-[translate] duration-200 ease-out group-hover:-translate-y-1 group-has-[:focus-visible]:-translate-y-1">
        <button
          type="button"
          data-cover-id={title.id}
          onClick={(e) => {
            flyToPage(title.id, e.currentTarget);
            openTitle(title.id);
          }}
          aria-label={c.open(title.name)}
          className={cn(
            "block w-full overflow-hidden rounded-[12px] border border-hairline outline-none",
            "group-hover:border-hairline-strong",
            "focus-visible:ring-2 focus-visible:ring-ring focus-visible:ring-offset-2 focus-visible:ring-offset-canvas",
          )}
        >
          <GameCover game={{ id: title.id, title: title.name, coverPath: title.coverPath }} />
          <span
            aria-hidden
            className="pointer-events-none absolute inset-x-px bottom-px h-1/3 rounded-b-[11px] bg-gradient-to-t from-scrim to-transparent opacity-0 transition-opacity duration-200 group-hover:opacity-100 group-has-[:focus-visible]:opacity-100"
          />
        </button>
        {canWatch && title.upNext !== null ? (
          <button
            type="button"
            onClick={() => watchTitle(title)}
            aria-label={title.goesOn ? c.goOn(title.name) : c.watch(title.name)}
            className={cn(
              "absolute bottom-2.5 left-2.5 inline-flex h-8 items-center gap-1.5 rounded-lg bg-brand-strong px-3 text-[12px] font-medium text-primary-foreground outline-none",
              "opacity-0 transition-opacity duration-150 group-hover:opacity-100 focus-visible:opacity-100 focus-visible:ring-2 focus-visible:ring-ring focus-visible:ring-offset-2 focus-visible:ring-offset-canvas",
              "hover:bg-brand-strong-hover",
            )}
          >
            <Play className="size-3.5" fill="currentColor" aria-hidden />
            {title.goesOn ? m.player.goOn : m.player.watch}
          </button>
        ) : null}
      </div>
      <div className="px-0.5 pt-2.5" style={{ height: BODY_HEIGHT }}>
        <h3 className="truncate text-[13px] font-medium text-foreground" title={title.name}>
          {title.name}
        </h3>
        <p className={cn("mt-0.5 truncate text-[12px] tabular-nums", title.ask !== null ? "text-muted-foreground" : "text-faint")} title={line}>
          <Dotted text={line} />
        </p>
      </div>
    </article>
  );
}
