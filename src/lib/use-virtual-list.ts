/**
 * Virtualization for a list that scrolls with the page (`[data-scroll-root]`), whose rows have a few
 * fixed heights (a heading, an entry). Only the rows near the window are drawn; the hook renders again
 * only when that window changes, not on every scroll event.
 */
import { useLayoutEffect, useRef, useState } from "react";

export function useVirtualList(heights: readonly number[], overscan = 6) {
  const ref = useRef<HTMLDivElement>(null);
  // Where each row starts, and the whole height.
  const tops: number[] = [];
  let total = 0;
  for (const h of heights) {
    tops.push(total);
    total += h;
  }
  const at = useRef({ tops, total });
  at.current = { tops, total };
  const again = useRef<(() => void) | null>(null);
  const [range, setRange] = useState({ first: 0, last: -1 });

  useLayoutEffect(() => {
    const list = ref.current;
    const scroller = list?.closest<HTMLElement>("[data-scroll-root]");
    if (!list || !scroller) return;
    let frame = 0;
    const measure = () => {
      frame = 0;
      const { tops: starts, total: height } = at.current;
      const offset = list.getBoundingClientRect().top - scroller.getBoundingClientRect().top;
      const from = -offset;
      const to = from + scroller.clientHeight;
      let first = 0;
      while (first < starts.length - 1 && (starts[first + 1] ?? height) <= from) first++;
      let last = first;
      while (last < starts.length - 1 && (starts[last + 1] ?? height) < to) last++;
      first = Math.max(0, first - overscan);
      last = Math.min(starts.length - 1, last + overscan);
      setRange((prev) => (prev.first === first && prev.last === last ? prev : { first, last }));
    };
    const schedule = () => {
      if (!frame) frame = requestAnimationFrame(measure);
    };
    measure();
    again.current = measure;
    scroller.addEventListener("scroll", schedule, { passive: true });
    const observer = new ResizeObserver(schedule);
    observer.observe(scroller);
    observer.observe(list);
    return () => {
      again.current = null;
      scroller.removeEventListener("scroll", schedule);
      observer.disconnect();
      cancelAnimationFrame(frame);
    };
  }, [overscan]);

  // Another count (typing in the search) is measured before it is painted.
  useLayoutEffect(() => again.current?.(), [heights.length]);

  return { ref, tops, total, first: range.first, last: Math.min(range.last, heights.length - 1) };
}
