/** Posters side by side, as the library of films and the watch catalog show them: the grid, one row of it, and the card. */
import { type ReactNode, useEffect } from "react";
import { gridTopOnce } from "@/app/page-scroll";
import { useUiStore } from "@/app/ui-store";
import { Dotted } from "@/i18n/rich";
import { flyToPage } from "@/lib/cover-flight";
import { useVirtualGrid } from "@/lib/use-virtual-grid";
import { cn } from "@/lib/utils";
import { GameCover } from "./GameCover";

const GAP = 16;
/** Two lines of a name and one of facts under a poster (`PosterCard`): a long name is not cut at the first word. */
const BODY_HEIGHT = 70;
const minCardWidth = (gridWidth: number) => Math.min(Math.max(gridWidth / 9, 156), 210);

let left: string | null = null;
/** Its page was left for the posters. */
export const backFrom = (id: string): void => void (left = id);

function usePosters(count: number, bodyHeight: number) {
  const menuCollapsed = useUiStore((s) => s.sidebarCollapsed);
  const grid = useVirtualGrid({ count, minColumnWidth: minCardWidth, gap: GAP, ratio: 1.5, bodyHeight, widthKey: menuCollapsed, startAt: gridTopOnce });
  // Back from a title's page, the keyboard goes on from its poster: there are no rows before the grid was measured.
  const measured = grid.rowHeight > 0;
  useEffect(() => {
    if (!measured) return;
    const id = left;
    left = null;
    if (id !== null) document.querySelector<HTMLElement>(`[data-cover-id="${CSS.escape(id)}"]`)?.focus({ preventScroll: true });
  }, [measured]);
  return grid;
}

const columnsOf = (columns: number) => ({ columnGap: GAP, gridTemplateColumns: `repeat(${columns}, minmax(0, 1fr))` });

interface PostersProps<T> {
  items: readonly T[];
  label: string;
  /** What stands under each poster; all are as tall. */
  bodyHeight?: number;
  /** Draws one; `at` counts from 1. */
  children: (item: T, at: number) => ReactNode;
}

/** All of them; only the rows near the window are drawn. */
export function PosterGrid<T>({ items, label, bodyHeight = BODY_HEIGHT, children }: PostersProps<T>) {
  const grid = usePosters(items.length, bodyHeight);
  const rows: number[] = [];
  for (let r = grid.firstRow; r <= grid.lastRow; r++) rows.push(r);
  return (
    <div ref={grid.ref} role="list" aria-label={label} className="relative" style={{ height: grid.totalHeight }}>
      {rows.map((row) => (
        <div key={row} className="absolute inset-x-0 grid" style={{ top: row * grid.stride, height: grid.rowHeight, ...columnsOf(grid.columns) }}>
          {items.slice(row * grid.columns, (row + 1) * grid.columns).map((item, i) => children(item, row * grid.columns + i + 1))}
        </div>
      ))}
    </div>
  );
}

/** One row: as many as stand side by side in the grid, in the same places. */
export function PosterRow<T>({ items, label, bodyHeight = BODY_HEIGHT, children }: PostersProps<T>) {
  const grid = usePosters(1, bodyHeight);
  return (
    <div ref={grid.ref} role="list" aria-label={label} className="grid" style={{ height: grid.totalHeight, ...columnsOf(grid.columns) }}>
      {grid.rowHeight > 0 ? items.slice(0, grid.columns).map((item, i) => children(item, i + 1)) : null}
    </div>
  );
}

/** A poster that opens its page, its name and one line. `children`: a button that lies on the poster. */
export function PosterCard({
  id,
  name,
  coverPath,
  line,
  strong = false,
  openLabel,
  onOpen,
  at,
  of,
  plate,
  mark,
  children,
}: {
  id: string;
  name: string;
  coverPath: string | null;
  line: string;
  /** The line asks something. */
  strong?: boolean;
  openLabel: string;
  onOpen: (id: string) => void;
  at: number;
  /** How many there are, also those that are not drawn. */
  of: number;
  /** What stands in without a picture (`GameCover`). */
  plate?: ReactNode;
  /** Lies on the poster and is always seen: how far it was watched, or that it was. */
  mark?: ReactNode;
  children?: ReactNode;
}) {
  return (
    <article role="listitem" aria-posinset={at} aria-setsize={of} className="group min-w-0">
      <div className="relative transition-[translate] duration-200 ease-out group-hover:-translate-y-1 group-has-[:focus-visible]:-translate-y-1">
        <button
          type="button"
          data-cover-id={id}
          onClick={(e) => {
            flyToPage(id, e.currentTarget);
            onOpen(id);
          }}
          aria-label={openLabel}
          className={cn(
            "block w-full overflow-hidden rounded-lg border border-hairline outline-none",
            "group-hover:border-hairline-strong",
            "focus-visible:ring-2 focus-visible:ring-ring focus-visible:ring-offset-2 focus-visible:ring-offset-canvas",
          )}
        >
          <GameCover game={{ id, title: name, coverPath }} plate={plate} />
          {mark}
          {/* The button's ground; without one the poster stays as it is. */}
          {children === undefined ? null : (
            <span
              aria-hidden
              className="pointer-events-none absolute inset-x-px bottom-px h-1/3 rounded-b-[7px] bg-gradient-to-t from-scrim to-transparent opacity-0 transition-opacity duration-200 group-hover:opacity-100 group-has-[:focus-visible]:opacity-100"
            />
          )}
        </button>
        {children}
      </div>
      <div className="px-0.5 pt-2.5" style={{ height: BODY_HEIGHT }}>
        <h3 className="line-clamp-2 text-[13px] leading-snug font-medium text-pretty text-foreground" title={name}>
          {name}
        </h3>
        <p className={cn("mt-0.5 truncate text-[12px] tabular-nums", strong ? "text-muted-foreground" : "text-faint")} title={line}>
          <Dotted text={line} />
        </p>
      </div>
    </article>
  );
}
