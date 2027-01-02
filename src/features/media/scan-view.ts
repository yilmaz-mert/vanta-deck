/** What the window over a picked folder shows and ticks. Pure: also run by `pnpm test`. */
import type { MediaScan, ScanGroup } from "../../lib/tauri.ts";

/** Called like a film and not left out before: those are ticked from the start. */
export const startChosen = (groups: readonly ScanGroup[]): Set<number> => new Set(groups.filter((g) => g.sure && !g.unwanted).map((g) => g.id));

/** All of these in, or all of them out; what else is chosen stays. */
export function withAll(chosen: ReadonlySet<number>, groups: readonly ScanGroup[], on: boolean): Set<number> {
  const next = new Set(chosen);
  for (const { id } of groups) {
    if (on) next.add(id);
    else next.delete(id);
  }
  return next;
}

/** What the filled button does: add titles, add only the folder, say that none of what would come by itself is wanted, keep only what was said of the folder (`said`), or nothing yet. */
export function addAction({ reads, groups }: Pick<MediaScan, "reads" | "groups">, chosen: number, said: boolean): "titles" | "folder" | "leave" | "said" | "none" {
  if (chosen > 0) return "titles";
  if (!reads) return "folder";
  return startChosen(groups).size > 0 ? "leave" : said ? "said" : "none";
}
