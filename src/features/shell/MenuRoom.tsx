/**
 * The row under the title bar: the menu, and the page beside it.
 *
 * `--menu` is the menu's width. The page keeps that much free on its left and
 * takes its new width at once, so it is laid out once and not in every frame
 * (the cover grid would change its column count half way). Then both glide from
 * where they stood: the menu by its width, the page by `transform`, on one
 * curve and one clock, so nothing opens up or overlaps between them.
 *
 * Its own component: the page (`children`) is not rendered again.
 */
import { type CSSProperties, type ReactNode, useEffect, useLayoutEffect, useRef } from "react";
import { useUiStore } from "@/app/ui-store";
import { CSS_EASE, DUR } from "@/lib/motion";

/** Where the two stand: the menu's width, the left edge of the page. */
interface Places {
  menu: number;
  /** `null` while a page is still being loaded. */
  page: number | null;
}

const GLIDE: KeyframeAnimationOptions = { duration: DUR.base * 1000, easing: CSS_EASE.out };

const menuOf = (room: HTMLElement | null) => room?.querySelector<HTMLElement>(":scope > aside") ?? null;
/** What scrolls in `main`, not `main` itself: its scrollbar stays at the window's edge. */
const pageOf = (room: HTMLElement | null) => room?.querySelector<HTMLElement>(":scope > main > *") ?? null;

function placesIn(room: HTMLElement | null): Places | null {
  const menu = menuOf(room);
  if (!menu) return null;
  return { menu: menu.getBoundingClientRect().width, page: pageOf(room)?.getBoundingClientRect().left ?? null };
}

export function MenuRoom({ children }: { children: ReactNode }) {
  const collapsed = useUiStore((s) => s.sidebarCollapsed);
  const room = useRef<HTMLDivElement>(null);
  const before = useRef<Places | null>(null);
  const gliding = useRef<Animation[]>([]);

  useEffect(
    () =>
      // Runs inside `set`, before React renders: both still stand where they were, half way through a glide too.
      useUiStore.subscribe((now, was) => {
        if (now.sidebarCollapsed !== was.sidebarCollapsed) before.current ??= placesIn(room.current);
      }),
    [],
  );

  useLayoutEffect(() => {
    const from = before.current;
    before.current = null;
    for (const animation of gliding.current) animation.cancel();
    gliding.current = [];
    if (!from || document.hidden || matchMedia("(prefers-reduced-motion: reduce)").matches) return;
    const to = placesIn(room.current);
    if (!to) return;
    const glide = (el: HTMLElement | null, frames: Keyframe[]) => {
      if (el) gliding.current.push(el.animate(frames, GLIDE));
    };
    glide(menuOf(room.current), [{ width: `${from.menu}px` }, { width: `${to.menu}px` }]);
    // Measured, not 180 px: on a wide window the page is centred and moves less.
    if (from.page !== null && to.page !== null) glide(pageOf(room.current), [{ transform: `translateX(${from.page - to.page}px)` }, { transform: "none" }]);
  }, [collapsed]);

  return (
    <div ref={room} className="relative flex min-h-0 flex-1" style={{ "--menu": collapsed ? "60px" : "240px" } as CSSProperties}>
      {children}
    </div>
  );
}
