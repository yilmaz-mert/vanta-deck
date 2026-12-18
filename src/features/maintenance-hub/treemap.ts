/**
 * The folder map's pure logic: a squarified treemap (Bruls, Huizing, van Wijk
 * 2000), which entries get a box, what kind of thing each one is and how
 * strong its tone. No DOM, no React: `pnpm test` runs it in Node.
 */
import type { FolderEntry } from "@/lib/tauri";

export interface Rect {
  x: number;
  y: number;
  w: number;
  h: number;
}

export interface Tile<T> extends Rect {
  item: T;
}

/** The worst aspect ratio of a row laid along a side of length `side`. */
function worst(areas: readonly number[], side: number): number {
  let sum = 0;
  let max = 0;
  let min = Infinity;
  for (const a of areas) {
    sum += a;
    if (a > max) max = a;
    if (a < min) min = a;
  }
  const s2 = side * side;
  return Math.max((s2 * max) / (sum * sum), (sum * sum) / (s2 * min));
}

/**
 * Lays `items` (any order; zero and negative values are left out) into a
 * `width` × `height` box: areas in proportion to the values, sides close to
 * square. Biggest first, from the top left.
 */
export function squarify<T>(items: readonly { item: T; value: number }[], width: number, height: number): Tile<T>[] {
  const kept = items.filter((i) => i.value > 0).sort((a, b) => b.value - a.value);
  const total = kept.reduce((s, i) => s + i.value, 0);
  if (total <= 0 || width <= 0 || height <= 0) return [];
  const scale = (width * height) / total;

  const out: Tile<T>[] = [];
  const free: Rect = { x: 0, y: 0, w: width, h: height };
  let row: { item: T; area: number }[] = [];

  const place = () => {
    const sum = row.reduce((s, r) => s + r.area, 0);
    if (free.w >= free.h) {
      // A column on the left, as tall as the free box.
      const colW = sum / free.h;
      let y = free.y;
      for (const r of row) {
        const h = r.area / colW;
        out.push({ item: r.item, x: free.x, y, w: colW, h });
        y += h;
      }
      free.x += colW;
      free.w -= colW;
    } else {
      // A row on top, as wide as the free box.
      const rowH = sum / free.w;
      let x = free.x;
      for (const r of row) {
        const w = r.area / rowH;
        out.push({ item: r.item, x, y: free.y, w, h: rowH });
        x += w;
      }
      free.y += rowH;
      free.h -= rowH;
    }
    row = [];
  };

  for (const { item, value } of kept) {
    const area = value * scale;
    const side = Math.min(free.w, free.h);
    const areas = row.map((r) => r.area);
    if (row.length > 0 && worst([...areas, area], side) > worst(areas, side)) place();
    row.push({ item, area });
  }
  if (row.length > 0) place();
  return out;
}

/**
 * The entries worth a box: the biggest, up to `max`, each at least `minShare`
 * of the whole; the rest add up to one box of their own (`null` when none).
 */
export function mapEntries<T extends { bytes: number }>(
  entries: readonly T[],
  max = 36,
  minShare = 0.004,
): { shown: T[]; rest: { count: number; bytes: number } | null } {
  const sorted = entries.filter((e) => e.bytes > 0).sort((a, b) => b.bytes - a.bytes);
  const total = sorted.reduce((s, e) => s + e.bytes, 0);
  const shown: T[] = [];
  let count = 0;
  let bytes = 0;
  for (const e of sorted) {
    if (shown.length < max && e.bytes >= total * minShare) shown.push(e);
    else {
      count += 1;
      bytes += e.bytes;
    }
  }
  return { shown, rest: count > 0 ? { count, bytes } : null };
}

/** The drive card's colours: a game, Vanta Deck's downloads, anything else. */
export type MapKind = "games" | "downloads" | "other";

const folderKey = (path: string) => path.replace(/[\\/]+$/, "").toLowerCase();

/** `folder` is `path`, or holds it, or is inside it. */
function related(path: string, folder: string): boolean {
  const f = folderKey(folder);
  return f === path || f.startsWith(path + "\\") || path.startsWith(f + "\\");
}

/**
 * What an entry is: a game's install folder, one that holds a game or is
 * inside one (the library's folders) first; then the downloads folder, the
 * same way. Files are only ever inside a game or the downloads.
 */
export function mapKind(entry: Pick<FolderEntry, "path" | "isDir">, gameDirs: readonly string[], downloadDir: string | null): MapKind {
  const path = folderKey(entry.path);
  const fits = (folder: string) => (entry.isDir ? related(path, folder) : path.startsWith(folderKey(folder) + "\\"));
  if (gameDirs.some(fits)) return "games";
  if (downloadDir !== null && fits(downloadDir)) return "downloads";
  return "other";
}

/**
 * How strong a box's tone is, 0 (strongest) to 2: by its share of the folder,
 * so neighbours of one kind (all of `AppData\Local`) still read apart.
 */
export function mapTone(share: number): 0 | 1 | 2 {
  if (share >= 0.15) return 0;
  if (share >= 0.05) return 1;
  return 2;
}

/** How much of a box's label fits: name 15 + size 20 px, name 13 + size, the name, nothing. */
export type LabelSize = "big" | "medium" | "small" | "none";

export function labelSize(w: number, h: number): LabelSize {
  if (w >= 200 && h >= 110) return "big";
  if (w >= 104 && h >= 50) return "medium";
  if (w >= 56 && h >= 26) return "small";
  return "none";
}

/** A folder this big (share of the map and px) opens up inside it. */
export const NEST = { share: 0.2, w: 240, h: 170 } as const;

/** Whether a box shows the folder's own map inside it (it has two or more children worth a box). */
export function nests(entry: { isDir: boolean; children: readonly { bytes: number }[] }, share: number, w: number, h: number): boolean {
  return entry.isDir && entry.children.filter((c) => c.bytes > 0).length >= 2 && share >= NEST.share && w >= NEST.w && h >= NEST.h;
}
