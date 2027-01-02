/**
 * The corner scale of `index.css` (`rounded-sm` … `rounded-xl`) as px numbers,
 * for what cannot use a class: framer-motion keeps a corner round while it
 * slides only when it is a number. `scripts/radius.test.mjs` compares the two.
 * No Tauri/React import.
 */
export const RADIUS = { sm: 4, md: 6, lg: 8, xl: 12 } as const;

/** Below this a corner looks cut off rather than round. */
const SMALLEST = 3;

/**
 * The corner of something inside a rounded box, so that both curves share one
 * centre. `gap`: what lies between the two edges, border and padding together.
 * Past about 10 px nobody sees the two as one shape; keep the own corner there.
 */
export const nested = (outer: number, gap: number) => Math.max(SMALLEST, outer - gap);
