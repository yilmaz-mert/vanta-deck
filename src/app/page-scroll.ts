/**
 * Where the shell's scroll root (`<main data-scroll-root>`) stands when the
 * page changes. The element outlives the pages, so without this a page would
 * open as far down as the last one was left.
 *
 * Every page, every game and every film opens at its top; going back from one
 * of them to its grid returns to where the grid was left. Only `page` and what
 * is open on it count: Settings opening or closing over a page moves nothing.
 */
import { type RefObject, useEffect, useLayoutEffect, useRef } from "react";
import { useUiStore } from "./ui-store";

/** Where the page's grid was when a game or a film was opened from it; `0` once it has been used. */
let gridTop = 0;

/** For the virtualized grid, which has to be tall enough before it can be scrolled back. */
export const gridTopOnce = (): number => gridTop;

/** What is open on a page that has a grid: a game, a film. `null`: its grid, or a page without one. */
const opened = ({ page, detailGameId, detailTitleId }: Pick<ReturnType<typeof useUiStore.getState>, "page" | "detailGameId" | "detailTitleId">): string | null =>
  page === "library" ? detailGameId : page === "media" ? detailTitleId : null;

export function usePageScroll(): RefObject<HTMLElement | null> {
  const ref = useRef<HTMLElement>(null);
  const page = useUiStore((s) => s.page);
  const open = useUiStore(opened);

  useEffect(
    () =>
      // Runs inside `set`, before React renders: the page being left is still on screen.
      useUiStore.subscribe((now, before) => {
        if (now.page !== before.page) gridTop = 0;
        else if (opened(before) === null && opened(now) !== null) gridTop = ref.current?.scrollTop ?? 0;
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
