/**
 * Where the shell's scroll root (`<main data-scroll-root>`) stands when the
 * page changes. The element outlives the pages, so without this a page would
 * open as far down as the last one was left.
 *
 * Every page and every game opens at its top; going back from a game to the
 * library grid returns to where the grid was left. Only `page` and
 * `detailGameId` count: Settings opening or closing over a page moves nothing.
 */
import { type RefObject, useEffect, useLayoutEffect, useRef } from "react";
import { useUiStore } from "./ui-store";

/** Where the grid was when a game was opened from it; `0` once it has been used. */
let gridTop = 0;

/** For the virtualized grid, which has to be tall enough before it can be scrolled back. */
export const libraryGridTop = (): number => gridTop;

export function usePageScroll(): RefObject<HTMLElement | null> {
  const ref = useRef<HTMLElement>(null);
  const page = useUiStore((s) => s.page);
  const detailGameId = useUiStore((s) => s.detailGameId);

  useEffect(
    () =>
      // Runs inside `set`, before React renders: the page being left is still on screen.
      useUiStore.subscribe((now, before) => {
        if (now.page !== "library" || before.page !== "library") gridTop = 0;
        else if (before.detailGameId === null && now.detailGameId !== null) gridTop = ref.current?.scrollTop ?? 0;
      }),
    [],
  );

  useLayoutEffect(() => {
    if (!ref.current) return;
    if (page === "library" && detailGameId === null) {
      ref.current.scrollTop = gridTop;
      gridTop = 0;
    } else {
      ref.current.scrollTop = 0;
    }
  }, [page, detailGameId]);

  return ref;
}
