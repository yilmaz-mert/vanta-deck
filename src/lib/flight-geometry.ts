/**
 * The arithmetic of the cover flight (`cover-flight.ts`), kept free of the
 * DOM so that `pnpm test` can check it.
 */

export type Box = { left: number; top: number; width: number; height: number };

/**
 * The transforms that show a box laid out at `end` where `now` is, in two
 * parts: `move` for the stand-in, `size` for the frame inside it. Together
 * they are `translate(…) scale(…)` with the origin at the top-left corner;
 * covers are all 2:3, so one scale is enough. Apart, the size can finish
 * before the move (`cover-flight.ts`).
 */
export function flightFrom(now: Box, end: Box): { move: string; size: string } {
  const s = end.width > 0 ? now.width / end.width : 1;
  return { move: `translate(${round(now.left - end.left)}px, ${round(now.top - end.top)}px)`, size: `scale(${round(s, 4)})` };
}

/**
 * Whether a landing place can be seen: at least half of it lies inside
 * `view`. One that cannot (a card scrolled out of sight) is not flown to;
 * the cover fades where it is instead.
 */
export function inView(box: Box, view: Box): boolean {
  if (box.width <= 0 || box.height <= 0) return false;
  const w = Math.min(box.left + box.width, view.left + view.width) - Math.max(box.left, view.left);
  const h = Math.min(box.top + box.height, view.top + view.height) - Math.max(box.top, view.top);
  return w > 0 && h > 0 && w * h >= (box.width * box.height) / 2;
}

function round(n: number, digits = 2): number {
  const f = 10 ** digits;
  return Math.round(n * f) / f;
}
