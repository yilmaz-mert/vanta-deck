/** `.reveal-in` starts this far above where it lands; measured on its first frame. */
const TRAVEL = 4;

/**
 * Brings what a switch or a disclosure has just opened into view: the box that
 * scrolls around `el` (a dialog's body, the page) moves just far enough to show
 * all of it (or as much as keeps its top in view), smoothly unless the user
 * asked for less motion. `headroom` = what stays visible above its top, for
 * the heading that opened it. Scrolling moves nothing in the layout. Call it a frame after the opening render. Says
 * whether it had to scroll.
 */
export function bringIntoView(el: HTMLElement | null, headroom = 48): boolean {
  for (let box = el?.parentElement ?? null; el && box; box = box.parentElement) {
    if (box.scrollHeight <= box.clientHeight || getComputedStyle(box).overflowY !== "auto") continue;
    const [part, frame] = [el.getBoundingClientRect(), box.getBoundingClientRect()];
    const below = part.bottom + (el.classList.contains("reveal-in") ? TRAVEL : 0) - frame.bottom + parseFloat(getComputedStyle(box).paddingBottom);
    // Taller than the box: its top (the heading that opened it) stays in view.
    const by = Math.min(below, part.top - frame.top - headroom);
    if (by > 0) box.scrollBy({ top: by, behavior: window.matchMedia("(prefers-reduced-motion: reduce)").matches ? "auto" : "smooth" });
    return by > 0;
  }
  return false;
}

/** `bringIntoView` once the opening render has painted. */
export const revealSoon = (el: { current: HTMLElement | null }) => requestAnimationFrame(() => bringIntoView(el.current));
