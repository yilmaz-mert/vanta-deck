/**
 * Pure rules of the catalog view (no Tauri/React import, so `pnpm test`
 * runs them under Node).
 * - `buildQuery`: what the page asks Rust for (trimmed words, a 1-based page, fixed size).
 * - `pageCount` / `pageWindow`: the pager.
 * - `cardAction`: a magnet goes to the torrent dialog; without one, the card offers its links.
 * - `coversToAsk` / `withCover`: lazy covers for the cards on screen only.
 * - `initialMode`: the catalog leads once a JSON source exists.
 */
import type { RepackMode } from "../../app/catalog.ts";
import type { CatalogCover, CatalogItem, CatalogQuery, CatalogSort } from "../../lib/tauri.ts";

/** Cards per page (6 × 4 on a wide window). */
export const PAGE_SIZE = 24;
/** Titles one `resolveCovers` call may carry (mirrors `model::MAX_COVER_TITLES`). */
export const MAX_COVER_TITLES = 24;
/** Typing pauses this long before the local search runs. */
export const SEARCH_DELAY_MS = 150;
export const SORTS: readonly CatalogSort[] = ["newest", "title", "size_desc", "size_asc"];

export interface CatalogFilter {
  text: string;
  sourceId: number | null;
  onlyMagnet: boolean;
  sort: CatalogSort;
  page: number;
}

export const DEFAULT_FILTER: CatalogFilter = { text: "", sourceId: null, onlyMagnet: false, sort: "newest", page: 1 };

export function buildQuery(filter: CatalogFilter): CatalogQuery {
  return {
    query: filter.text.trim().replace(/\s+/g, " "),
    sourceId: filter.sourceId,
    onlyMagnet: filter.onlyMagnet,
    sort: filter.sort,
    page: Number.isFinite(filter.page) && filter.page >= 1 ? Math.floor(filter.page) : 1,
    limit: PAGE_SIZE,
  };
}

/** Any change but the page itself starts again at page 1. */
export function changeFilter(filter: CatalogFilter, change: Partial<Omit<CatalogFilter, "page">>): CatalogFilter {
  return { ...filter, ...change, page: 1 };
}

export function pageCount(total: number, limit: number = PAGE_SIZE): number {
  if (!Number.isFinite(total) || total <= 0 || limit <= 0) return 1;
  return Math.ceil(total / limit);
}

/** Up to `width` page numbers centred on `page`, kept inside `1..=pages`. */
export function pageWindow(page: number, pages: number, width = 5): number[] {
  const count = Math.max(1, Math.min(width, pages));
  const first = Math.max(1, Math.min(page - Math.floor(count / 2), pages - count + 1));
  return Array.from({ length: count }, (_, i) => first + i);
}

export type CardAction = "torrent" | "links" | "none";

/** What the card's main button does. */
export function cardAction(item: Pick<CatalogItem, "hasMagnet" | "directHosts">): CardAction {
  if (item.hasMagnet) return "torrent";
  return item.directHosts.length > 0 ? "links" : "none";
}

/**
 * Clean titles whose cover is still unknown and not asked for yet (one per
 * cover key), at most one call's worth. `asked` is updated so the next
 * render does not ask again.
 */
export function coversToAsk(items: readonly CatalogItem[], asked: Set<string>): string[] {
  const titles: string[] = [];
  for (const item of items) {
    if (titles.length >= MAX_COVER_TITLES) break;
    if (item.coverChecked || item.coverPath !== null || asked.has(item.coverKey)) continue;
    asked.add(item.coverKey);
    titles.push(item.cleanTitle);
  }
  return titles;
}

/** The cards with `cover` applied to every entry of that title (the same list when none has it). */
export function withCover(items: CatalogItem[], cover: CatalogCover): CatalogItem[] {
  if (!items.some((i) => i.coverKey === cover.key)) return items;
  return items.map((i) => (i.coverKey === cover.key ? { ...i, coverPath: cover.imagePath, coverChecked: true } : i));
}

/** The catalog leads when it has a source, or when there is no RSS source either. */
export function initialMode(catalogSources: number, rssSources: number): RepackMode {
  return catalogSources > 0 || rssSources === 0 ? "catalog" : "rss";
}
