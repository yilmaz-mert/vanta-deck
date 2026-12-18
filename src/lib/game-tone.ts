/**
 * A game's own tone on its page (Step D5, "Vurgu"): the accent the page is
 * painted with, through the same engine as a picked accent (`colorsOn`:
 * `accentColors` on a dark palette, the pastel on a light one). Pure: also
 * run by Node's test runner; `features/library/use-game-tone.ts` paints it.
 */
import { avoided, colorsOn, fromHex, judge, nearestSafe, type Stage, toHex } from "./accent-space.ts";
import { distance } from "./contrast.ts";

const HEX = /^#[0-9a-f]{6}$/i;

/** Up to this far (as `distance`) the nearest safe tone's button still looks like the game's own. */
export const STILL_ITS_OWN = 14;

/**
 * The accent a game's tone gives its page on a palette: the tone itself; the
 * nearest safe tone when the tone reads as the warning or the error colour,
 * or its button melts into the card, and that one still looks like it; else
 * `null`, and the page keeps the app's own accent. A game without a tone
 * (`null`, or not `#rrggbb`) keeps it too.
 */
export function gameAccent(tone: string | null | undefined, stage: Stage): string | null {
  if (!tone || !HEX.test(tone)) return null;
  const own = tone.toLowerCase();
  if (!avoided(judge(own, stage).verdict)) return own;
  const safe = nearestSafe(fromHex(own), stage);
  if (!safe) return null;
  const near = toHex(safe);
  return distance(colorsOn(near, stage).fill, colorsOn(own, stage).fill) <= STILL_ITS_OWN ? near : null;
}
