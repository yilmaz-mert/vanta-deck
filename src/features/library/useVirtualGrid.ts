/**
 * Row virtualization for a responsive grid of fixed-ratio cards that scrolls
 * with the page (`[data-scroll-root]`, the shell's `<main>`).
 *
 * Columns follow the container width; a row is `columnWidth × ratio +
 * bodyHeight` tall. Only rows inside the viewport (± `overscan`) render, and
 * the hook re-renders only when that row window or the column count changes —
 * not on every scroll event.
 */
import { useLayoutEffect, useRef, useState } from "react";

interface Options {
  count: number;
  /** From the grid's width; must be a stable function. */
  minColumnWidth: (gridWidth: number) => number;
  gap: number;
  /** Card height ÷ width of the media part (2:3 cover → 1.5). */
  ratio: number;
  /** Fixed height below the media (title, meta). */
  bodyHeight: number;
  overscan?: number;
  /** Where the page should stand when the grid appears; must be a stable function. `0` leaves it alone. */
  startAt?: () => number;
}

interface Layout {
  columns: number;
  rowHeight: number;
  first: number;
  last: number;
}

export function useVirtualGrid({ count, minColumnWidth, gap, ratio, bodyHeight, overscan = 2, startAt }: Options) {
  const ref = useRef<HTMLDivElement>(null);
  const [layout, setLayout] = useState<Layout>({ columns: 1, rowHeight: 0, first: 0, last: 0 });

  useLayoutEffect(() => {
    const grid = ref.current;
    const scroller = grid?.closest<HTMLElement>("[data-scroll-root]");
    if (!grid || !scroller) return;

    const size = () => {
      const width = grid.clientWidth;
      const columns = Math.max(1, Math.floor((width + gap) / (minColumnWidth(width) + gap)));
      const columnWidth = (width - gap * (columns - 1)) / columns;
      return { columns, rowHeight: Math.round(columnWidth * ratio + bodyHeight) };
    };

    let frame = 0;
    const measure = () => {
      frame = 0;
      const { columns, rowHeight } = size();
      const stride = rowHeight + gap;
      // Grid top relative to the visible top of the scroller (negative once scrolled past).
      const offset = grid.getBoundingClientRect().top - scroller.getBoundingClientRect().top;
      const first = Math.max(0, Math.floor(-offset / stride) - overscan);
      const last = Math.max(first, Math.floor((scroller.clientHeight - offset) / stride) + overscan);
      setLayout((prev) =>
        prev.columns === columns && prev.rowHeight === rowHeight && prev.first === first && prev.last === last
          ? prev
          : { columns, rowHeight, first, last },
      );
    };
    const schedule = () => {
      if (!frame) frame = requestAnimationFrame(measure);
    };

    // The grid has no height until its first measured render, and a page cannot
    // scroll past its end: give it the height now, so the first rows are the right ones.
    const top = startAt?.() ?? 0;
    if (top > 0) {
      const { columns, rowHeight } = size();
      grid.style.height = `${Math.ceil(count / columns) * (rowHeight + gap) - gap}px`;
      scroller.scrollTop = top;
    }
    measure();
    scroller.addEventListener("scroll", schedule, { passive: true });
    const observer = new ResizeObserver(schedule);
    observer.observe(grid);
    observer.observe(scroller);
    return () => {
      scroller.removeEventListener("scroll", schedule);
      observer.disconnect();
      cancelAnimationFrame(frame);
    };
    // `count` is read for the starting place only: typing in the search must not measure again.
  }, [gap, minColumnWidth, ratio, bodyHeight, overscan, startAt]);

  const rows = Math.ceil(count / layout.columns);
  const stride = layout.rowHeight + gap;
  return {
    ref,
    columns: layout.columns,
    rowHeight: layout.rowHeight,
    stride,
    totalHeight: rows > 0 ? rows * stride - gap : 0,
    firstRow: layout.first,
    lastRow: Math.min(layout.last, rows - 1),
  };
}
