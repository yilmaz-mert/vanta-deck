/**
 * Where the shell's scroll root (`<main data-scroll-root>`) stands when the
 * page changes. The element outlives the pages, so without this a page would
 * open as far down as the last one was left.
 *
 * Every page, and every game or title opened on one, opens at its top; going back from one
 * of them to its grid returns to where the grid was left. Only `page` and what
 * is open on it count: Settings opening or closing over a page moves nothing.
 */
import { type RefObject, useEffect, useLayoutEffect, useRef } from "react";
import { openedOn, useUiStore } from "./ui-store";

/** Where the page's grid was when a game or a film was opened from it; `0` once it has been used. */
let gridTop = 0;

/** For the virtualized grid, which has to be tall enough before it can be scrolled back. */
export const gridTopOnce = (): number => gridTop;

export function usePageScroll(): RefObject<HTMLElement | null> {
  const ref = useRef<HTMLElement>(null);
  const page = useUiStore((s) => s.page);
  const open = useUiStore(openedOn);

  useEffect(
    () =>
      // Runs inside `set`, before React renders: the page being left is still on screen.
      useUiStore.subscribe((now, before) => {
        if (now.page !== before.page) gridTop = 0;
        else if (openedOn(before) === null && openedOn(now) !== null) gridTop = ref.current?.scrollTop ?? 0;
      }),
    [],
  );

  useLayoutEffect(() => {
    if (!ref.current) return;
    if (open === null) {
      ref.current.scrollTop = gridTop;
      gridTop = 0;
    } else {
      ref.current.scrollTop = 0;
    }
  }, [page, open]);

  return ref;
}
