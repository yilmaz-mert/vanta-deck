/**
 * Pure rules of the catalog view (no Tauri/React import, so `pnpm test`
 * runs them under Node).
 * - `cyclePick` / `visibleSources`: the three-state source filter.
 * - `buildQuery`: what the page asks Rust for (trimmed words, a 1-based page, fixed size).
 * - `pageCount` / `pageWindow`: the pager; `pageWithin`: the page to show once the list got shorter.
 * - `cardAction`: a magnet goes to the torrent dialog; without one, the card offers its links.
 * - `coversToAsk` / `withCover`: lazy covers for the cards on screen only.
 * - `firstRead` / `toolShare`: what stands in place of the list until its own source was read once.
 */
import type { CatalogCover, CatalogItem, CatalogQuery, CatalogSort, CatalogSource, CatalogToolState, CatalogToolStep } from "../../lib/tauri.ts";

/** Cards per page (6 × 4 on a wide window). */
export const PAGE_SIZE = 24;
/** Titles one `resolveCovers` call may carry (mirrors `model::MAX_COVER_TITLES`). */
export const MAX_COVER_TITLES = 24;
/** Typing pauses this long before the local search runs. */
export const SEARCH_DELAY_MS = 150;
export const SORTS: readonly CatalogSort[] = ["newest", "title", "size_desc", "size_asc"];

/** What the user asked of a source: show only it, or hide it. Untouched sources have none. */
export type SourcePick = "only" | "hide";
export type SourcePicks = Readonly<Record<number, SourcePick>>;

export interface CatalogFilter {
  text: string;
  picks: SourcePicks;
  sort: CatalogSort;
  page: number;
}

export const DEFAULT_FILTER: CatalogFilter = { text: "", picks: {}, sort: "newest", page: 1 };

/** One click further: none → only this → hidden → none. */
export function cyclePick(picks: SourcePicks, id: number): SourcePicks {
  const { [id]: current, ...rest } = picks;
  if (current === "hide") return rest;
  return { ...rest, [id]: current === "only" ? "hide" : "only" };
}

/**
 * The sources a filter leaves: the "only" ones when there are any, otherwise
 * everything but the hidden ones. `null` = nothing is filtered. A pick on a
 * source that is switched off (not in `enabled`) counts for nothing.
 */
export function visibleSources(enabled: readonly number[], picks: SourcePicks): number[] | null {
  const only = enabled.filter((id) => picks[id] === "only");
  if (only.length > 0) return only;
  const shown = enabled.filter((id) => picks[id] !== "hide");
  return shown.length === enabled.length ? null : shown;
}

export function buildQuery(filter: CatalogFilter, enabled: readonly number[]): CatalogQuery {
  return {
    query: filter.text.trim().replace(/\s+/g, " "),
    sourceIds: visibleSources(enabled, filter.picks),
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

/** `page`, or the last one when `total` games no longer reach that far (a source was turned off meanwhile). */
export function pageWithin(page: number, total: number): number {
  return Math.min(page, pageCount(total));
}

/** Up to `width` page numbers centred on `page`, kept inside `1..=pages`. */
export function pageWindow(page: number, pages: number, width = 5): number[] {
  const count = Math.max(1, Math.min(width, pages));
  const first = Math.max(1, Math.min(page - Math.floor(count / 2), pages - count + 1));
  return Array.from({ length: count }, (_, i) => first + i);
}

/**
 * Whether the first reading of the catalog's own source stands in place of the list, and how it goes.
 * `null`: it was read before, it is off, or a JSON catalog that is on has games to show meanwhile.
 */
export function firstRead(
  sources: readonly Pick<CatalogSource, "id" | "enabled" | "lastError">[],
  tool: Pick<CatalogToolState, "sourceId" | "ready" | "step"> | null,
): "running" | "failed" | null {
  if (tool === null || tool.ready) return null;
  const own = sources.find((s) => s.id === tool.sourceId);
  if (!own?.enabled || sources.some((s) => s.enabled && s.id !== own.id)) return null;
  return tool.step === null && own.lastError !== null ? "failed" : "running";
}

/** How far the tool is (0–1); `null` = nobody knows. Storing comes after everything was read. */
export function toolShare(step: CatalogToolStep | null): number | null {
  if (step?.phase === "storing") return 1;
  if (step?.phase !== "reading" || step.total === null || step.total <= 0) return null;
  return Math.min(1, step.posts / step.total);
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
